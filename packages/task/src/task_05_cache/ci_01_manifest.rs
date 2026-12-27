use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail, ensure};
use rustix::fs::{AtFlags, FileType, statat};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};

use super::files::{listing, split};
use super::replay::{Edit, apply_edits};
use super::store::valid_hash;
use super::validate_ci_path;
use super::{
    Access, Cache, Hit, Node, Observation, Pending, Record, Task, Workspace, digest, exclusions,
    fingerprint,
};

pub type Blobs = BTreeMap<String, Vec<u8>>;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BlobRef {
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    File,
    Directory,
    Delete,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    pub path: String,
    pub kind: ChangeKind,
    pub mode: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blob: Option<BlobRef>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub version: u32,
    pub project: String,
    pub task_id: String,
    pub weak: String,
    pub strong: String,
    pub inputs: Vec<Observation>,
    pub final_listings: Vec<Observation>,
    pub ignore_paths: Vec<String>,
    pub changes: Vec<Change>,
    pub checksum: String,
}

impl Change {
    fn from_node(path: &str, node: &Node, blobs: &Blobs) -> Result<Self> {
        let (kind, mode, blob) = match node {
            Node::File { mode, hash } => (
                ChangeKind::File,
                *mode,
                Some(BlobRef {
                    sha256: hash.clone(),
                    size: blobs.get(hash).context("missing output blob")?.len() as u64,
                }),
            ),
            Node::Directory { mode } => (ChangeKind::Directory, *mode, None),
            Node::Missing => (ChangeKind::Delete, 0, None),
            Node::Link { .. } => bail!("CI cannot transfer symbolic links"),
        };
        Ok(Self {
            path: path.into(),
            kind,
            mode,
            blob,
        })
    }

    fn node(&self) -> Result<Node> {
        validate_ci_path(&self.path)?;
        ensure!(self.path != "." && self.mode <= 0o777, "invalid CI change");
        match (self.kind, &self.blob) {
            (ChangeKind::File, Some(blob)) if valid_hash(&blob.sha256) => Ok(Node::File {
                hash: blob.sha256.clone(),
                mode: self.mode,
            }),
            (ChangeKind::Directory, None) => Ok(Node::Directory { mode: self.mode }),
            (ChangeKind::Delete, None) if self.mode == 0 => Ok(Node::Missing),
            _ => bail!("invalid CI change kind, mode or blob"),
        }
    }
}

fn check_observations(observations: &[Observation]) -> Result<()> {
    let mut last = None;
    for input in observations {
        validate_ci_path(&input.path)?;
        let key = (&input.path, input.kind);
        ensure!(
            last.is_none_or(|prev| prev < key),
            "unordered or duplicate CI observations"
        );
        last = Some(key);
        let valid = match input.kind {
            Access::Read | Access::Metadata | Access::Enumerate => {
                input.digest.as_deref().is_some_and(valid_hash)
            }
            Access::Absent => input.digest.is_none(),
            Access::Write | Access::Delete => false,
        };
        ensure!(valid, "invalid CI input evidence");
    }
    Ok(())
}

impl Manifest {
    fn checksum(&self) -> Result<String> {
        fingerprint((
            self.version,
            &self.project,
            &self.task_id,
            &self.weak,
            &self.strong,
            &self.inputs,
            &self.final_listings,
            &self.ignore_paths,
            &self.changes,
        ))
    }

    fn checked(&self) -> Result<(Record, BTreeMap<String, u64>)> {
        ensure!(
            self.version == 1 && self.checksum == self.checksum()?,
            "invalid CI cache version or checksum"
        );
        ensure!(
            valid_hash(&self.weak)
                && valid_hash(&self.strong)
                && (1..=64).contains(&self.project.len())
                && self.project.as_bytes()[0].is_ascii_alphanumeric()
                && self
                    .project
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-_".contains(&c))
                && self
                    .task_id
                    .as_bytes()
                    .first()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || b"_@".contains(c))
                && self
                    .task_id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_@.:/+-".contains(&c)),
            "invalid CI cache identity"
        );
        check_observations(&self.inputs)?;
        check_observations(&self.final_listings)?;
        ensure!(
            self.ignore_paths.windows(2).all(|w| w[0] < w[1]),
            "noncanonical CI policy"
        );
        for pattern in &self.ignore_paths {
            validate_ci_path(pattern)?;
            ensure!(!pattern.starts_with('!'), "inverted CI policy");
        }
        let mut record = Record {
            project: self.project.clone(),
            task: self.task_id.clone(),
            weak: self.weak.clone(),
            inputs: self.inputs.clone(),
            final_listings: self.final_listings.clone(),
            ignore_paths: self.ignore_paths.iter().cloned().collect(),
            outputs: BTreeMap::new(),
            superseded: BTreeSet::new(),
        };
        exclusions(&record.ignore_paths)?;
        ensure!(
            record.strong()? == self.strong,
            "incorrect CI strong fingerprint"
        );
        let mut sizes = BTreeMap::new();
        for change in &self.changes {
            ensure!(
                record
                    .outputs
                    .last_key_value()
                    .is_none_or(|(p, _)| p < &change.path),
                "unordered or duplicate CI changes"
            );
            let node = change.node()?;
            if let Some(blob) = &change.blob {
                ensure!(
                    sizes
                        .insert(blob.sha256.clone(), blob.size)
                        .is_none_or(|old| old == blob.size),
                    "inconsistent CI blob lengths"
                );
            }
            record.outputs.insert(change.path.clone(), node);
        }
        let expected = record
            .inputs
            .iter()
            .filter(|obs| {
                obs.kind == Access::Enumerate
                    && record.affected(obs)
                    && matches!(
                        record.outputs.get(&obs.path),
                        None | Some(Node::Directory { .. })
                    )
            })
            .map(|obs| (&obs.path, obs.kind));
        ensure!(
            expected.eq(record
                .final_listings
                .iter()
                .map(|obs| (&obs.path, obs.kind))),
            "missing or unexpected final directory evidence"
        );
        Ok((record, sizes))
    }

    pub fn blob_sizes(&self) -> Result<BTreeMap<String, u64>> {
        Ok(self.checked()?.1)
    }

    pub fn observations(&self) -> Result<Vec<Observation>> {
        self.checked()?.0.observations()
    }
}

fn verify_blobs(sizes: BTreeMap<String, u64>, blobs: &Blobs) -> Result<()> {
    ensure!(
        blobs.len() == sizes.len(),
        "incomplete or unexpected CI blobs"
    );
    for (hash, size) in sizes {
        let bytes = blobs.get(&hash).context("missing CI output blob")?;
        ensure!(
            bytes.len() as u64 == size && digest(bytes) == hash,
            "invalid CI output blob"
        );
    }
    Ok(())
}

fn export(record: &Record, strong: &str, blobs: &Blobs) -> Result<(Manifest, Blobs)> {
    let mut manifest = Manifest {
        version: 1,
        project: record.project.clone(),
        task_id: record.task.clone(),
        weak: record.weak.clone(),
        strong: strong.into(),
        inputs: record.inputs.clone(),
        final_listings: record.final_listings.clone(),
        ignore_paths: record.ignore_paths.iter().cloned().collect(),
        changes: record
            .outputs
            .iter()
            .map(|(path, node)| Change::from_node(path, node, blobs))
            .collect::<Result<_>>()?,
        checksum: String::new(),
    };
    manifest.checksum = manifest.checksum()?;
    verify_blobs(manifest.blob_sizes()?, blobs)?;
    Ok((manifest, blobs.clone()))
}

impl Pending {
    pub fn export(&self) -> Result<(Manifest, Blobs)> {
        ensure!(self.verified, "replay the imported CI result before export");
        export(&self.record, &self.strong, &self.blobs)
    }
}

fn present(root: &Workspace, path: &str) -> Result<bool> {
    let (parent, name) = split(path);
    let dir = match root.directory(parent) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        result => result?,
    };
    let stat = match statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Err(Errno::NOENT) => return Ok(false),
        result => result?,
    };
    let kind = FileType::from_raw_mode(stat.st_mode);
    ensure!(
        kind.is_dir() || (kind.is_file() && stat.st_nlink == 1),
        "unsupported link or special file in CI view: {path}"
    );
    Ok(true)
}

pub fn observe_ci(root: &Path, path: &str, kind: Access) -> Result<Observation> {
    validate_ci_path(path)?;
    ensure!(
        path != "." || !matches!(kind, Access::Write | Access::Delete),
        "invalid CI root change"
    );
    let workspace = Workspace::open(root)?;
    present(&workspace, path)?;
    workspace.observe(path, kind, false)
}

pub fn collect_changes(root: &Path, paths: &[String]) -> Result<(Vec<Change>, Blobs)> {
    let workspace = Workspace::open(root)?;
    let mut found = BTreeMap::new();
    let mut blobs = Blobs::new();
    for path in paths {
        validate_ci_path(path)?;
        ensure!(
            path != "." && !found.contains_key(path),
            "invalid or duplicate change: {path}"
        );
        present(&workspace, path)?;
        let (node, bytes) = workspace.snapshot(path)?;
        if let Node::File { hash, .. } = &node {
            blobs.entry(hash.clone()).or_insert(bytes);
        }
        let change = Change::from_node(path, &node, &blobs)?;
        ensure!(change.mode <= 0o777, "unsupported CI file mode: {path}");
        found.insert(path, change);
    }
    Ok((found.into_values().collect(), blobs))
}

fn check_changes(workspace: &Workspace, changes: &[Change]) -> Result<BTreeMap<String, Node>> {
    let mut actual = BTreeMap::new();
    for change in changes {
        let path = &change.path;
        let expected = change.node()?;
        present(workspace, path)?;
        let (node, bytes) = workspace.snapshot(path)?;
        ensure!(
            node == expected
                && change
                    .blob
                    .as_ref()
                    .is_none_or(|blob| blob.size == bytes.len() as u64),
            "CI change does not match workspace: {path}"
        );
        ensure!(
            actual.insert(path.clone(), node).is_none(),
            "duplicate CI change: {path}"
        );
    }
    Ok(actual)
}

pub fn replay_changes(
    root: &Path,
    before: &[Change],
    after: &[Change],
    blobs: &Blobs,
) -> Result<()> {
    let workspace = Workspace::open(root)?;
    let mut original = check_changes(&workspace, before)?;
    let mut nodes = BTreeMap::new();
    let mut sizes = BTreeMap::new();
    for change in after {
        let node = change.node()?;
        ensure!(
            nodes.insert(&change.path, node).is_none(),
            "duplicate CI change: {}",
            change.path
        );
        if let Some(blob) = &change.blob {
            ensure!(
                sizes
                    .insert(blob.sha256.clone(), blob.size)
                    .is_none_or(|old| old == blob.size),
                "inconsistent CI blob lengths"
            );
        }
    }
    verify_blobs(sizes, blobs)?;
    let mut edits = Vec::new();
    for (path, node) in &nodes {
        let previous = original
            .remove(*path)
            .context("missing CI change precondition")?;
        if previous != *node {
            edits.push(Edit {
                path,
                before: previous,
                after: node,
                id: edits.len().to_string(),
            });
        }
    }
    ensure!(original.is_empty(), "missing CI output");
    apply_edits(root, workspace, edits, blobs, true, |view| {
        check_changes(view, after)?;
        Ok(())
    })
}

impl Record {
    fn check_target(&self, root: &Workspace) -> Result<()> {
        let mut reads = BTreeSet::new();
        for input in &self.inputs {
            present(root, &input.path)?;
            if input.kind == Access::Read {
                reads.insert(&input.path);
            }
        }
        for (path, node) in &self.outputs {
            ensure!(
                !present(root, path)? || reads.contains(path),
                "CI output lacks a verified preimage: {path}"
            );
            let parent = split(path).0;
            if node != &Node::Missing
                && !matches!(self.outputs.get(parent), Some(Node::Directory { .. }))
            {
                ensure!(
                    !self.outputs.contains_key(parent) && root.directory(parent).is_ok(),
                    "CI output has no directory: {path}"
                );
            }
        }
        for observation in &self.final_listings {
            let path = &observation.path;
            let mut entries: BTreeMap<_, _> =
                listing(&root.directory(path)?)?.into_iter().collect();
            for (child, node) in &self.outputs {
                let (parent, name) = split(child);
                if parent != path {
                    continue;
                }
                match node {
                    Node::Missing => {
                        entries.remove(name.as_bytes());
                    }
                    Node::Directory { .. } => {
                        entries.insert(name.as_bytes().to_vec(), 0o040000);
                    }
                    Node::File { .. } => {
                        entries.insert(name.as_bytes().to_vec(), 0o100000);
                    }
                    Node::Link { .. } => bail!("unsupported CI link"),
                }
            }
            let current = root.node(path)?;
            let dir = self.outputs.get(path).unwrap_or(&current);
            let expected = fingerprint((dir, entries.into_iter().collect::<Vec<_>>()))?;
            ensure!(
                observation.digest.as_ref() == Some(&expected),
                "invalid final CI listing: {path}"
            );
        }
        Ok(())
    }
}

impl Hit {
    pub fn export(&self) -> Result<(Manifest, Blobs)> {
        ensure!(
            self.verified() && self.record.observations()? == self.observations,
            "unverified CI result"
        );
        export(&self.record, &self.strong, &self.blobs)
    }

    pub(super) fn check_transfer(&self, root: &Workspace) -> Result<()> {
        if let Some(verified) = &self.imported {
            verified.store(false, Ordering::Release);
            self.record.check_target(root)?;
        }
        Ok(())
    }

    pub(super) fn finish_transfer(&self, root: &Workspace) -> Result<()> {
        let Some(verified) = &self.imported else {
            return Ok(());
        };
        self.record.validate(root, true)?;
        for (path, node) in &self.record.outputs {
            ensure!(
                root.node(path)? == *node,
                "CI output verification failed: {path}"
            );
        }
        verified.store(true, Ordering::Release);
        Ok(())
    }
}

impl Cache {
    pub fn publish_ordered_at(
        &self,
        root: &Path,
        mut entries: Vec<Pending>,
        owners: &BTreeMap<String, String>,
    ) -> Result<()> {
        self.view(root)?;
        let workspace = Workspace::open(root)?;
        let mut claimed = BTreeSet::new();
        for entry in &mut entries {
            let record = &mut entry.record;
            for path in record.outputs.keys() {
                let owner = owners
                    .get(path)
                    .with_context(|| format!("missing final CI writer: {path}"))?;
                if owner == &record.task {
                    claimed.insert(path.clone());
                } else {
                    record.superseded.insert(path.clone());
                }
            }
            record
                .outputs
                .retain(|path, _| !record.superseded.contains(path));
            record
                .final_listings
                .retain(|listing| !record.superseded.contains(&listing.path));
            let parents: BTreeSet<_> = record.superseded.iter().map(|p| split(p).0).collect();
            for listing in &mut record.final_listings {
                if parents.contains(listing.path.as_str()) {
                    *listing = workspace.observe(&listing.path, Access::Enumerate, false)?;
                }
            }
        }
        ensure!(
            claimed.len() == owners.len(),
            "unknown final CI writer or output"
        );
        self.publish_at(root, entries, false)
    }

    pub fn publish_at(
        &self,
        root: &Path,
        mut entries: Vec<Pending>,
        cache_enabled: bool,
    ) -> Result<()> {
        let view = self.view(root)?;
        let workspace = Workspace::open(root)?;
        let mut tasks = BTreeSet::new();
        let mut outputs = BTreeMap::<_, Vec<_>>::new();
        for entry in &mut entries {
            ensure!(
                tasks.insert(&entry.record.task),
                "duplicate CI result for {}",
                entry.record.task
            );
            ensure!(
                entry.verified && entry.record.project == self.project,
                "unverified CI result"
            );
            for (path, node) in &entry.record.outputs {
                validate_ci_path(path)?;
                ensure!(
                    !matches!(node, Node::Link { .. }),
                    "unsupported CI output link"
                );
                outputs.entry(path).or_default().push(node);
            }
            entry.root.clone_from(&view);
        }
        for (path, candidates) in outputs {
            ensure!(
                !cache_enabled || candidates.len() == 1,
                "multiple CI writers for {path}"
            );
            present(&workspace, path)?;
            ensure!(
                candidates.contains(&&workspace.node(path)?),
                "CI result does not match accepted output: {path}"
            );
        }
        self.commit(entries, cache_enabled)
    }

    fn candidate(
        &self,
        root: &Workspace,
        weak: &str,
        task: &Task,
        manifest: &Manifest,
    ) -> Result<(Record, BTreeMap<String, u64>)> {
        ensure!(
            manifest.project == self.project
                && manifest.task_id == task.id
                && manifest.weak == weak,
            "CI project, task or guest fingerprint mismatch"
        );
        let (record, sizes) = manifest.checked()?;
        ensure!(
            record.ignore_paths == task.ignore_paths.iter().cloned().collect::<BTreeSet<_>>(),
            "CI cache policy mismatch"
        );
        record.check_target(root)?;
        record.validate(root, false)?;
        Ok((record, sizes))
    }

    pub fn preflight(
        &self,
        root: &Path,
        weak: &str,
        task: &Task,
        manifest: &Manifest,
    ) -> Result<BTreeMap<String, u64>> {
        self.view(root)?;
        Ok(self
            .candidate(&Workspace::open(root)?, weak, task, manifest)?
            .1)
    }

    pub fn import(
        &self,
        root: &Path,
        weak: &str,
        task: &Task,
        manifest: Manifest,
        blobs: Blobs,
    ) -> Result<Hit> {
        let view = self.view(root)?;
        let workspace = Workspace::open(root)?;
        let (record, sizes) = self.candidate(&workspace, weak, task, &manifest)?;
        verify_blobs(sizes, &blobs)?;
        record.validate(&workspace, false)?;
        Ok(Hit {
            observations: record.observations()?,
            strong: manifest.strong,
            root: view,
            record,
            blobs,
            imported: Some(AtomicBool::new(false)),
            _lease: self.lease()?,
        })
    }
}
