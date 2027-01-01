mod ci_01_manifest;
mod files;
mod ownership;
mod replay;
mod store;
mod task_08_inventory;

pub use ci_01_manifest::{
    BlobRef, Blobs, Change, ChangeKind, Manifest, collect_changes, observe_ci, replay_changes,
};
pub use task_08_inventory::EvictionError;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, ensure};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::model::{Access, Observation, Task};
use files::{Node, Workspace};

pub struct Cache {
    db: Connection,
    project: String,
    files: PathBuf,
    root: Option<PathBuf>,
}

pub struct Hit {
    pub observations: Vec<Observation>,
    pub strong: String,
    root: PathBuf,
    record: Record,
    blobs: BTreeMap<String, Vec<u8>>,
    imported: Option<AtomicBool>,
    _lease: File,
}

pub struct Pending {
    pub strong: String,
    root: PathBuf,
    record: Record,
    blobs: BTreeMap<String, Vec<u8>>,
    verified: bool,
}

impl Hit {
    fn verified(&self) -> bool {
        self.imported
            .as_ref()
            .is_none_or(|done| done.load(Ordering::Acquire))
    }

    pub fn into_pending(self) -> Pending {
        Pending {
            verified: self.verified(),
            strong: self.strong,
            root: self.root,
            record: self.record,
            blobs: self.blobs,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    project: String,
    task: String,
    weak: String,
    inputs: Vec<Observation>,
    final_listings: Vec<Observation>,
    outputs: BTreeMap<String, Node>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    superseded: BTreeSet<String>,
    ignore_paths: BTreeSet<String>,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn fingerprint(value: impl Serialize) -> Result<String> {
    Ok(digest(&serde_json::to_vec(&value)?))
}

fn exclusions(paths: &BTreeSet<String>) -> Result<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    for pattern in paths {
        builder.add(GlobBuilder::new(pattern).literal_separator(true).build()?);
    }
    Ok(builder.build()?)
}

pub fn weak(task: &Task, context: &str) -> Result<String> {
    let ignored = task.ignore_env.iter().collect::<BTreeSet<_>>();
    let environment = task
        .env
        .iter()
        .map(|(key, value)| (key, (!ignored.contains(key)).then_some(value)))
        .collect::<BTreeMap<_, _>>();
    fingerprint((
        "yeti-task-v1",
        &task.id,
        &task.command,
        &task.cwd,
        task.deps.iter().collect::<BTreeSet<_>>(),
        environment,
        ignored,
        task.ignore_paths.iter().collect::<BTreeSet<_>>(),
        (task.cpu, task.memory_mib, task.weight, task.priority),
        context,
    ))
}

pub fn observe(root: &Path, path: &str, kind: Access) -> Result<Observation> {
    Workspace::open(root)?.observe(path, kind, false)
}

pub(crate) fn validate_ci_path(path: &str) -> Result<()> {
    files::validate_path(path)?;
    ensure!(
        path.len() < 4096
            && !path
                .split('/')
                .any(|part| part.len() > 255 || part.eq_ignore_ascii_case(".git"))
            && !matches!(path.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic()),
        "unsupported CI workspace path"
    );
    Ok(())
}

impl Record {
    fn strong(&self) -> Result<String> {
        fingerprint((&self.weak, &self.inputs))
    }

    fn affected(&self, input: &Observation) -> bool {
        self.outputs.contains_key(&input.path)
            || self.superseded.contains(&input.path)
            || (input.kind == Access::Enumerate
                && self.outputs.keys().chain(&self.superseded).any(|path| {
                    path.rsplit_once('/').map_or(".", |(parent, _)| parent) == input.path
                }))
    }

    fn observations(&self) -> Result<Vec<Observation>> {
        let mut all = self.inputs.clone();
        for (path, node) in &self.outputs {
            all.push(node.change(path)?);
        }
        all.sort();
        Ok(all)
    }

    fn validate(&self, root: &Workspace, after: bool) -> Result<()> {
        let ignored = exclusions(&self.ignore_paths)?;
        if after {
            for listing in &self.final_listings {
                let path = &listing.path;
                ensure!(
                    root.observe(path, Access::Enumerate, false)? == *listing,
                    "generated listing changed: {path}"
                );
            }
        }
        for input in &self.inputs {
            ensure!(
                !matches!(input.kind, Access::Write | Access::Delete),
                "invalid cached input"
            );
            if after && self.affected(input) {
                continue;
            }
            let path = &input.path;
            let skip = ignored.is_match(path) && !self.outputs.contains_key(path);
            let current = root.observe(path, input.kind, skip)?;
            ensure!(current == *input, "input changed: {path}; rerun the task");
        }
        Ok(())
    }
}

impl Cache {
    pub fn stage(
        &self,
        root: &Path,
        weak: &str,
        task_id: &str,
        observations: &[Observation],
    ) -> Result<Pending> {
        self.snapshot(root, weak, task_id, observations, BTreeSet::new())
    }

    pub fn stage_task(
        &self,
        root: &Path,
        weak: &str,
        task: &Task,
        observations: &[Observation],
    ) -> Result<Pending> {
        self.snapshot(
            root,
            weak,
            &task.id,
            observations,
            task.ignore_paths.iter().cloned().collect(),
        )
    }

    fn snapshot(
        &self,
        root: &Path,
        weak: &str,
        task_id: &str,
        observations: &[Observation],
        ignore_paths: BTreeSet<String>,
    ) -> Result<Pending> {
        let view = self.view(root)?;
        let root = Workspace::open(root)?;
        let ignored = exclusions(&ignore_paths)?;
        let mut blobs = BTreeMap::new();
        let mut record = Record {
            project: self.project.clone(),
            task: task_id.to_owned(),
            weak: weak.to_owned(),
            inputs: Vec::new(),
            final_listings: Vec::new(),
            outputs: BTreeMap::new(),
            superseded: BTreeSet::new(),
            ignore_paths,
        };
        let mut changes = BTreeMap::new();
        for observation in observations {
            files::validate_path(&observation.path)?;
            match observation.kind {
                Access::Write | Access::Delete => {
                    changes.insert(&observation.path, observation);
                }
                _ => record.inputs.push(observation.clone()),
            }
        }
        for (path, change) in changes {
            ensure!(path != ".", "cannot cache a workspace root change");
            let (node, bytes) = root
                .snapshot(path)
                .with_context(|| format!("snapshot {path}"))?;
            let actual = node.change(path)?;
            ensure!(
                actual.kind == change.kind && (change.digest.is_none() || change == &actual),
                "output changed: {path}; rerun the task"
            );
            if let Node::File { hash, .. } = &node {
                blobs.insert(hash.clone(), bytes);
            }
            if let Node::Directory { mode } | Node::File { mode, .. } = &node {
                ensure!(*mode <= 0o777, "unsupported permissions for output: {path}");
            }
            if matches!(node, Node::Link { .. }) {
                root.observe(path, Access::Read, true)?;
            }
            record.outputs.insert(path.clone(), node);
        }
        for input in &mut record.inputs {
            if input.kind == Access::Read
                && ignored.is_match(&input.path)
                && !record.outputs.contains_key(&input.path)
            {
                ensure!(
                    *input == root.observe(&input.path, input.kind, false)?,
                    "input changed: {}; rerun the task",
                    input.path
                );
                *input = root.observe(&input.path, input.kind, true)?;
            }
        }
        record.inputs.sort();
        record.inputs.dedup();
        for listing in &record.inputs {
            if listing.kind == Access::Enumerate
                && record.affected(listing)
                && matches!(
                    record.outputs.get(&listing.path),
                    None | Some(Node::Directory { .. })
                )
            {
                record.final_listings.push(root.observe(
                    &listing.path,
                    Access::Enumerate,
                    false,
                )?);
            }
        }
        record.validate(&root, true)?;
        Ok(Pending {
            verified: true,
            strong: record.strong()?,
            root: view,
            record,
            blobs,
        })
    }
}
