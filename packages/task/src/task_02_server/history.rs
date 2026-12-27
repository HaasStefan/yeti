use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::sync::atomic::AtomicBool;

use rusqlite::{Connection, Row, params};
use serde::Serialize;
use serde_json::{Value, json};

use super::{Error, Result, check};
use crate::task_05_history::Store;

#[derive(Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Span {
    run_id: String,
    pub task_id: String,
    attempt: u32,
    worker: usize,
    pub state: String,
    start_ms: u64,
    end_ms: Option<u64>,
    cpu_ms: u64,
    #[serde(rename = "peakKiB")]
    peak_kib: u64,
    pub cache: String,
    reason: Option<String>,
    exit_code: Option<i32>,
}

impl Span {
    pub(super) fn overlaps(&self, start: u64, end: u64) -> bool {
        self.start_ms < end
            && self
                .end_ms
                .is_none_or(|until| until > start.max(self.start_ms))
    }
}

fn assign_workers(spans: &mut [Span], stop: &AtomicBool) -> Result<()> {
    let mut order: Vec<_> = (0..spans.len()).collect();
    order.sort_unstable_by_key(|&i| {
        let span = &spans[i];
        (span.start_ms, &span.task_id, span.attempt)
    });
    let mut active = BinaryHeap::new();
    let mut free = BinaryHeap::new();
    let mut count = 0;
    for i in order {
        check(stop)?;
        let span = &mut spans[i];
        while let Some(&Reverse((end, worker))) = active.peek() {
            if end > span.start_ms {
                break;
            }
            active.pop();
            free.push(Reverse(worker));
        }
        span.worker = free.pop().map_or_else(
            || {
                count += 1;
                count
            },
            |Reverse(worker)| worker,
        );
        if let Some(end) = span.end_ms {
            active.push(Reverse((end, span.worker)));
        }
    }
    Ok(())
}

pub(super) fn spans(
    db: &Connection,
    id: &str,
    stop: &AtomicBool,
    max_bytes: usize,
) -> Result<Vec<Span>> {
    let mut query = db.prepare(
        "SELECT task_id, attempt, state, start_ms, end_ms, cpu_ms, peak_kib, cache, reason, exit_code
         FROM task_attempts WHERE run_id = ? ORDER BY task_id, attempt",
    )?;
    let mut rows = query.query([id])?;
    let mut spans = Vec::new();
    let mut bytes = 0;
    while let Some(row) = rows.next()? {
        check(stop)?;
        let span = Span {
            run_id: id.into(),
            task_id: row.get(0)?,
            attempt: row.get(1)?,
            worker: 0,
            state: row.get(2)?,
            start_ms: row.get(3)?,
            end_ms: row.get(4)?,
            cpu_ms: row.get(5)?,
            peak_kib: row.get(6)?,
            cache: row.get(7)?,
            reason: row.get(8)?,
            exit_code: row.get(9)?,
        };
        bytes += size_of::<Span>()
            + span.task_id.len()
            + id.len()
            + span.reason.as_ref().map_or(0, String::len);
        if bytes > max_bytes {
            return Err(Error::LARGE);
        }
        spans.push(span);
    }
    assign_workers(&mut spans, stop)?;
    Ok(spans)
}

pub(super) fn sequence(db: &Connection, project: &str, id: &str) -> Result<u64> {
    Ok(db.query_row(
        "SELECT coalesce((SELECT max(sequence) FROM task_events WHERE run_id = ?1), 0)
         FROM task_runs WHERE id = ?1 AND project = ?2",
        [id, project],
        |row| row.get(0),
    )?)
}

fn run(row: &Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id":row.get::<_, String>(0)?,
        "project":row.get::<_, String>(1)?,
        "revision":row.get::<_, String>(2)?,
        "state":row.get::<_, String>(3)?,
        "startedMs":row.get::<_, u64>(4)?,
        "finishedMs":row.get::<_, Option<u64>>(5)?
    }))
}

fn runs(db: &Connection, project: &str, mut params: Params) -> Result<Value> {
    let limit = params.limit(25, 100)?;
    let before = params.0.remove("before");
    params.finish()?;
    let cursor: Option<u64> = before
        .as_ref()
        .map(|id| {
            db.query_row(
                "SELECT started_ms FROM task_runs WHERE project = ? AND id = ?",
                [project, id],
                |row| row.get(0),
            )
        })
        .transpose()?;
    let mut query = db.prepare(
        "SELECT id, project, revision, state, started_ms, finished_ms
         FROM task_runs WHERE project = ?1 AND (?2 IS NULL OR (started_ms, id) < (?2, ?3))
         ORDER BY started_ms DESC, id DESC LIMIT ?4",
    )?;
    let mut items = query
        .query_map(params![project, cursor, before, limit + 1], run)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let more = items.len() > limit;
    items.truncate(limit);
    let next = more.then(|| &items[limit - 1]["id"]);
    Ok(json!({"runs":items,"next":next}))
}

fn logs(db: &Connection, id: &str, mut params: Params) -> Result<Value> {
    let task = params.required("task")?;
    let attempt = params
        .required("attempt")?
        .parse::<u32>()
        .map_err(|_| Error::PARAMS)?;
    let stream = params.required("stream")?;
    let offset = params.number("offset", 0)?;
    let limit = params.limit(16384, 65536)?;
    params.finish()?;
    if limit < 4 || !matches!(stream.as_str(), "stdout" | "stderr") {
        return Err(Error::PARAMS);
    }
    let log: String = db.query_row(
        "SELECT CASE WHEN ? = 'stdout' THEN stdout ELSE stderr END
         FROM task_attempts WHERE run_id = ? AND task_id = ? AND attempt = ?",
        params![stream, id, task, attempt],
        |row| row.get(0),
    )?;
    if !log.is_char_boundary(offset) {
        return Err(Error::bad("Use a byte offset from the previous log page"));
    }
    let mut end = (offset + limit).min(log.len());
    while !log.is_char_boundary(end) {
        end -= 1;
    }
    Ok(json!({"text":&log[offset..end],"next":(end < log.len()).then_some(end)}))
}

pub(super) fn get(store: &Store, project: &str, target: &str) -> Result<Value> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut params = Params::parse(query)?;
    let db = store.connection().unchecked_transaction()?;
    if path == "/api/runs" {
        return runs(&db, project, params);
    }
    let tail = path.strip_prefix("/api/runs/").ok_or(Error::MISSING)?;
    let (id, action) = tail.split_once('/').unwrap_or((tail, ""));
    let id = decode(id)?;
    let sequence = sequence(&db, project, &id)?;
    match action {
        "" => {
            let include = params.number("attempts", 1)?;
            if include > 1 {
                return Err(Error::PARAMS);
            }
            params.finish()?;
            let summary = db.query_row(
                "SELECT id, project, revision, state, started_ms, finished_ms
                 FROM task_runs WHERE id = ? AND project = ?",
                [&id, project],
                run,
            )?;
            let count: usize = db.query_row(
                "SELECT count(*) FROM task_profiles WHERE run_id = ?",
                [&id],
                |row| row.get(0),
            )?;
            let attempts = if include == 1 {
                spans(&db, &id, &AtomicBool::new(false), 8 * 1024 * 1024)?
            } else {
                Vec::new()
            };
            Ok(json!({"run":summary,"taskCount":count,"snapshotVersion":1,
                      "sequence":sequence,"attempts":attempts}))
        }
        "events" => {
            let after = params.number("after", 0)? as u64;
            let limit = params.limit(100, 500)?;
            params.finish()?;
            if after > i64::MAX as u64 {
                return Err(Error::PARAMS);
            }
            let events = store.events(&id, after, limit).map_err(|_| Error::STORE)?;
            let next = events.last().map_or(after, |event| event.sequence);
            Ok(json!({"events":events,"next":next}))
        }
        "logs" => logs(&db, &id, params),
        _ => Err(Error::MISSING),
    }
}

struct Params(BTreeMap<String, String>);

pub(super) fn inventory_page(query: &str) -> Result<(usize, usize)> {
    let mut params = Params::parse(query)?;
    let offset = params.number("offset", 0)?;
    let limit = params.limit(50, 100)?;
    params.finish()?;
    if offset.checked_add(limit).is_none() {
        return Err(Error::PARAMS);
    }
    Ok((offset, limit))
}

impl Params {
    fn parse(query: &str) -> Result<Self> {
        let mut params = BTreeMap::new();
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            let (key, value) = pair.split_once('=').ok_or(Error::PARAMS)?;
            if params.insert(decode(key)?, decode(value)?).is_some() {
                return Err(Error::PARAMS);
            }
        }
        Ok(Self(params))
    }

    fn required(&mut self, key: &str) -> Result<String> {
        self.0.remove(key).ok_or(Error::PARAMS)
    }

    fn number(&mut self, key: &str, default: usize) -> Result<usize> {
        self.0
            .remove(key)
            .map_or(Ok(default), |n| n.parse().map_err(|_| Error::PARAMS))
    }

    fn limit(&mut self, default: usize, max: usize) -> Result<usize> {
        let limit = self.number("limit", default)?;
        (1..=max)
            .contains(&limit)
            .then_some(limit)
            .ok_or(Error::PARAMS)
    }

    fn finish(self) -> Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Error::PARAMS)
        }
    }
}

fn decode(s: &str) -> Result<String> {
    let mut result = Vec::with_capacity(s.len());
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        result.push(match b {
            b'%' => {
                let mut digit = || {
                    bytes
                        .next()
                        .and_then(|b| (b as char).to_digit(16))
                        .ok_or(Error::PARAMS)
                };
                (16 * digit()? + digit()?) as u8
            }
            b'+' => b' ',
            _ => b,
        });
    }
    String::from_utf8(result).map_err(|_| Error::PARAMS)
}
