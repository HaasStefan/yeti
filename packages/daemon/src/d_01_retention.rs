use std::collections::HashMap;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Read, Seek};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, lchown, symlink};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use yeti_worktree::git_01_private::{fingerprint, materialize};

fn copy_file(source: &Path, target: &Path) -> Result<()> {
    let mut from = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(source)?;
    let mut to = OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(target)?;
    let len = from.metadata()?.len();
    ensure!(io::copy(&mut from, &mut to)? == len, "incomplete file copy");
    from.rewind()?;
    to.rewind()?;
    let mut original = [0; 65536];
    let mut copied = [0; 65536];
    loop {
        let n = from.read(&mut original)?;
        if n == 0 {
            ensure!(to.metadata()?.len() == len, "incorrect file length");
            return Ok(());
        }
        to.read_exact(&mut copied[..n])?;
        ensure!(original[..n] == copied[..n], "file copy mismatch");
    }
}

fn copy_tree(view: &Path, saved: &Path, uid: u32) -> Result<()> {
    let mut pending = vec![(view.to_owned(), saved.to_owned())];
    let mut links: HashMap<(u64, u64), PathBuf> = HashMap::new();
    let mut dirs = Vec::new();
    while let Some((source, target)) = pending.pop() {
        let meta = source.symlink_metadata()?;
        ensure!(meta.uid() == uid, "unexpected file owner");
        if meta.is_dir() {
            fs::create_dir(&target)?;
            for entry in source.read_dir()? {
                let entry = entry?;
                pending.push((entry.path(), target.join(entry.file_name())));
            }
            dirs.push(target.clone());
        } else if meta.is_symlink() {
            symlink(source.read_link()?, &target)?;
        } else {
            ensure!(meta.is_file(), "cannot retain a special file");
            if meta.nlink() > 1 {
                let key = (meta.dev(), meta.ino());
                if let Some(existing) = links.get(&key) {
                    fs::hard_link(existing, &target)?;
                    continue;
                }
                links.insert(key, target.clone());
            }
            copy_file(&source, &target)?;
        }
        lchown(&target, Some(uid), Some(meta.gid()))?;
        if !meta.is_symlink() {
            fs::set_permissions(&target, Permissions::from_mode(meta.mode() & 0o7777))?;
            if meta.is_file() {
                File::open(&target)?.sync_all()?;
            }
        }
    }
    ensure!(
        fingerprint(view)? == fingerprint(saved)?,
        "retained tree mismatch"
    );
    for dir in dirs.iter().rev() {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}

pub fn retain(
    view: &Path,
    objects: &Path,
    staging: &Path,
    destination: &Path,
    uid: u32,
    gid: u32,
) -> Result<()> {
    let private = tempfile::Builder::new()
        .prefix("save-")
        .tempdir_in(staging)?;
    let copy = private.path().join("tree");
    copy_tree(view, &copy, uid)?;
    materialize(&copy, objects, uid, gid)?;
    for dir in [".git/objects/pack", ".git/objects/info", ".git", ""] {
        let path = copy.join(dir);
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.is_dir() && meta.uid() == uid,
            "invalid retained ownership"
        );
        File::open(path)?.sync_all()?;
    }
    ensure!(
        matches!(destination.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound),
        "retained path already in use"
    );
    let parent = File::open(destination.parent().context("missing saved parent")?)?;
    fs::rename(&copy, destination)?;
    parent.sync_all()?;
    File::open(private.path())?.sync_all()?;
    Ok(())
}
