use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use yeti_protocol::{valid_commit, valid_name};
use yeti_worktree::wt_02_overlay::Overlay;

use super::{busy, host};
use crate::d_01_cleanup::{generated, known_workspaces, layout, orphan, stage, trusted};
use crate::d_01_registry::{Config, Record};

pub(super) fn release(overlay: &Overlay) -> Result<()> {
    if let Err(error) = overlay.unmount() {
        if !busy(&error) || !overlay.is_mounted().is_err_and(|e| busy(&e)) {
            return Err(error);
        }
        overlay.mount()?;
        overlay.unmount()?;
    }
    Ok(())
}

fn release_probe(path: &Path) -> Result<()> {
    let tree = path.join("base/tree");
    let layers = path.join("layers");
    let gate = path.join("gate");
    let view = gate.join("view");
    host::check_mounts(path, &[&layers.join("lower"), &view])?;
    layout(path, &["base", "gate", "layers"])?;
    layout(&path.join("base"), &["tree"])?;
    layout(&gate, &["view"])?;
    layout(&tree, &["tracked"])?;
    layout(&layers, &["mount-state", "lower", "upper", "work"])?;
    let tracked = tree.join("tracked");
    let meta = trusted(&tracked)?;
    ensure!(
        meta.is_file() && meta.len() == 4 && fs::read(tracked)? == b"base",
        "unknown probe"
    );
    let uid = layers.join("upper").symlink_metadata()?.uid();
    let overlay = Overlay::new(&tree, &layers, &view, uid, uid);
    if let Err(error) = overlay.is_mounted() {
        if !busy(&error) {
            return Err(error);
        }
    }
    host::chmod(&gate, 0o700)?;
    release(&overlay)?;
    host::discard(path)
}

fn scan(dir: &Path, mut visit: impl FnMut(&Path, &str) -> Result<()>) -> Result<()> {
    host::controlled(dir)?;
    for entry in dir.read_dir()? {
        let path = entry?.path();
        let result = path
            .file_name()
            .and_then(|name| name.to_str())
            .context("invalid path name")
            .and_then(|name| visit(&path, name));
        if let Err(error) = result {
            eprintln!("yetid: keeping {}: {error:#}", path.display());
        }
    }
    Ok(())
}

fn check_importers(parent: &Path) -> Result<()> {
    for entry in parent.read_dir()? {
        let entry = entry?;
        if entry.file_name().as_encoded_bytes().ends_with(b".lock") {
            let path = entry.path();
            ensure!(trusted(&path)?.is_file(), "invalid import lock");
            let file = File::open(path)?;
            ensure!(
                unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0,
                "active import"
            );
        }
    }
    Ok(())
}

pub(super) fn collect(root: &Path, repo: &str, commit: &str, records: &[Record]) -> Result<()> {
    let base = root.join("bases").join(repo).join(commit);
    if host::present(&base)? && orphan(&base, repo, commit, records)? {
        known_workspaces(root, records)?;
        host::collect(&base, &root.join("staging"))?;
    }
    Ok(())
}

pub(super) fn sweep(root: &Path, config: &Config, records: &[Record]) -> Result<()> {
    scan(&root.join("staging"), |path, _| {
        stage(path, false)?;
        host::discard(path)
    })?;
    scan(root, |path, name| {
        if name.starts_with("probe-") {
            ensure!(
                generated(name, "probe-")
                    && !config
                        .repositories
                        .values()
                        .any(|repo| repo.path.starts_with(path)),
                "unknown probe path"
            );
            release_probe(path)?;
        }
        Ok(())
    })?;
    if let Err(error) = known_workspaces(root, records) {
        eprintln!("yetid: deferring base collection: {error:#}");
    }
    scan(&root.join("bases"), |parent, repo| {
        ensure!(
            valid_name(repo) && config.repositories.contains_key(repo),
            "unknown base repository"
        );
        host::controlled(parent)?;
        check_importers(parent)?;
        scan(parent, |path, name| {
            if name.starts_with(".import-") {
                stage(path, true)?;
                host::discard(path)
            } else if let Some(id) = name.strip_prefix('.').and_then(|s| s.strip_suffix(".lock")) {
                ensure!(valid_commit(id), "unknown lock");
                Ok(())
            } else {
                ensure!(valid_commit(name), "unknown base entry");
                collect(root, repo, name, records)
            }
        })
    })
}
