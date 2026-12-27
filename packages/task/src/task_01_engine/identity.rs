use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde_json::json;

use crate::model::{Graph, Task};
use crate::task_05_cache::weak;

pub(super) struct Identities {
    pub weak: BTreeMap<String, String>,
    pub conditional: BTreeSet<String>,
}

fn guest_path(path: &str) -> Result<Option<String>> {
    match fs::canonicalize(path) {
        Ok(path) => Ok(Some(path.to_str().context("non-UTF-8 guest path")?.into())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("resolve guest path {path}")),
    }
}

fn guest() -> Result<String> {
    let release = Path::new("/proc/sys/kernel/osrelease");
    Ok(serde_json::to_string(&json!({
        "version": 1,
        "platform": [std::env::consts::OS, std::env::consts::ARCH],
        "kernel": release.try_exists()?.then(|| fs::read_to_string(release)).transpose()?,
        "system": guest_path("/run/current-system")?,
        "tools": guest_path("/run/current-system/sw")?,
        "shell": guest_path("/bin/sh")?,
        "root": "/workspace",
        "path": "/run/current-system/sw/bin",
        "home": "/tmp",
        "tmpdir": "/tmp",
        "locale": "C",
    }))?)
}

impl Identities {
    pub fn build(graph: &Graph) -> Result<Self> {
        let guest = guest()?;
        let mut remaining = BTreeMap::new();
        let mut dependents: BTreeMap<&str, Vec<&Task>> = BTreeMap::new();
        let mut ready = Vec::new();
        for task in &graph.tasks {
            remaining.insert(task.id.as_str(), task.deps.len());
            if task.deps.is_empty() {
                ready.push(task);
            }
            for dep in &task.deps {
                dependents.entry(dep).or_default().push(task);
            }
        }
        let mut keys = BTreeMap::new();
        let mut conditional = BTreeSet::new();
        while let Some(task) = ready.pop() {
            let upstream = task
                .deps
                .iter()
                .map(|id| (id, &keys[id]))
                .collect::<BTreeMap<_, _>>();
            let context = serde_json::to_string(&(&guest, upstream))?;
            keys.insert(task.id.clone(), weak(task, &context)?);
            if !task.ignore_env.is_empty()
                || !task.ignore_paths.is_empty()
                || task.deps.iter().any(|id| conditional.contains(id))
            {
                conditional.insert(task.id.clone());
            }
            for next in dependents.remove(task.id.as_str()).unwrap_or_default() {
                let count = remaining
                    .get_mut(next.id.as_str())
                    .context("unknown task")?;
                *count -= 1;
                if *count == 0 {
                    ready.push(next);
                }
            }
        }
        ensure!(
            keys.len() == graph.tasks.len(),
            "check graph prerequisites and cycles"
        );
        Ok(Self {
            weak: keys,
            conditional,
        })
    }
}
