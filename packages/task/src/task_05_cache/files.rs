use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, open, openat, readlinkat, statat};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Access, Observation, digest, fingerprint};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) enum Node {
    Missing,
    Directory { mode: u32 },
    File { mode: u32, hash: String },
    Link { target: String },
}

impl Node {
    pub(super) fn change(&self, path: &str) -> Result<Observation> {
        let (kind, digest) = match self {
            Self::Missing => (Access::Delete, None),
            _ => (Access::Write, Some(fingerprint(self)?)),
        };
        Ok(Observation {
            path: path.to_owned(),
            kind,
            digest,
        })
    }
}

pub(super) fn validate_path(path: &str) -> Result<()> {
    ensure!(
        path == "."
            || (!path.contains(['\0', '\\'])
                && path
                    .split('/')
                    .all(|part| !matches!(part, "" | "." | ".." | ".git"))),
        "unsafe workspace path: {path}"
    );
    Ok(())
}

pub(super) fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or((".", path))
}

fn mode_bits(mode: impl Into<u32>) -> u32 {
    mode.into()
}

pub(super) fn listing(dir: &File) -> Result<Vec<(Vec<u8>, u32)>> {
    let mut entries = Vec::new();
    for entry in Dir::read_from(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if !matches!(name.to_bytes(), b"." | b"..") {
            let stat = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
            entries.push((name.to_bytes().to_vec(), mode_bits(stat.st_mode) & 0o170000));
        }
    }
    entries.sort_unstable();
    Ok(entries)
}

pub(super) struct Workspace {
    dir: File,
    pub(super) scratch: Option<OsString>,
}

fn dir_flags() -> OFlags {
    OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::DIRECTORY
}

impl Workspace {
    pub(super) fn open(path: &Path) -> Result<Self> {
        Ok(Self {
            dir: open(path, dir_flags(), Mode::empty())?.into(),
            scratch: None,
        })
    }

    pub(super) fn directory(&self, path: &str) -> io::Result<File> {
        let mut current = self.dir.try_clone()?;
        for part in path.split('/') {
            current = openat(&current, part, dir_flags(), Mode::empty())?.into();
        }
        Ok(current)
    }

    pub(super) fn snapshot(&self, path: &str) -> Result<(Node, Vec<u8>)> {
        self.inspect(path, Access::Write, false)
    }

    pub(super) fn node(&self, path: &str) -> Result<Node> {
        Ok(self.inspect(path, Access::Read, false)?.0)
    }

    pub(super) fn absent(&self, path: &str) -> Result<bool> {
        validate_path(path)?;
        let (parent, name) = split(path);
        match self.directory(parent) {
            Ok(dir) => Ok(matches!(
                statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW),
                Err(Errno::NOENT)
            )),
            Err(error) => Ok(error.kind() == io::ErrorKind::NotFound),
        }
    }

    fn inspect(&self, path: &str, kind: Access, skip: bool) -> Result<(Node, Vec<u8>)> {
        validate_path(path)?;
        let (parent, name) = split(path);
        let dir = match self.directory(parent) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok((Node::Missing, Vec::new()));
            }
            result => result?,
        };
        let stat = match statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => return Ok((Node::Missing, Vec::new())),
            result => result?,
        };
        let mode = mode_bits(stat.st_mode) & 0o7777;
        let mut bytes = Vec::new();
        let node = match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory => Node::Directory { mode },
            FileType::Symlink => {
                let target = readlinkat(&dir, name, Vec::new())?.into_string()?;
                validate_path(&target)?;
                Node::Link { target }
            }
            FileType::RegularFile => {
                let hash = if kind == Access::Metadata {
                    stat.st_size.to_string()
                } else if skip {
                    String::new()
                } else {
                    let flags =
                        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
                    let mut file = File::from(openat(&dir, name, flags, Mode::empty())?);
                    let before = file.metadata()?;
                    ensure!(before.is_file(), "file changed: {path}");
                    let hash = if kind == Access::Write {
                        ensure!(
                            before.nlink() == 1,
                            "unsupported hard-linked output: {path}"
                        );
                        file.read_to_end(&mut bytes)?;
                        digest(&bytes)
                    } else {
                        let mut hasher = Sha256::new();
                        io::copy(&mut file, &mut hasher)?;
                        format!("{:x}", hasher.finalize())
                    };
                    let after = file.metadata()?;
                    ensure!(
                        before.len() == after.len()
                            && before.modified()? == after.modified()?
                            && before.permissions() == after.permissions(),
                        "file changed during observation: {path}"
                    );
                    hash
                };
                Node::File { mode, hash }
            }
            _ => bail!("unsupported file type: {path}"),
        };
        Ok((node, bytes))
    }

    pub(super) fn observe(&self, path: &str, kind: Access, skip: bool) -> Result<Observation> {
        let inspect = if kind == Access::Write {
            Access::Read
        } else {
            kind
        };
        let (node, _) = self
            .inspect(path, inspect, skip)
            .with_context(|| format!("observe {kind:?}: {path}"))?;
        let value = match kind {
            Access::Absent | Access::Delete => {
                ensure!(node == Node::Missing, "expected absent path: {path}");
                None
            }
            Access::Enumerate => {
                let mut entries = listing(&self.directory(path)?)?;
                if let Some(scratch) = self.scratch.as_ref().filter(|_| path == ".") {
                    entries.retain(|(name, _)| name != scratch.as_encoded_bytes());
                }
                Some(fingerprint((node, entries))?)
            }
            Access::Read if matches!(node, Node::Link { .. }) => {
                let mut links = vec![node];
                let mut current = path.to_owned();
                while let Some(Node::Link { target }) = links.last() {
                    ensure!(links.len() <= 40, "too many symbolic links: {path}");
                    let (parent, _) = split(&current);
                    current = match (parent, target.as_str()) {
                        (".", _) => target.clone(),
                        (_, ".") => parent.to_owned(),
                        _ => format!("{parent}/{target}"),
                    };
                    let (target, _) = self.inspect(&current, kind, skip)?;
                    links.push(target);
                }
                Some(fingerprint(links)?)
            }
            _ => {
                ensure!(node != Node::Missing, "expected existing path: {path}");
                Some(fingerprint(node)?)
            }
        };
        Ok(Observation {
            path: path.to_owned(),
            kind,
            digest: value,
        })
    }
}
