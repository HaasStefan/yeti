use std::collections::{BTreeSet, HashSet};
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustix::fs::{Dir, Mode, OFlags, ResolveFlags, fstatvfs, openat2};
use yeti_protocol::{Worktree, Worktrees};

use super::{Scope, capacity};

struct Budget {
    remaining: usize,
    deadline: Instant,
}

impl Budget {
    fn measure(
        &mut self,
        root: Option<&File>,
        paths: impl IntoIterator<Item = PathBuf>,
    ) -> Option<u64> {
        let mut seen = HashSet::new();
        paths.into_iter().try_fold(0u64, |bytes, path| {
            bytes.checked_add(self.walk(root?, &path, &mut seen, 0)?)
        })
    }

    fn walk(
        &mut self,
        parent: &File,
        path: &Path,
        seen: &mut HashSet<(u64, u64)>,
        depth: usize,
    ) -> Option<u64> {
        self.remaining = self.remaining.checked_sub(1)?;
        if depth > 128 || Instant::now() >= self.deadline {
            return None;
        }
        let resolve = ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV;
        let flags = OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let file =
            File::from(openat2(parent, path, flags | OFlags::PATH, Mode::empty(), resolve).ok()?);
        let meta = file.metadata().ok()?;
        if depth == 0 && !meta.is_dir() {
            return None;
        }
        if !seen.insert((meta.dev(), meta.ino())) {
            return Some(0);
        }
        let mut bytes = meta.blocks().checked_mul(512)?;
        if meta.is_dir() {
            let dir = openat2(
                &file,
                ".",
                flags | OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOATIME,
                Mode::empty(),
                resolve,
            )
            .ok()?;
            for entry in Dir::new(dir).ok()? {
                let entry = entry.ok()?;
                let name = entry.file_name().to_bytes();
                if !matches!(name, b"." | b"..") {
                    let child = Path::new(std::ffi::OsStr::from_bytes(name));
                    bytes = bytes.checked_add(self.walk(&file, child, seen, depth + 1)?)?;
                }
            }
        }
        Some(bytes)
    }
}

impl Scope<'_> {
    pub fn inventory(&self, root: &Path) -> Worktrees {
        let root = File::open(root).ok();
        let mut budget = Budget {
            remaining: 250_000,
            deadline: Instant::now() + Duration::from_secs(1),
        };
        let mut bases = BTreeSet::new();
        let worktrees = self
            .members()
            .map(|record| {
                let layers = record.layers(Path::new(""));
                bases.insert(record.base(Path::new("")));
                Worktree {
                    identity: record.id.clone(),
                    name: record.name.clone(),
                    repo: record.repo.clone(),
                    commit: record.commit.clone(),
                    state: record.state(),
                    created_ms: record.created_ms,
                    private_bytes: budget
                        .measure(root.as_ref(), [layers.join("upper"), layers.join("work")]),
                }
            })
            .collect();
        let shared = bases
            .into_iter()
            .flat_map(|base| [base.join("tree"), base.join("objects")]);
        let shared_bytes = budget.measure(root.as_ref(), shared);
        let (total_bytes, available_bytes) = root
            .as_ref()
            .and_then(|dir| fstatvfs(dir).ok())
            .and_then(|stat| capacity(stat.f_blocks, stat.f_bfree, stat.f_bavail, stat.f_frsize))
            .unzip();
        Worktrees {
            active: self.active.id.clone(),
            repo: self.active.repo.clone(),
            total_bytes,
            available_bytes,
            shared_bytes,
            worktrees,
        }
    }
}
