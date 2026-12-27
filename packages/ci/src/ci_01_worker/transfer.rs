use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use rustix::fs::{RenameFlags, renameat_with};
use yeti_task::model::{Access, Observation};
use yeti_task::task_05_cache::{self as cache, Blobs, ChangeKind};

use super::source::Source;
use crate::ci_01_contract::{Change, Manifest, RunKey, Stage};

pub fn combine(manifests: &[&Manifest]) -> Result<Manifest> {
    let mut paths = BTreeMap::new();
    let mut changes = Vec::new();
    for manifest in manifests {
        manifest.validate()?;
        for change in &manifest.changes {
            ensure!(
                paths.insert(change.path.as_str(), change.kind).is_none(),
                "overlapping CI writers: {}",
                change.path
            );
            changes.push(change.clone());
        }
    }
    for (path, kind) in &paths {
        for (separator, _) in path.match_indices('/') {
            let parent = &path[..separator];
            ensure!(
                matches!(paths.get(parent), None | Some(ChangeKind::Directory))
                    || *kind == ChangeKind::Delete
                        && paths.get(parent) == Some(&ChangeKind::Delete),
                "conflicting CI paths: {parent} and {path}"
            );
        }
    }
    Ok(Manifest { changes })
}

pub(super) fn nodes(manifest: &Manifest) -> Vec<cache::Change> {
    let mut changes: Vec<_> = manifest
        .changes
        .iter()
        .map(|change| cache::Change {
            path: change.path.clone(),
            kind: change.kind,
            mode: change.mode,
            blob: change.blob.as_ref().map(|blob| cache::BlobRef {
                sha256: blob.sha256.clone(),
                size: blob.size,
            }),
        })
        .collect();
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    changes
}

pub(super) fn required(manifest: &Manifest, blobs: &Blobs) -> Result<()> {
    combine(&[manifest])?;
    let mut expected = BTreeSet::new();
    for reference in manifest
        .changes
        .iter()
        .filter_map(|change| change.blob.as_ref())
    {
        let bytes = blobs
            .get(&reference.sha256)
            .context("incomplete CI transfer")?;
        reference.verify(bytes)?;
        expected.insert(&reference.sha256);
    }
    ensure!(expected.len() == blobs.len(), "unexpected CI blob");
    Ok(())
}

pub(super) fn collect(root: &Path, paths: Vec<String>) -> Result<(Manifest, Blobs)> {
    let (changes, blobs) = cache::collect_changes(root, &paths)?;
    let manifest = Manifest {
        changes: changes.into_iter().map(Change::from).collect(),
    };
    manifest.validate()?;
    Ok((manifest, blobs))
}

fn before(root: &Path, after: &[cache::Change]) -> Result<Vec<cache::Change>> {
    let paths = after
        .iter()
        .map(|node| node.path.clone())
        .collect::<Vec<_>>();
    Ok(cache::collect_changes(root, &paths)?.0)
}

pub(super) fn apply(root: &Path, manifest: &Manifest, data: &Blobs) -> Result<()> {
    let after = nodes(manifest);
    cache::replay_changes(root, &before(root, &after)?, &after, data)
}

pub(super) fn check(root: &Path, observation: &Observation) -> Result<()> {
    ensure!(
        cache::observe_ci(root, &observation.path, observation.kind)? == *observation,
        "incorrect CI {:?} evidence: {}",
        observation.kind,
        observation.path
    );
    Ok(())
}

pub fn verify_stage(root: &Path, stage: &Stage, blobs: &Blobs) -> Result<()> {
    stage.validate()?;
    required(&stage.outputs, blobs)?;
    let after = nodes(&stage.outputs);
    let paths: Vec<_> = after.iter().map(|node| node.path.clone()).collect();
    let (before, undo) = cache::collect_changes(root, &paths)?;
    let mut seen = BTreeSet::new();
    let mut changed = Vec::new();
    for input in &stage.observations {
        ensure!(
            seen.insert((&input.path, input.kind)),
            "duplicate CI observation"
        );
        if matches!(input.kind, Access::Write | Access::Delete) {
            changed.push(input);
        } else {
            check(root, input)?;
        }
    }
    for node in &before {
        ensure!(
            node.kind == ChangeKind::Delete || seen.contains(&(&node.path, Access::Read)),
            "missing CI preimage: {}",
            node.path
        );
    }
    cache::replay_changes(root, &before, &after, blobs)?;
    if let Err(error) = changed
        .into_iter()
        .try_for_each(|output| check(root, output))
    {
        cache::replay_changes(root, &after, &before, &undo)
            .context("cannot undo invalid CI stage; retain the private view")?;
        return Err(error);
    }
    Ok(())
}

pub fn publish_from(
    source: &Path,
    path: &Path,
    run: &RunKey,
    outputs: &Manifest,
    blobs: &Blobs,
) -> Result<()> {
    run.validate()?;
    required(outputs, blobs)?;
    let parent = path.parent().context("missing results directory")?;
    let canonical = parent.canonicalize()?;
    ensure!(
        path.file_name()
            .is_some_and(|name| name == run.run_id.as_str())
            && canonical == std::path::absolute(parent)?
            && !canonical.starts_with(source.canonicalize()?),
        "expected a separate private results directory and run ID"
    );
    let directory = File::open(parent)?;
    let staging = tempfile::Builder::new()
        .prefix(".ci-result-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(parent)?;
    let tree = Source::read(source, Some(staging.path()))?;
    ensure!(
        tree.snapshot == run.snapshot,
        "source changed before publication"
    );
    apply(staging.path(), outputs, blobs)?;
    renameat_with(
        &directory,
        staging
            .path()
            .file_name()
            .context("missing staged result")?,
        &directory,
        run.run_id.as_str(),
        RenameFlags::NOREPLACE,
    )
    .context("publish verified CI result without replacing an existing run")?;
    let _ = staging.keep();
    Ok(())
}

pub fn publish(path: &Path, run: &RunKey, outputs: &Manifest, blobs: &Blobs) -> Result<()> {
    publish_from(&std::env::current_dir()?, path, run, outputs, blobs)
}
