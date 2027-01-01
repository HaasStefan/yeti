use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use rustix::fs::{
    AtFlags, Mode, OFlags, RenameFlags, mkdirat, openat, renameat_with, symlinkat, unlinkat,
};
use tempfile::Builder;

use super::files::{split, validate_path};
use super::{Access, Cache, Hit, Node, Workspace};

enum Saved {
    Entry(String),
    Directory(u32),
    Permissions(u32),
}

struct Undo {
    path: String,
    backup: Option<Saved>,
    installed: Option<AtFlags>,
}

impl Undo {
    fn rollback(&self, root: &Workspace, scratch: &File) -> Result<()> {
        let (parent, name) = split(&self.path);
        let parent = root.directory(parent)?;
        if let Some(flags) = self.installed {
            unlinkat(&parent, name, flags)?;
        }
        match &self.backup {
            Some(Saved::Entry(backup)) => renameat_with(
                scratch,
                backup.as_str(),
                &parent,
                name,
                RenameFlags::NOREPLACE,
            )?,
            Some(Saved::Directory(mode) | Saved::Permissions(mode)) => {
                if matches!(self.backup, Some(Saved::Directory(_))) {
                    mkdirat(&parent, name, Mode::from_raw_mode(0o700))?;
                }
                root.directory(&self.path)?
                    .set_permissions(std::fs::Permissions::from_mode(*mode))?;
            }
            None => {}
        }
        Ok(())
    }
}

fn parent_dir(root: &Workspace, path: &str, journal: &mut Vec<Undo>) -> Result<File> {
    match root.directory(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound && path != "." => {
            let (parent, name) = split(path);
            let parent = parent_dir(root, parent, journal)?;
            mkdirat(&parent, name, Mode::from_raw_mode(0o755))?;
            journal.push(Undo {
                path: path.to_owned(),
                backup: None,
                installed: Some(AtFlags::REMOVEDIR),
            });
            Ok(root.directory(path)?)
        }
        result => Ok(result?),
    }
}

fn prepare(scratch: &File, id: &str, node: &Node, blobs: &BTreeMap<String, Vec<u8>>) -> Result<()> {
    match node {
        Node::File { mode, hash } => {
            ensure!(*mode <= 0o777, "unsupported output permissions");
            let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
            let mut file = File::from(openat(scratch, id, flags, Mode::from_raw_mode(0o600))?);
            file.write_all(blobs.get(hash).context("missing staged file")?)?;
            file.set_permissions(std::fs::Permissions::from_mode(*mode))?;
            file.sync_all()?;
        }
        Node::Link { target } => {
            validate_path(target)?;
            symlinkat(target.as_str(), scratch, id)?;
        }
        Node::Directory { mode } => {
            ensure!(*mode <= 0o777, "unsupported directory permissions");
            mkdirat(scratch, id, Mode::from_raw_mode(0o700))?;
        }
        Node::Missing => {}
    }
    Ok(())
}

pub(super) struct Edit<'a> {
    pub path: &'a str,
    pub before: Node,
    pub after: &'a Node,
    pub id: String,
}

impl Edit<'_> {
    fn apply(
        &self,
        root: &Workspace,
        staging: &Workspace,
        journal: &mut Vec<Undo>,
        strict: bool,
    ) -> Result<()> {
        let (parent, name) = split(self.path);
        let parent = if strict {
            root.directory(parent)?
        } else {
            parent_dir(root, parent, journal)?
        };
        let scratch = staging.directory(".")?;
        let mut undo = Undo {
            path: self.path.to_owned(),
            backup: None,
            installed: None,
        };
        if let Node::Directory { mode } = self.before {
            ensure!(
                root.node(self.path)? == self.before,
                "directory changed during replay"
            );
            if matches!(self.after, Node::Directory { .. }) {
                undo.backup = Some(Saved::Permissions(mode));
                journal.push(undo);
                return Ok(());
            }
            unlinkat(&parent, name, AtFlags::REMOVEDIR)
                .context("directory is not removable; check unrelated files")?;
            undo.backup = Some(Saved::Directory(mode));
        } else if self.before != Node::Missing {
            let backup = format!("old-{}", self.id);
            renameat_with(
                &parent,
                name,
                &scratch,
                backup.as_str(),
                RenameFlags::NOREPLACE,
            )?;
            undo.backup = Some(Saved::Entry(backup));
        }
        journal.push(undo);
        let undo = journal.last_mut().context("missing undo record")?;
        if let Some(Saved::Entry(backup)) = &undo.backup {
            ensure!(
                staging.node(backup)? == self.before,
                "output changed during replay"
            );
        }
        if *self.after != Node::Missing {
            renameat_with(
                &scratch,
                self.id.as_str(),
                &parent,
                name,
                RenameFlags::NOREPLACE,
            )?;
            undo.installed = Some(if matches!(self.after, Node::Directory { .. }) {
                AtFlags::REMOVEDIR
            } else {
                AtFlags::empty()
            });
        }
        Ok(())
    }
}

impl Cache {
    pub fn replay(&self, root: &Path, hit: &Hit) -> Result<()> {
        ensure!(
            hit.record.project == self.project
                && hit.root == self.view(root)?
                && hit.record.strong()? == hit.strong
                && hit.record.observations()? == hit.observations,
            "invalid cache hit"
        );
        let workspace = Workspace::open(root)?;
        hit.check_transfer(&workspace)?;
        hit.record.validate(&workspace, false)?;
        let mut changes = Vec::new();
        for (path, after) in &hit.record.outputs {
            let before = workspace
                .node(path)
                .with_context(|| format!("check output {path}"))?;
            if before == *after {
                continue;
            }
            if before != Node::Missing {
                let original = workspace.observe(path, Access::Read, false)?;
                ensure!(
                    hit.record.inputs.binary_search(&original).is_ok()
                        || self.writer(&hit.root, path).is_ok_and(|owner| {
                            owner.task == hit.record.task
                                && owner.outputs.get(path) == Some(&before)
                        }),
                    "output conflict at {path}; move unrelated edits and retry"
                );
            }
            changes.push(Edit {
                path,
                before,
                after,
                id: changes.len().to_string(),
            });
        }
        hit.record.validate(&workspace, false)?;
        apply_edits(
            root,
            workspace,
            changes,
            &hit.blobs,
            hit.imported.is_some(),
            |root| hit.finish_transfer(root),
        )
    }
}

pub(super) fn apply_edits(
    root: &Path,
    mut workspace: Workspace,
    mut changes: Vec<Edit<'_>>,
    blobs: &super::Blobs,
    strict: bool,
    verify: impl FnOnce(&Workspace) -> Result<()>,
) -> Result<()> {
    if changes.is_empty() {
        return verify(&workspace);
    }
    changes.sort_by(|left, right| match (left.after, right.after) {
        (Node::Missing, Node::Missing) => right.path.cmp(left.path),
        (Node::Missing, _) => std::cmp::Ordering::Less,
        (_, Node::Missing) => std::cmp::Ordering::Greater,
        _ => left.path.cmp(right.path),
    });
    let temp = Builder::new().prefix(".yeti-replay-").tempdir_in(root)?;
    workspace.scratch = temp.path().file_name().map(ToOwned::to_owned);
    let staging = Workspace::open(temp.path())?;
    let scratch = staging.directory(".")?;
    for change in &changes {
        prepare(&scratch, &change.id, change.after, blobs)
            .with_context(|| format!("stage output {}", change.path))?;
    }
    let mut journal = Vec::new();
    let apply = || -> Result<()> {
        for change in &changes {
            change
                .apply(&workspace, &staging, &mut journal, strict)
                .with_context(|| format!("replay output {}", change.path))?;
        }
        for change in changes.iter().rev() {
            if matches!(change.after, Node::Link { .. }) {
                workspace.observe(change.path, Access::Read, true)?;
            }
            if let Node::Directory { mode } = change.after {
                workspace
                    .directory(change.path)?
                    .set_permissions(std::fs::Permissions::from_mode(*mode))
                    .with_context(|| format!("restore permissions for {}", change.path))?;
            }
        }
        verify(&workspace)
    };
    if let Err(error) = apply() {
        let mut errors = Vec::new();
        for undo in journal.iter().rev() {
            if let Err(error) = undo.rollback(&workspace, &scratch) {
                errors.push(format!("{}: {error}", undo.path));
            }
        }
        if !errors.is_empty() {
            bail!(
                "{error:#}; rollback failed: {}; recover backups from {}",
                errors.join(", "),
                temp.keep().display()
            );
        }
        return Err(error);
    }
    Ok(())
}
