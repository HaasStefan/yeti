use std::collections::BTreeMap;
use std::fs::{self, File, Permissions};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, open, openat, statat};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use yeti_protocol::valid_commit;
use yeti_task::task_05_cache::{self as cache, Blobs, ChangeKind};

use crate::ci_01_contract::{BlobRef, Snapshot, validate_path};

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let result = Command::new("git")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .current_dir(root)
        .args([
            "--git-dir=.git",
            "--work-tree=.",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .context("read Git snapshot")?;
    ensure!(
        result.status.success(),
        "cannot read committed Git snapshot"
    );
    Ok(result.stdout)
}

fn object(sha256: bool, kind: &str, bytes: &[u8]) -> Vec<u8> {
    let header = format!("{kind} {}\0", bytes.len());
    if sha256 {
        Sha256::new()
            .chain_update(header)
            .chain_update(bytes)
            .finalize()
            .to_vec()
    } else {
        Sha1::new()
            .chain_update(header)
            .chain_update(bytes)
            .finalize()
            .to_vec()
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(result, "{byte:02x}").unwrap();
    }
    result
}

fn head(root: &Path) -> Result<Snapshot> {
    let value = String::from_utf8(git(root, &["rev-parse", "--verify", "HEAD^{commit}"])?)?;
    let commit = value.trim_end();
    ensure!(valid_commit(commit), "expected a full Git commit");
    let raw = git(root, &["cat-file", "commit", commit])?;
    ensure!(
        hex(&object(commit.len() == 64, "commit", &raw)) == commit,
        "wrong Git commit digest"
    );
    let tree = raw
        .split(|&b| b == b'\n')
        .next()
        .and_then(|line| line.strip_prefix(b"tree "))
        .context("missing Git tree")?;
    let snapshot = Snapshot {
        commit: commit.to_owned(),
        tree: std::str::from_utf8(tree)?.to_owned(),
    };
    snapshot.validate()?;
    Ok(snapshot)
}

struct Entry {
    mode: u32,
    digest: Vec<u8>,
}

pub(super) struct Source {
    pub snapshot: Snapshot,
    entries: BTreeMap<String, Entry>,
}

fn flags() -> OFlags {
    OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK
}

impl Source {
    pub fn read(root: &Path, destination: Option<&Path>) -> Result<Self> {
        ensure!(
            root.join(".git").symlink_metadata()?.is_dir(),
            "expected a Git checkout"
        );
        let dir = File::from(open(root, flags() | OFlags::DIRECTORY, Mode::empty())?);
        let mut source = Self {
            snapshot: head(root)?,
            entries: BTreeMap::new(),
        };
        let digest = source.walk(&dir, "", 0, destination)?;
        ensure!(
            hex(&digest) == source.snapshot.tree,
            "dirty Git view; use a clean committed tree with no extra or ignored inputs"
        );
        let mut index = Vec::new();
        for (path, entry) in &source.entries {
            if entry.mode != 0o40000 {
                write!(index, "{:o} {} 0\t{path}\0", entry.mode, hex(&entry.digest))?;
            }
        }
        ensure!(
            index == git(root, &["ls-files", "--stage", "-z"])? && head(root)? == source.snapshot,
            "Git index or HEAD changed; use a clean checkout"
        );
        Ok(source)
    }

    fn walk(
        &mut self,
        dir: &File,
        prefix: &str,
        depth: usize,
        destination: Option<&Path>,
    ) -> Result<Vec<u8>> {
        let sha256 = self.snapshot.tree.len() == 64;
        let mut children = BTreeMap::new();
        for entry in Dir::read_from(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_str()?;
            if matches!(name, "." | "..") || (depth == 0 && name == ".git") {
                continue;
            }
            ensure!(depth < 255, "Git tree is too deep");
            let path = format!("{prefix}{name}");
            validate_path(&path)?;
            let stat = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
            let kind = FileType::from_raw_mode(stat.st_mode);
            ensure!(
                kind.is_dir() || kind.is_file(),
                "unsupported source type: {path}"
            );
            let mut file = File::from(openat(dir, name, flags(), Mode::empty())?);
            let meta = file.metadata()?;
            let mode = meta.mode();
            let (key, digest) = if meta.is_dir() && mode == 0o40755 {
                if let Some(root) = destination {
                    let target = root.join(&path);
                    fs::create_dir(&target)?;
                    fs::set_permissions(target, Permissions::from_mode(0o755))?;
                }
                (
                    format!("{name}/"),
                    self.walk(&file, &format!("{path}/"), depth + 1, destination)?,
                )
            } else if meta.is_file() && meta.nlink() == 1 && matches!(mode, 0o100644 | 0o100755) {
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes)?;
                ensure!(bytes.len() as u64 == meta.len(), "source changed: {path}");
                if let Some(root) = destination {
                    let mut output = File::create_new(root.join(&path))?;
                    output.write_all(&bytes)?;
                    output.set_permissions(Permissions::from_mode(mode & 0o777))?;
                }
                (name.to_owned(), object(sha256, "blob", &bytes))
            } else {
                bail!("unsupported source type, link or mode: {path}");
            };
            let mode = if meta.is_dir() { 0o40000 } else { mode };
            children.insert(key, (mode, digest.clone()));
            self.entries.insert(path, Entry { mode, digest });
        }
        let mut bytes = Vec::new();
        for (key, (mode, digest)) in children {
            write!(bytes, "{mode:o} {}\0", key.trim_end_matches('/'))?;
            bytes.extend(digest);
        }
        Ok(object(sha256, "tree", &bytes))
    }

    pub fn restore(&self, root: &Path, installed: &[cache::Change]) -> Result<()> {
        let mut originals = Vec::new();
        let mut blobs = Blobs::new();
        for change in installed {
            let path = change.path.clone();
            let (kind, mode, blob) = match self.entries.get(&path) {
                None => (ChangeKind::Delete, 0, None),
                Some(entry) if entry.mode == 0o40000 => (ChangeKind::Directory, 0o755, None),
                Some(entry) => {
                    let bytes = git(root, &["cat-file", "blob", &hex(&entry.digest)])?;
                    ensure!(
                        object(entry.digest.len() == 32, "blob", &bytes) == entry.digest,
                        "wrong original blob: {path}"
                    );
                    let BlobRef { sha256, size } = BlobRef::new(&bytes);
                    blobs.insert(sha256.clone(), bytes);
                    (
                        ChangeKind::File,
                        entry.mode & 0o777,
                        Some(cache::BlobRef { sha256, size }),
                    )
                }
            };
            originals.push(cache::Change {
                path,
                kind,
                mode,
                blob,
            });
        }
        cache::replay_changes(root, installed, &originals, &blobs)
    }
}

pub fn pin(root: &Path) -> Result<Snapshot> {
    Ok(Source::read(root, None)?.snapshot)
}

#[test]
fn ci_01_cleanup_restores_only_unchanged_attempt_outputs() -> Result<()> {
    let temp = tempfile::tempdir_in(".")?;
    let root = temp.path();
    let tracked = root.join("tracked");
    git(root, &["init", "--template="])?;
    fs::write(&tracked, "original")?;
    fs::set_permissions(&tracked, Permissions::from_mode(0o755))?;
    git(root, &["add", "tracked"])?;
    git(
        root,
        &[
            "-c",
            "user.name=CI",
            "-c",
            "user.email=ci@example.test",
            "commit",
            "-m",
            "original",
        ],
    )?;
    let source = Source::read(root, None)?;
    let output = root.join("out/generated");
    fs::remove_file(&tracked)?;
    fs::create_dir(root.join("out"))?;
    fs::write(&output, "generated")?;
    let paths = ["tracked", "out", "out/generated"].map(String::from);
    let (installed, _) = cache::collect_changes(root, &paths)?;
    fs::write(&output, "unrelated edit")?;
    assert!(source.restore(root, &installed).is_err());
    assert_eq!(fs::read(&output)?, b"unrelated edit");
    fs::write(&output, "generated")?;
    let extra = root.join("out/extra");
    fs::write(&extra, "unknown")?;
    assert!(source.restore(root, &installed).is_err());
    assert_eq!(fs::read(&extra)?, b"unknown");
    assert_eq!(fs::read(&output)?, b"generated");
    fs::remove_file(extra)?;
    source.restore(root, &installed)?;
    assert_eq!(pin(root)?, source.snapshot);
    Ok(())
}
