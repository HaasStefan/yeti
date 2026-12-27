use std::collections::VecDeque;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use fs2::FileExt;
use rusqlite::Connection;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tiny_http::Request;

use super::{Error, Project, Result, Store, body, history};
use crate::task_05_cache::{Cache, EvictionError};

const BUSY: Error = Error(
    409,
    "busy",
    "Wait for the build or replay to finish, then preview again",
);
const STALE: Error = Error(
    409,
    "stale_preview",
    "Refresh the cache and request a new preview",
);
const SELECTION: Error = Error::bad("Send all:true or 1 through 100 unique cache entry IDs");

fn failure(error: anyhow::Error) -> Error {
    match error.downcast_ref::<EvictionError>() {
        Some(EvictionError::Busy) => BUSY,
        Some(EvictionError::Invalid) => SELECTION,
        Some(EvictionError::Stale) => STALE,
        None => Error(
            500,
            "failed",
            "Check the local cache and refresh before any new action",
        ),
    }
}

fn statistics(db: &Connection, project: &str) -> Result<Value> {
    let tx = db.unchecked_transaction()?;
    let (runs, active): (u64, u64) = tx.query_row(
        "SELECT count(*), count(*) FILTER (WHERE state='running')
         FROM task_runs WHERE project = ?",
        [project],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let (hit, miss, bypass): (u64, u64, u64) = tx.query_row(
        "SELECT count(*) FILTER (WHERE cache='hit'), count(*) FILTER (WHERE cache='miss'),
                count(*) FILTER (WHERE cache='bypass')
         FROM task_runs r JOIN task_attempts a ON a.run_id = r.id WHERE r.project = ?",
        [project],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let mut query = tx.prepare(
        "WITH recent AS (
            SELECT id, started_ms FROM task_runs WHERE project = ?
            ORDER BY started_ms DESC, id DESC LIMIT 20
         )
         SELECT id, started_ms, count(*) FILTER (WHERE cache='hit'),
                count(*) FILTER (WHERE cache='miss'), count(*) FILTER (WHERE cache='bypass')
         FROM recent LEFT JOIN task_attempts a ON a.run_id = id
         GROUP BY started_ms, id",
    )?;
    let mut recent = query
        .query_map([project], |row| {
            Ok((
                row.get::<_, u64>(1)?,
                row.get::<_, String>(0)?,
                row.get::<_, u64>(2)?,
                row.get::<_, u64>(3)?,
                row.get::<_, u64>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    recent.sort_unstable();
    let trend: Vec<_> = recent.into_iter().map(|(start, id, hit, miss, bypass)| {
        json!({"runId":id,"startedMs":start,"hit":hit,"miss":miss,"bypass":bypass})
    }).collect();
    let rate = (hit + miss != 0).then(|| hit as f64 / (hit + miss) as f64);
    Ok(
        json!({"runCount":runs,"activeRunCount":active,"hit":hit,"miss":miss,"bypass":bypass,
              "reuseRate":rate,"trend":trend}),
    )
}

pub(super) fn get(project: &Project<'_>, store: &Store, query: &str) -> Result<Value> {
    let (offset, limit) = history::inventory_page(query)?;
    project.check_active()?;
    let inventory =
        Cache::read_inventory(&project.state, project.name, offset, limit).map_err(failure)?;
    let history = statistics(store.connection(), project.name)?;
    Ok(
        json!({"project":project.name, "server":{"uptimeMs":project.started.elapsed().as_millis()},
              "history":history,"inventory":inventory}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    project: String,
    #[serde(default, deserialize_with = "present")]
    ids: Option<Vec<String>>,
    #[serde(default, deserialize_with = "present")]
    all: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    token: Option<String>,
    #[serde(default, deserialize_with = "present")]
    confirm: Option<bool>,
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    de: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(de).map(Some)
}

fn valid_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

struct Preview {
    issued: Instant,
    token: String,
    core: String,
    ids: Option<Vec<String>>,
}

#[derive(Default)]
pub(super) struct Previews(Mutex<VecDeque<Preview>>);

impl Previews {
    fn issue(&self, data: &mut Value, ids: Option<Vec<String>>) -> Result<()> {
        let mut random = [0; 32];
        File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut random))
            .map_err(|_| Error::STORE)?;
        let token = format!("{:x}", Sha256::digest(random));
        let core = data["token"].as_str().ok_or(Error::STORE)?.to_owned();
        data["token"] = json!(token);
        let mut pending = self.0.lock().map_err(|_| Error::STORE)?;
        if pending.len() >= 32 {
            pending.pop_front();
        }
        pending.push_back(Preview {
            issued: Instant::now(),
            token,
            core,
            ids,
        });
        Ok(())
    }

    fn take(&self, token: &str, ids: &Option<Vec<String>>) -> Result<String> {
        let mut pending = self.0.lock().map_err(|_| Error::STORE)?;
        let index = pending.iter().position(|p| p.token == token).ok_or(STALE)?;
        let preview = pending.remove(index).ok_or(STALE)?;
        if preview.issued.elapsed() >= Duration::from_secs(300) || &preview.ids != ids {
            return Err(STALE);
        }
        Ok(preview.core)
    }
}

fn lock(project: &Project<'_>, store: &Store) -> Result<File> {
    let lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(project.state.join("run.lock"))
        .map_err(|_| Error::STORE)?;
    if !lock.metadata().is_ok_and(|m| m.is_file()) {
        return Err(Error::STORE);
    }
    lock.try_lock_exclusive().map_err(|err| {
        if err.kind() == ErrorKind::WouldBlock {
            BUSY
        } else {
            Error::STORE
        }
    })?;
    let running: bool = store.connection().query_row(
        "SELECT EXISTS(SELECT 1 FROM task_runs WHERE project=? AND state='running')",
        [project.name],
        |row| row.get(0),
    )?;
    if running {
        return Err(BUSY);
    }
    Ok(lock)
}

pub(super) fn change(
    project: &Project<'_>,
    store: &Store,
    req: &mut Request,
    evict: bool,
) -> Result<Value> {
    let mut selection: Selection = body(req)?;
    if selection.project != project.name {
        return Err(Error::FORBIDDEN);
    }
    match (&mut selection.ids, selection.all) {
        (Some(ids), None) if (1..=100).contains(&ids.len()) => {
            ids.sort_unstable();
            if ids.iter().any(|id| !valid_id(id)) || ids.windows(2).any(|pair| pair[0] == pair[1]) {
                return Err(SELECTION);
            }
        }
        (None, Some(true)) => {}
        _ => return Err(SELECTION),
    }
    project.check_active()?;
    let token = match (evict, selection.token, selection.confirm) {
        (true, Some(token), Some(true)) if valid_id(&token) => {
            Some(project.previews.take(&token, &selection.ids)?)
        }
        (false, None, None) => None,
        _ => {
            return Err(Error::bad(
                "Use a preview token and confirm:true only for eviction",
            ));
        }
    };
    let _lock = lock(project, store)?;
    project.check_active()?;
    let cache = Cache::open(&project.state, project.name).map_err(failure)?;
    if let Some(token) = token {
        cache
            .evict(selection.ids.as_deref(), &token)
            .map_err(failure)
    } else {
        let mut preview = cache.preview(selection.ids.as_deref()).map_err(failure)?;
        project.previews.issue(&mut preview, selection.ids)?;
        Ok(preview)
    }
}
