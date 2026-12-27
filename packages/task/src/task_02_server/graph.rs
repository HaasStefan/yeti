use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use rayon::prelude::*;
use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer, Serialize};
use unicode_normalization::UnicodeNormalization;

use super::history::Span;
use super::{Error, Result, check};

const UNSEEN: u32 = u32::MAX;
const MAX_TASKS: usize = 100_000;
const MAX_EDGES: usize = 1_000_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Query {
    pub run_id: String,
    pub snapshot_version: u32,
    pub sequence: Sequence,
    selected: Option<String>,
    #[serde(default)]
    direction: Direction,
    from: Option<String>,
    to: Option<String>,
    #[serde(default = "one")]
    depth: u32,
    #[serde(default)]
    filters: Vec<Filter>,
    #[serde(default, deserialize_with = "time_range")]
    time_range: Option<TimeRange>,
    #[serde(default)]
    expanded: Vec<Branch>,
    #[serde(default)]
    collapsed: Vec<Branch>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TimeRange {
    start_ms: u64,
    end_ms: u64,
}

fn time_range<'de, D: Deserializer<'de>>(
    de: D,
) -> std::result::Result<Option<TimeRange>, D::Error> {
    struct Bounds;

    impl<'de> Visitor<'de> for Bounds {
        type Value = TimeRange;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object with startMs and endMs")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> std::result::Result<TimeRange, A::Error> {
            TimeRange::deserialize(MapAccessDeserializer::new(map))
        }
    }

    de.deserialize_map(Bounds).map(Some)
}

fn one() -> u32 {
    1
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Sequence {
    Number(u64),
    Text(String),
}

#[derive(Deserialize, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Direction {
    #[default]
    Both,
    Upstream,
    Downstream,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Branch {
    task_id: String,
    direction: Direction,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    field: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    value: Option<String>,
}

impl Query {
    pub fn validate(&mut self, sequence: u64) -> Result<()> {
        match &self.sequence {
            Sequence::Number(n) if *n != sequence => return Err(Error::STALE),
            Sequence::Text(s) if s != "latest" => {
                return Err(Error::bad("Use latest or a sequence number"));
            }
            _ => {}
        }
        if self.snapshot_version != 1 || self.depth > MAX_TASKS as u32 {
            return Err(Error::bad(
                "Use snapshotVersion 1 and depth 0 through 100000",
            ));
        }
        if self.filters.len() > 32 {
            return Err(Error::bad("Use at most 32 filters"));
        }
        if self
            .time_range
            .as_ref()
            .is_some_and(|r| r.start_ms >= r.end_ms)
        {
            return Err(Error::bad("Set timeRange.startMs below timeRange.endMs"));
        }
        for f in &mut self.filters {
            f.field = f.field.nfc().collect();
            f.value = f.value.as_ref().map(|v| v.nfc().collect());
            match f.field.as_str() {
                "id" | "name" | "kind" | "package" | "tag" | "state" | "cache" => {}
                "search" if f.value.is_some() => {}
                key if key.starts_with("labels.") && key.len() > 7 => {}
                _ => {
                    return Err(Error::bad(
                        "Use an exact metadata field or search with text",
                    ));
                }
            }
        }
        Ok(())
    }
}

impl Filter {
    fn matches(&self, node: &Node, span: Option<&Span>) -> bool {
        let value = self.value.as_deref();
        let actual = match self.field.as_str() {
            "id" => Some(node.id.as_str()),
            "name" => Some(node.name.as_str()),
            "kind" => node.kind.as_deref(),
            "package" => node.package.as_deref(),
            "state" => span.map(|s| s.state.as_str()),
            "cache" => span.map(|s| s.cache.as_str()),
            "tag" => {
                return value.map_or(node.tags.is_empty(), |v| node.tags.iter().any(|t| t == v));
            }
            "search" => return value.is_some_and(|v| node.id.contains(v) || node.name.contains(v)),
            key => node.labels.get(&key[7..]).map(String::as_str),
        };
        actual == value
    }
}

#[derive(Deserialize)]
pub(super) struct Snapshot {
    version: u32,
    tasks: Vec<Node>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Node {
    pub id: String,
    name: String,
    kind: Option<String>,
    package: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    labels: BTreeMap<String, String>,
    #[serde(default, skip_serializing)]
    deps: Vec<String>,
    #[serde(skip_deserializing)]
    rank: u32,
    #[serde(skip_deserializing)]
    upstream: usize,
    #[serde(skip_deserializing)]
    downstream: usize,
}

pub(super) struct Index {
    pub nodes: Vec<Node>,
    up: Vec<Vec<usize>>,
    down: Vec<Vec<usize>>,
}

pub(super) type Edge = (usize, usize);

#[derive(Default)]
pub(super) struct Selection {
    pub nodes: Vec<usize>,
    pub edges: Vec<Edge>,
    pub no_path: bool,
}

impl Index {
    pub fn build(snapshot: Snapshot, stop: &AtomicBool) -> Result<Self> {
        let mut nodes = snapshot.tasks;
        let len = nodes.len();
        if len > MAX_TASKS || nodes.iter().map(|n| n.deps.len()).sum::<usize>() > MAX_EDGES {
            return Err(Error::LARGE);
        }
        if snapshot.version != 1 {
            return Err(Error::STORE);
        }
        nodes.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        let mut up = vec![Vec::new(); len];
        let mut down = vec![Vec::new(); len];
        let positions: HashMap<_, _> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();
        if positions.len() != len {
            return Err(Error::STORE);
        }
        for (i, n) in nodes.iter().enumerate() {
            check(stop)?;
            for dep in &n.deps {
                let source = *positions.get(dep.as_str()).ok_or(Error::STORE)?;
                up[i].push(source);
                down[source].push(i);
            }
        }
        drop(positions);
        let mut pending = Vec::with_capacity(len);
        let mut ready = Vec::new();
        for (i, n) in nodes.iter_mut().enumerate() {
            n.deps = Vec::new();
            n.upstream = up[i].len();
            n.downstream = down[i].len();
            pending.push(n.upstream);
            if n.upstream == 0 {
                ready.push(i);
            }
        }
        let mut seen = 0;
        while let Some(i) = ready.pop() {
            check(stop)?;
            seen += 1;
            for &j in &down[i] {
                nodes[j].rank = nodes[j].rank.max(nodes[i].rank + 1);
                pending[j] -= 1;
                if pending[j] == 0 {
                    ready.push(j);
                }
            }
        }
        if seen != len {
            return Err(Error::STORE);
        }
        Ok(Self { nodes, up, down })
    }

    fn position(&self, id: &str) -> Result<usize> {
        self.nodes
            .binary_search_by(|n| n.id.as_str().cmp(id))
            .map_err(|_| Error::bad("Choose a task ID from this run"))
    }

    pub fn ranges(&self, spans: &[Span]) -> Vec<Range<usize>> {
        let mut next = 0;
        self.nodes
            .iter()
            .map(|n| {
                let start = next;
                while next < spans.len() && spans[next].task_id == n.id {
                    next += 1;
                }
                start..next
            })
            .collect()
    }

    pub fn select(
        &self,
        q: &Query,
        spans: &[Span],
        ranges: &[Range<usize>],
        stop: &AtomicBool,
    ) -> Result<Selection> {
        let selected = q
            .selected
            .as_deref()
            .map(|s| self.position(s))
            .transpose()?;
        let from = q.from.as_deref().map(|s| self.position(s)).transpose()?;
        let to = q.to.as_deref().map(|s| self.position(s)).transpose()?;
        let mut branches = vec![BranchState::default(); self.nodes.len()];
        for (list, state) in [(&q.expanded, Open::More), (&q.collapsed, Open::Closed)] {
            for b in list {
                let node = &mut branches[self.position(&b.task_id)?];
                let field = match b.direction {
                    Direction::Both => {
                        return Err(Error::bad("Set upstream or downstream for each branch"));
                    }
                    Direction::Upstream => &mut node.up,
                    Direction::Downstream => &mut node.down,
                };
                if *field != Open::Default && *field != state {
                    return Err(Error::bad("Do not expand and collapse the same branch"));
                }
                *field = state;
            }
        }
        let mut visible = vec![false; self.nodes.len()];
        let mut edges = Vec::new();
        let allowed =
            |a: usize, b: usize| branches[a].down != Open::Closed && branches[b].up != Open::Closed;
        if let (Some(a), Some(b)) = (from, to) {
            let (down, up) = rayon::join(
                || {
                    walk(&self.down, a, stop, |i, _, d| {
                        d < q.depth && branches[i].down != Open::Closed
                    })
                },
                || {
                    walk(&self.up, b, stop, |i, _, d| {
                        d < q.depth && branches[i].up != Open::Closed
                    })
                },
            );
            let (down, up) = (down?, up?);
            for (i, v) in visible.iter_mut().enumerate() {
                *v = down[i].saturating_add(up[i]) <= q.depth;
            }
            if !visible.contains(&true) {
                return Ok(Selection {
                    no_path: true,
                    ..Selection::default()
                });
            }
            for (i, list) in self.down.iter().enumerate() {
                check(stop)?;
                if visible[i] {
                    edges.extend(
                        list.iter()
                            .filter(|&&j| {
                                visible[j]
                                    && allowed(i, j)
                                    && down[i].saturating_add(1).saturating_add(up[j]) <= q.depth
                            })
                            .map(|&j| (i, j)),
                    );
                }
            }
        } else if let Some(root) = from.or(to).or(selected) {
            visible[root] = true;
            for (reverse, adj) in [(false, &self.down), (true, &self.up)] {
                if (reverse
                    && (from.is_some() || to.is_none() && q.direction == Direction::Downstream))
                    || (!reverse
                        && (to.is_some() || from.is_none() && q.direction == Direction::Upstream))
                {
                    continue;
                }
                let open = |i, j, d| {
                    d < q.depth
                        && if reverse {
                            allowed(j, i)
                        } else {
                            allowed(i, j)
                        }
                };
                let dist = walk(adj, root, stop, open)?;
                for (i, &d) in dist.iter().enumerate() {
                    check(stop)?;
                    if d == UNSEEN {
                        continue;
                    }
                    visible[i] = true;
                    edges.extend(
                        adj[i]
                            .iter()
                            .filter(|&&j| open(i, j, d))
                            .map(|&j| if reverse { (j, i) } else { (i, j) }),
                    );
                }
            }
            if !q.expanded.is_empty() {
                let mut stack: Vec<_> = visible
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &v)| v.then_some(i))
                    .collect();
                while let Some(i) = stack.pop() {
                    check(stop)?;
                    for (reverse, state, list) in [
                        (false, branches[i].down, &self.down[i]),
                        (true, branches[i].up, &self.up[i]),
                    ] {
                        if state != Open::More {
                            continue;
                        }
                        for &j in list {
                            let (a, b) = if reverse { (j, i) } else { (i, j) };
                            if allowed(a, b) {
                                edges.push((a, b));
                                if !visible[j] {
                                    visible[j] = true;
                                    stack.push(j);
                                }
                            }
                        }
                    }
                }
            }
        } else {
            visible.fill(true);
            for (i, list) in self.down.iter().enumerate() {
                check(stop)?;
                edges.extend(list.iter().filter(|&&j| allowed(i, j)).map(|&j| (i, j)));
            }
        }
        if !q.filters.is_empty() || q.time_range.is_some() {
            visible.par_iter_mut().enumerate().try_for_each(|(i, v)| {
                check(stop)?;
                if *v {
                    let attempts = &spans[ranges[i].clone()];
                    *v = q
                        .filters
                        .iter()
                        .all(|f| f.matches(&self.nodes[i], attempts.last()))
                        && q.time_range.as_ref().is_none_or(|range| {
                            attempts
                                .iter()
                                .any(|span| span.overlaps(range.start_ms, range.end_ms))
                        });
                }
                Ok::<_, Error>(())
            })?;
        }
        edges.retain(|&(a, b)| visible[a] && visible[b]);
        edges.par_sort_unstable();
        edges.dedup();
        check(stop)?;
        let nodes = visible
            .into_iter()
            .enumerate()
            .filter_map(|(i, v)| v.then_some(i))
            .collect();
        Ok(Selection {
            nodes,
            edges,
            no_path: false,
        })
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Open {
    #[default]
    Default,
    More,
    Closed,
}

#[derive(Clone, Copy, Default)]
struct BranchState {
    up: Open,
    down: Open,
}

fn walk(
    adj: &[Vec<usize>],
    root: usize,
    stop: &AtomicBool,
    open: impl Fn(usize, usize, u32) -> bool + Sync,
) -> Result<Vec<u32>> {
    let distances: Vec<_> = (0..adj.len()).map(|_| AtomicU32::new(UNSEEN)).collect();
    distances[root].store(0, Relaxed);
    let mut frontier = vec![root];
    let mut next = Vec::new();
    let mut depth = 0;
    while !frontier.is_empty() {
        check(stop)?;
        let visit = |nodes: &[usize], result: &mut Vec<usize>| {
            for &i in nodes {
                check(stop)?;
                for &j in &adj[i] {
                    if open(i, j, depth)
                        && distances[j]
                            .compare_exchange(UNSEEN, depth + 1, Relaxed, Relaxed)
                            .is_ok()
                    {
                        result.push(j);
                    }
                }
            }
            Ok::<_, Error>(())
        };
        if frontier.len() < 512 {
            visit(&frontier, &mut next)?;
        } else {
            let chunks: Result<Vec<_>> = frontier
                .par_chunks(256)
                .map(|chunk| {
                    let mut result = Vec::new();
                    visit(chunk, &mut result)?;
                    Ok(result)
                })
                .collect();
            for chunk in chunks? {
                next.extend(chunk);
            }
        }
        frontier.clear();
        std::mem::swap(&mut frontier, &mut next);
        depth += 1;
    }
    Ok(distances.into_iter().map(AtomicU32::into_inner).collect())
}
