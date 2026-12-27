use std::collections::{VecDeque, hash_map::RandomState};
use std::hash::BuildHasher;
use std::ops::Range;
use std::sync::{Arc, atomic::AtomicBool};
use std::time::{Duration, Instant};

use rayon::ThreadPool;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

use super::graph::{Edge, Index, Query, Selection, Snapshot};
use super::history::{self, Span};
use super::{Error, Result, check};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Request {
    pub request_id: String,
    limit: Option<usize>,
    query: Option<Query>,
    view_id: Option<String>,
    previous_view_id: Option<String>,
    cursor: Option<String>,
}

struct View {
    id: String,
    run_id: String,
    sequence: u64,
    index: Arc<Index>,
    spans: Vec<Span>,
    ranges: Vec<Range<usize>>,
    selection: Selection,
    delta: Option<Delta>,
    accessed: Instant,
    complete: bool,
}

struct Delta {
    previous: String,
    changed: Selection,
    removed: Selection,
}

fn difference<T: Copy + Ord>(left: &[T], right: &[T], changed: impl Fn(T) -> bool) -> Vec<T> {
    let mut other = right.iter().peekable();
    left.iter()
        .copied()
        .filter(|item| {
            while other.peek().is_some_and(|&x| x < item) {
                other.next();
            }
            other.peek() != Some(&item) || changed(*item)
        })
        .collect()
}

impl View {
    fn attempts(&self, i: usize) -> &[Span] {
        &self.spans[self.ranges[i].clone()]
    }

    fn difference(&self, old: &Self, updates: bool) -> Selection {
        let nodes = difference(&self.selection.nodes, &old.selection.nodes, |i| {
            updates && self.attempts(i) != old.attempts(i)
        });
        let edges = difference(&self.selection.edges, &old.selection.edges, |_| false);
        Selection {
            nodes,
            edges,
            no_path: false,
        }
    }

    fn edge(&self, &(i, j): &Edge) -> Value {
        json!({"from":self.index.nodes[i].id,"to":self.index.nodes[j].id})
    }

    fn node(&self, &i: &usize) -> Value {
        let mut node = json!(self.index.nodes[i]);
        let attempts = self.attempts(i);
        node["attempts"] = json!(attempts);
        node["state"] = json!(attempts.last().map(|s| &s.state));
        node["cache"] = json!(attempts.last().map(|s| &s.cache));
        node
    }

    fn page(&mut self, key: &RandomState, request: &str, start: usize, limit: usize) -> Value {
        self.accessed = Instant::now();
        let items = self.delta.as_ref().map_or(&self.selection, |d| &d.changed);
        let end = start + limit;
        let mut count = items.nodes.len().max(items.edges.len());
        let empty = if self.selection.no_path {
            Some("no_path")
        } else if self.selection.nodes.is_empty() {
            Some("no_matches")
        } else {
            None
        };
        let mut data = json!({
            "requestId":request,"viewId":self.id,"snapshotVersion":1,"sequence":self.sequence,
            "nodes":page(&items.nodes,start,end).iter().map(|i| self.node(i)).collect::<Vec<_>>(),
            "edges":page(&items.edges,start,end).iter().map(|e| self.edge(e)).collect::<Vec<_>>(),
            "empty":empty
        });
        if let Some(delta) = &self.delta {
            let removed = &delta.removed;
            count = count.max(removed.nodes.len()).max(removed.edges.len());
            data["previousViewId"] = json!(delta.previous);
            data["removedNodes"] = json!(
                page(&removed.nodes, start, end)
                    .iter()
                    .map(|&i| &self.index.nodes[i].id)
                    .collect::<Vec<_>>()
            );
            data["removedEdges"] = json!(
                page(&removed.edges, start, end)
                    .iter()
                    .map(|e| self.edge(e))
                    .collect::<Vec<_>>()
            );
        }
        self.complete |= end >= count;
        data["next"] = json!((end < count).then(|| cursor(key, &self.id, end)));
        data
    }
}

fn page<T>(slice: &[T], start: usize, end: usize) -> &[T] {
    &slice[start.min(slice.len())..end.min(slice.len())]
}

fn cursor(key: &RandomState, view: &str, offset: usize) -> String {
    format!("{}.{:016x}", offset, key.hash_one((view, offset)))
}

pub(super) struct Views {
    pool: ThreadPool,
    cache: VecDeque<View>,
    key: RandomState,
    serial: u64,
}

impl Views {
    pub fn new(workers: usize) -> anyhow::Result<Self> {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()?;
        Ok(Self {
            pool,
            cache: VecDeque::new(),
            key: RandomState::new(),
            serial: 0,
        })
    }

    pub fn execute(
        &mut self,
        db: &Connection,
        project: &str,
        req: Request,
        stop: &AtomicBool,
    ) -> Result<Value> {
        check(stop)?;
        let limit = req.limit.unwrap_or(100);
        if !(1..=500).contains(&limit) {
            return Err(Error::bad("Use a page limit of 1 through 500"));
        }
        self.cache
            .retain(|v| v.accessed.elapsed() < Duration::from_secs(300));
        let Some(mut q) = req.query else {
            let (Some(id), Some(token), None) = (req.view_id, req.cursor, req.previous_view_id)
            else {
                return Err(Error::bad("Send query or viewId with cursor"));
            };
            let view = self
                .cache
                .iter_mut()
                .find(|v| v.id == id)
                .ok_or(Error::STALE)?;
            let offset = token
                .split_once('.')
                .and_then(|(s, _)| s.parse().ok())
                .ok_or(Error::STALE)?;
            if token != cursor(&self.key, &id, offset) {
                return Err(Error::STALE);
            }
            return Ok(view.page(&self.key, &req.request_id, offset, limit));
        };
        if req.view_id.is_some() || req.cursor.is_some() {
            return Err(Error::STALE);
        }
        let previous = req
            .previous_view_id
            .map(|id| {
                self.cache
                    .iter()
                    .find(|v| v.id == id && v.run_id == q.run_id && v.complete)
                    .ok_or(Error::STALE)
            })
            .transpose()?;
        let tx = db.unchecked_transaction()?;
        let sequence = history::sequence(&tx, project, &q.run_id)?;
        q.validate(sequence)?;
        let cached = self.cache.iter().rev().find(|v| v.run_id == q.run_id);
        let index = if let Some(v) = cached {
            v.index.clone()
        } else {
            let mut statement =
                tx.prepare("SELECT graph FROM task_runs WHERE id = ? AND project = ?")?;
            let mut rows = statement.query([&q.run_id, project])?;
            let raw = rows
                .next()?
                .ok_or(Error::MISSING)?
                .get_ref(0)?
                .as_bytes()
                .map_err(|_| Error::STORE)?;
            if raw.len() > 64 * 1024 * 1024 {
                return Err(Error::LARGE);
            }
            check(stop)?;
            let snapshot: Snapshot = serde_json::from_slice(raw).map_err(|_| Error::STORE)?;
            Arc::new(Index::build(snapshot, stop)?)
        };
        let spans = history::spans(&tx, &q.run_id, stop, 64 * 1024 * 1024)?;
        drop(tx);
        let ranges = index.ranges(&spans);
        let selection = self
            .pool
            .install(|| index.select(&q, &spans, &ranges, stop))?;
        self.serial += 1;
        let mut view = View {
            id: format!("{:016x}", self.key.hash_one(self.serial)),
            run_id: q.run_id,
            sequence,
            index,
            spans,
            ranges,
            selection,
            delta: None,
            accessed: Instant::now(),
            complete: false,
        };
        if let Some(old) = previous {
            view.delta = Some(Delta {
                previous: old.id.clone(),
                changed: view.difference(old, true),
                removed: old.difference(&view, false),
            });
        }
        check(stop)?;
        let data = view.page(&self.key, &req.request_id, 0, limit);
        if self.cache.len() == 8 {
            self.cache.pop_front();
        }
        self.cache.push_back(view);
        Ok(data)
    }
}
