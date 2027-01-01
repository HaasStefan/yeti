use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};

use super::identity::is_digest;
use crate::model::{Access, Config, Graph, Observation, Policy, Task};
use crate::task_03_graph::validate;
use crate::task_05_cache::{Cache, validate_ci_path};

type Readers = BTreeSet<(String, Access)>;
type Writers = BTreeMap<String, Option<Access>>;

#[derive(Clone)]
pub struct Evidence<'a> {
    config: &'a Config,
    tasks: BTreeMap<&'a str, &'a Task>,
    writers: BTreeMap<String, Writers>,
    prior: BTreeMap<String, Vec<String>>,
    children: BTreeMap<String, BTreeSet<String>>,
    readers: BTreeMap<String, Readers>,
    connected: BTreeMap<(String, String), bool>,
    pub(super) warnings: BTreeSet<String>,
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or(".", |(dir, _)| dir)
}

fn operation(kind: Option<Access>) -> &'static str {
    match kind {
        None => "prior write",
        Some(Access::Read) => "read",
        Some(Access::Metadata) => "metadata",
        Some(Access::Absent) => "absent",
        Some(Access::Enumerate) => "enumerate",
        Some(Access::Write) => "write",
        Some(Access::Delete) => "delete",
    }
}

impl<'a> Evidence<'a> {
    pub fn new(
        config: &'a Config,
        graph: &'a Graph,
        prior: BTreeMap<String, String>,
    ) -> Result<Self> {
        ensure!(config.version == 1, "task settings version must be 1");
        config.validate()?;
        validate(&mut graph.clone())?;
        for path in prior.keys() {
            validate_ci_path(path)?;
            ensure!(path != ".", "invalid prior writer path: {path}");
        }
        Ok(Self::resolved(config, graph, prior))
    }

    pub fn warnings(&self) -> &BTreeSet<String> {
        &self.warnings
    }

    pub(super) fn resolved(
        config: &'a Config,
        graph: &'a Graph,
        prior: BTreeMap<String, String>,
    ) -> Self {
        let mut index = Self {
            config,
            tasks: graph
                .tasks
                .iter()
                .map(|task| (task.id.as_str(), task))
                .collect(),
            writers: BTreeMap::new(),
            prior: BTreeMap::new(),
            children: BTreeMap::new(),
            readers: BTreeMap::new(),
            connected: BTreeMap::new(),
            warnings: BTreeSet::new(),
        };
        for (path, writer) in prior {
            index.insert(&path, &writer, None);
            index.prior.entry(writer).or_default().push(path);
        }
        index
    }

    pub fn retire_obsolete(&mut self, cache: &Cache, id: &str) -> Result<()> {
        for path in self.prior.remove(id).unwrap_or_default() {
            let writers = self
                .writers
                .get_mut(&path)
                .context("missing prior writer")?;
            if writers.get(id) == Some(&None) && cache.retire_absent(id, &path)? {
                writers.remove(id);
                if writers.is_empty() {
                    self.writers.remove(&path);
                    if let Some(entries) = self.children.get_mut(parent(&path)) {
                        entries.remove(&path);
                    }
                }
            }
        }
        Ok(())
    }

    fn insert(&mut self, path: &str, writer: &str, kind: Option<Access>) {
        self.writers
            .entry(path.into())
            .or_default()
            .insert(writer.into(), kind);
        self.children
            .entry(parent(path).into())
            .or_default()
            .insert(path.into());
    }

    fn violation(&mut self, policy: Policy, reason: String) -> Result<()> {
        ensure!(policy == Policy::Warn, "{reason}");
        self.warnings.insert(reason);
        Ok(())
    }

    fn precedes(&mut self, predecessor: &str, successor: &str) -> bool {
        *self
            .connected
            .entry((predecessor.into(), successor.into()))
            .or_insert_with(|| {
                let mut visited = BTreeSet::new();
                let mut stack = vec![successor];
                while let Some(id) = stack.pop() {
                    if id == predecessor {
                        return true;
                    }
                    if visited.insert(id) {
                        stack.extend(self.tasks[id].deps.iter().map(String::as_str));
                    }
                }
                false
            })
    }

    fn check_edge(
        &mut self,
        path: &str,
        writer: &str,
        change: Option<Access>,
        reader: &str,
        access: Access,
    ) -> Result<()> {
        if writer != reader && !self.precedes(writer, reader) {
            self.violation(
                self.config.missing_dependency,
                format!(
                    "missing dependency at {path}: {writer} ({}) and {reader} ({}); add {writer} to {reader}.deps",
                    operation(change), operation(Some(access))
                ),
            )?;
        }
        Ok(())
    }

    fn write(&mut self, id: &str, path: &str, kind: Access, require_order: bool) -> Result<()> {
        let mut replaces_version = false;
        for (other, change) in self.writers.get(path).cloned().unwrap_or_default() {
            if other != id {
                let mut writers = [(id, operation(Some(kind))), (&other, operation(change))];
                writers.sort_unstable();
                let [(a, first), (b, second)] = writers;
                if require_order {
                    ensure!(
                        self.precedes(&other, id),
                        "unordered double write at {path}: {a} ({first}) and {b} ({second}); add a dependency or assign distinct output paths"
                    );
                    replaces_version |= change.is_some();
                }
                self.violation(
                    self.config.double_write,
                    format!("double write at {path}: {a} ({first}) and {b} ({second}); assign one writer"),
                )?;
            }
        }
        self.insert(path, id, Some(kind));
        let mut readers = self.readers.get(path).cloned().unwrap_or_default();
        if let Some(directory) = self.readers.get(parent(path)) {
            readers.extend(
                directory
                    .iter()
                    .filter(|(_, kind)| *kind == Access::Enumerate)
                    .cloned(),
            );
        }
        for (reader, access) in readers {
            if replaces_version && self.precedes(&reader, id) {
                continue;
            }
            self.check_edge(path, id, Some(kind), &reader, access)?;
        }
        Ok(())
    }

    pub fn check(
        &mut self,
        id: &str,
        observations: &[Observation],
        verify: impl Fn(&str, &str) -> Result<()>,
    ) -> Result<()> {
        ensure!(self.tasks.contains_key(id), "unknown task: {id}");
        let mut operations = BTreeSet::new();
        let mut changes = BTreeSet::new();
        for obs in observations {
            let path = obs.path.as_str();
            validate_ci_path(path)
                .with_context(|| format!("{id}: invalid evidence path: {path}"))?;
            let valid = match obs.kind {
                Access::Absent | Access::Delete => obs.digest.is_none(),
                _ => obs.digest.as_deref().is_some_and(is_digest),
            };
            ensure!(
                valid,
                "{id}: invalid {} digest at {path}",
                operation(Some(obs.kind))
            );
            ensure!(
                operations.insert((path, obs.kind)),
                "{id}: duplicate observation at {path}"
            );
            if matches!(obs.kind, Access::Write | Access::Delete) {
                ensure!(
                    path != "." && changes.insert(path),
                    "{id}: invalid or conflicting output at {path}"
                );
            }
        }
        self.record(
            id,
            observations,
            self.config.double_write == Policy::Warn,
            verify,
        )
    }

    pub(super) fn check_local(
        &mut self,
        id: &str,
        observations: &[Observation],
        verify: impl Fn(&str, &str) -> Result<()>,
    ) -> Result<()> {
        self.record(id, observations, false, verify)
    }

    fn record(
        &mut self,
        id: &str,
        observations: &[Observation],
        require_order: bool,
        verify: impl Fn(&str, &str) -> Result<()>,
    ) -> Result<()> {
        let changed = |obs: &&Observation| matches!(obs.kind, Access::Write | Access::Delete);
        for obs in observations.iter().filter(changed) {
            self.write(id, &obs.path, obs.kind, require_order)?;
        }
        for obs in observations.iter().filter(|obs| !changed(obs)) {
            let mut paths = vec![obs.path.clone()];
            if obs.kind == Access::Enumerate {
                paths.extend(self.children.get(&obs.path).into_iter().flatten().cloned());
            }
            for path in paths {
                for (writer, change) in self.writers.get(&path).cloned().unwrap_or_default() {
                    if writer != id && change.is_none() {
                        let proof = self
                            .tasks
                            .get(writer.as_str())
                            .context("producer left the graph");
                        proof.and_then(|_| verify(&path, &writer)).with_context(|| {
                            format!("stale or unknown writer {writer} for {path} accessed by {id}; run a clean build")
                        })?;
                    }

                    self.check_edge(&path, &writer, change, id, obs.kind)?;
                }
            }
            self.readers
                .entry(obs.path.clone())
                .or_default()
                .insert((id.into(), obs.kind));
        }
        Ok(())
    }
}
