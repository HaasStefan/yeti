mod graph;
mod history;
mod task_08_cache;
mod views;
mod wt_03_worktrees;

use std::collections::HashMap;
use std::io::{self, Write};
use std::net::Ipv4Addr;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Instant;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::task_05_history::Store;

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy)]
struct Error(u16, &'static str, &'static str);

impl Error {
    const STORE: Self = Self(500, "storage_error", "Check local task history and retry");
    const MISSING: Self = Self(
        404,
        "not_found",
        "Choose a run and attempt from this project",
    );
    const PARAMS: Self = Self::bad("Check query fields, limits and cursor values");
    const STALE: Self = Self(
        409,
        "stale_view",
        "Send a fresh query without a cursor or base",
    );
    const LARGE: Self = Self(
        413,
        "too_large",
        "Reduce the request, page size or graph size",
    );
    const BUSY: Self = Self(429, "busy", "Retry after pending requests finish");
    const ORIGIN: Self = Self(
        403,
        "forbidden",
        "Use the printed loopback URL and same origin",
    );
    const FORBIDDEN: Self = Self(
        403,
        "forbidden",
        "Check the active project, repository and target before retrying",
    );

    const fn bad(message: &'static str) -> Self {
        Self(400, "invalid_request", message)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        match error {
            rusqlite::Error::QueryReturnedNoRows => Self::MISSING,
            _ => Self::STORE,
        }
    }
}

fn check(stop: &AtomicBool) -> Result<()> {
    if stop.load(Relaxed) {
        Err(Error(409, "cancelled", "Discard the cancelled request"))
    } else {
        Ok(())
    }
}

fn send(req: Request, status: u16, mime: &str, bytes: Vec<u8>) {
    let mut response = Response::from_data(bytes)
        .with_status_code(status)
        .with_chunked_threshold(usize::MAX);
    for (name, value) in [
        ("Content-Type", mime),
        (
            "Content-Security-Policy",
            "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; font-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("Cross-Origin-Resource-Policy", "same-origin"),
        ("Referrer-Policy", "same-origin"),
    ] {
        response.add_header(Header::from_bytes(name, value).unwrap());
    }
    let _ = req.respond(response);
}

fn reply(req: Request, result: Result<Value>) {
    #[derive(Serialize)]
    struct Success {
        ok: bool,
        data: Value,
    }
    let encoded = result.and_then(|data| {
        let bytes = serde_json::to_vec(&Success { ok: true, data }).map_err(|_| Error::STORE)?;
        if bytes.len() > 8 * 1024 * 1024 {
            Err(Error::LARGE)
        } else {
            Ok(bytes)
        }
    });
    let (status, bytes) = match encoded {
        Ok(bytes) => (200, bytes),
        Err(Error(status, code, message)) => (
            status,
            json!({"ok":false,"error":code,"message":message})
                .to_string()
                .into_bytes(),
        ),
    };
    send(req, status, "application/json; charset=utf-8", bytes);
}

fn header<'a>(req: &'a Request, name: &'static str) -> Result<Option<&'a str>> {
    let mut values = req
        .headers()
        .iter()
        .filter(|h| h.field.equiv(name))
        .map(|h| h.value.as_str());
    let first = values.next();
    if values.next().is_some() {
        return Err(Error::ORIGIN);
    }
    Ok(first)
}

fn authorize(req: &Request, host: &str) -> Result<()> {
    let origin = format!("http://{host}");
    let site = header(req, "Sec-Fetch-Site")?;
    let source = header(req, "Origin")?;
    let referer = header(req, "Referer")?;
    let api = req.url().starts_with("/api/");
    let management = req.method() == &Method::Post
        && (req.url().starts_with("/api/cache/") || req.url().starts_with("/api/worktrees/"));
    if header(req, "Host")? != Some(host)
        || management && source.is_none()
        || source.is_some_and(|s| s != origin)
        || referer.is_some_and(|s| !s.starts_with(&format!("{origin}/")))
        || site.is_some_and(|s| s != "same-origin" && (api || s != "none"))
        || api && source.is_none() && referer.is_none() && site.is_none()
    {
        return Err(Error::ORIGIN);
    }
    Ok(())
}

fn body<T: DeserializeOwned>(req: &mut Request) -> Result<T> {
    if !header(req, "Content-Type")?.is_some_and(|s| {
        s.split(';')
            .next()
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
    }) {
        return Err(Error(415, "content_type", "Send application/json"));
    }
    if header(req, "Transfer-Encoding")?.is_some() || header(req, "Content-Length")?.is_none() {
        return Err(Error::bad(
            "Send one Content-Length and no Transfer-Encoding",
        ));
    }
    let size = req.body_length().ok_or(Error::bad("Send Content-Length"))?;
    if size > 64 * 1024 {
        return Err(Error::LARGE);
    }
    let mut bytes = vec![0; size];
    req.as_reader()
        .read_exact(&mut bytes)
        .map_err(|_| Error::bad("Send the complete JSON body"))?;
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return Err(Error::bad("Send a JSON object"));
    }
    serde_json::from_slice(&bytes).map_err(|_| Error::bad("Check JSON fields and types"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Cancel {
    request_id: String,
}

struct Job {
    http: Request,
    graph: views::Request,
    stop: Arc<AtomicBool>,
}

type Pending = Mutex<HashMap<String, Arc<AtomicBool>>>;

fn unsent<T>(error: mpsc::TrySendError<T>) -> T {
    match error {
        mpsc::TrySendError::Full(item) | mpsc::TrySendError::Disconnected(item) => item,
    }
}

fn asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    Some(match path {
        "/" => (
            "text/html; charset=utf-8",
            include_str!("../web/index.html").as_bytes(),
        ),
        "/style.css" => (
            "text/css; charset=utf-8",
            include_str!("../web/style.css").as_bytes(),
        ),
        "/theme.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/theme.js"),
        ),
        "/app.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../web/app.js").as_bytes(),
        ),
        "/cache.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/cache.js"),
        ),
        "/worktrees.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/worktrees.js"),
        ),
        "/worktrees.css" => (
            "text/css; charset=utf-8",
            include_bytes!("../web/worktrees.css"),
        ),
        "/brand/yeti-logo-snow.svg" => (
            "image/svg+xml",
            include_bytes!("../../../docs/public/brand/yeti-logo-snow.svg"),
        ),
        "/brand/yeti-logo-ink.svg" => (
            "image/svg+xml",
            include_bytes!("../../../docs/public/brand/yeti-logo-ink.svg"),
        ),
        "/favicon.svg" => (
            "image/svg+xml",
            include_bytes!("../../../docs/public/favicon.svg"),
        ),
        "/fonts/host-grotesk.woff2" => (
            "font/woff2",
            include_bytes!("../web/fonts/host-grotesk.woff2"),
        ),
        "/fonts/commit-mono.woff2" => (
            "font/woff2",
            include_bytes!("../web/fonts/commit-mono.woff2"),
        ),
        "/fonts/host-grotesk-OFL.txt" => (
            "text/plain; charset=utf-8",
            include_bytes!("../web/fonts/host-grotesk-OFL.txt"),
        ),
        "/fonts/commit-mono-OFL.txt" => (
            "text/plain; charset=utf-8",
            include_bytes!("../web/fonts/commit-mono-OFL.txt"),
        ),
        _ => return None,
    })
}

struct Project<'a> {
    name: &'a str,
    root: PathBuf,
    state: PathBuf,
    identity: [(u64, u64); 3],
    started: Instant,
    previews: task_08_cache::Previews,
}

impl Project<'_> {
    fn identity(root: &Path, state: &Path) -> io::Result<[(u64, u64); 3]> {
        let file_id = |path: &Path| {
            let metadata = path.symlink_metadata()?;
            Ok::<_, io::Error>((metadata.dev(), metadata.ino()))
        };
        Ok([
            file_id(root)?,
            file_id(state)?,
            file_id(&state.join("yeti.sqlite3"))?,
        ])
    }

    fn check_active(&self) -> Result<()> {
        if Self::identity(&self.root, &self.state).ok() != Some(self.identity)
            || self.root.canonicalize().ok().as_ref() != Some(&self.root)
            || self.state.canonicalize().ok().as_ref() != Some(&self.state)
            || !crate::task_03_graph::config(&self.root).is_ok_and(|cfg| cfg.project == self.name)
        {
            return Err(Error::FORBIDDEN);
        }
        Ok(())
    }
}

fn handle(
    mut req: Request,
    host: &str,
    store: &Store,
    project: &Project<'_>,
    pending: &Pending,
    jobs: &mpsc::SyncSender<Job>,
) {
    if let Err(error) = authorize(&req, host) {
        return reply(req, Err(error));
    }
    let target = req.url().to_owned();
    if target.len() > 8192 {
        return reply(req, Err(Error::LARGE));
    }
    match (req.method(), target.as_str()) {
        (Method::Get, path) if path == "/api/cache" || path.starts_with("/api/cache?") => {
            let query = path.split_once('?').map_or("", |(_, query)| query);
            reply(req, task_08_cache::get(project, store, query));
        }
        (Method::Post, path @ ("/api/cache/preview" | "/api/cache/evict")) => {
            let result =
                task_08_cache::change(project, store, &mut req, path == "/api/cache/evict");
            reply(req, result);
        }
        (Method::Get, "/api/worktrees") => reply(req, wt_03_worktrees::list(project)),
        (Method::Post, path @ ("/api/worktrees/create" | "/api/worktrees/remove")) => {
            let result = wt_03_worktrees::change(project, &mut req, path);
            reply(req, result);
        }
        (Method::Get, path) => match asset(path) {
            Some((mime, bytes)) => send(req, 200, mime, bytes.to_vec()),
            None => reply(req, history::get(store, project.name, path)),
        },
        (Method::Post, "/api/cancel") => {
            let result = body::<Cancel>(&mut req).map(|cancel| {
                let active = pending.lock().unwrap();
                let stop = active.get(&cancel.request_id);
                if let Some(flag) = stop {
                    flag.store(true, Relaxed);
                }
                json!({"cancelled":stop.is_some()})
            });
            reply(req, result);
        }
        (Method::Post, "/api/graph") => {
            let graph = match body::<views::Request>(&mut req) {
                Ok(graph) => graph,
                Err(error) => return reply(req, Err(error)),
            };
            let id = graph.request_id.clone();
            let stop = Arc::new(AtomicBool::new(false));
            {
                let mut active = pending.lock().unwrap();
                if id.is_empty() || id.len() > 128 || active.contains_key(&id) {
                    drop(active);
                    return reply(
                        req,
                        Err(Error::bad("Send a unique requestId of 1 through 128 bytes")),
                    );
                }
                active.insert(id.clone(), stop.clone());
            }
            if let Err(error) = jobs.try_send(Job {
                http: req,
                graph,
                stop,
            }) {
                pending.lock().unwrap().remove(&id);
                reply(unsent(error).http, Err(Error::BUSY));
            }
        }
        _ => reply(
            req,
            Err(Error(405, "method", "Check the endpoint and HTTP method")),
        ),
    }
}

fn reader(state: &Path) -> anyhow::Result<Store> {
    let store = Store::open(state)?;
    store.connection().pragma_update(None, "query_only", true)?;
    Ok(store)
}

fn listen(port: u16) -> anyhow::Result<(Server, String)> {
    let (server, advertised) = match (
        std::env::var_os("YETI_DASHBOARD_SOCKET"),
        std::env::var_os("YETI_DASHBOARD_HOST_PORT"),
    ) {
        (None, None) => {
            let server =
                Server::http((Ipv4Addr::LOCALHOST, port)).map_err(anyhow::Error::from_boxed)?;
            let bound = server.server_addr().to_ip().unwrap().port();
            (server, bound)
        }
        (Some(path), Some(host_port)) if port == 0 => {
            let advertised = host_port
                .to_str()
                .and_then(|s| s.parse::<u16>().ok())
                .filter(|&n| n != 0)
                .ok_or_else(|| {
                    anyhow::anyhow!("Set YETI_DASHBOARD_HOST_PORT to 1 through 65535")
                })?;
            let path = Path::new(&path);
            let directory = path.parent().filter(|p| p.is_absolute()).ok_or_else(|| {
                anyhow::anyhow!("Set YETI_DASHBOARD_SOCKET to an absolute socket path")
            })?;
            let metadata = directory.symlink_metadata()?;
            anyhow::ensure!(
                metadata.is_dir()
                    && metadata.uid() == rustix::process::geteuid().as_raw()
                    && metadata.mode() & 0o777 == 0o700
                    && directory.canonicalize()? == directory,
                "Use a private dashboard socket directory with mode 0700 and no symbolic links"
            );
            let listener = UnixListener::bind(path)?;
            let server =
                Server::from_listener(listener, None).map_err(anyhow::Error::from_boxed)?;
            (server, advertised)
        }
        _ => anyhow::bail!("Set both dashboard forwarding variables without --port or unset both"),
    };
    let host = if advertised == 80 {
        Ipv4Addr::LOCALHOST.to_string()
    } else {
        format!("{}:{advertised}", Ipv4Addr::LOCALHOST)
    };
    Ok((server, host))
}

pub fn serve(state: &Path, project: &str, port: u16) -> anyhow::Result<()> {
    serve_project(&std::env::current_dir()?, state, project, port)
}

pub fn serve_project(root: &Path, state: &Path, project: &str, port: u16) -> anyhow::Result<()> {
    let max_workers = thread::available_parallelism()
        .map_or(1, usize::from)
        .saturating_sub(1)
        .clamp(1, 4);
    let workers = std::env::var("RAYON_NUM_THREADS")
        .ok()
        .and_then(|n| n.parse().ok())
        .filter(|&n| n > 0)
        .unwrap_or(max_workers)
        .min(max_workers);
    let mut views = views::Views::new(workers)?;
    let graph_store = reader(state)?;
    let readers = (0..3)
        .map(|_| reader(state))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let (server, host) = listen(port)?;
    let management = Project {
        name: project,
        root: root.canonicalize()?,
        state: state.canonicalize()?,
        identity: Project::identity(root, state)?,
        started: Instant::now(),
        previews: task_08_cache::Previews::default(),
    };
    let pending = Pending::default();
    let (jobs, queue) = mpsc::sync_channel::<Job>(8);
    let (incoming, requests) = mpsc::sync_channel(16);
    let requests = Mutex::new(requests);
    thread::scope(|scope| {
        let active = &pending;
        scope.spawn(move || {
            for job in queue {
                let id = job.graph.request_id.clone();
                let result = views.execute(graph_store.connection(), project, job.graph, &job.stop);
                active.lock().unwrap().remove(&id);
                reply(job.http, check(&job.stop).and(result));
            }
        });
        for store in readers {
            let (requests, host, jobs, project) = (&requests, &host, jobs.clone(), &management);
            scope.spawn(move || {
                loop {
                    let received = requests.lock().unwrap().recv();
                    let Ok(req) = received else {
                        break;
                    };
                    handle(req, host, &store, project, active, &jobs);
                }
            });
        }
        drop(jobs);
        let mut out = io::stdout().lock();
        writeln!(
            out,
            "{}",
            json!({"version":1,"ok":true,"data":{"url":format!("http://{host}/")}})
        )?;
        out.flush()?;
        drop(out);
        for req in server.incoming_requests() {
            if let Err(error) = incoming.try_send(req) {
                reply(unsent(error), Err(Error::BUSY));
            }
        }
        drop(incoming);
        Ok(())
    })
}
