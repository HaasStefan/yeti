use std::fs::{self, DirBuilder, File};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use tempfile::NamedTempFile;

use super::{bounded_outputs, decode_record};
use crate::ci_01_transport::MAX_BLOB_SIZE;
use crate::wire::{BlobRef, CacheRef, FindRequest, Scope, Verdict};

#[derive(Clone)]
pub(super) struct Store(PathBuf);

fn directory(root: &Path, components: &[&str]) -> Result<PathBuf> {
    let mut path = root.to_owned();
    for part in components {
        path.push(part);
        match DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => File::open(path.parent().unwrap())?.sync_all()?,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                ensure!(path.symlink_metadata()?.is_dir(), "invalid cache directory");
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(path)
}

fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    ensure!(meta.is_file() && meta.len() <= limit, "invalid cache file");
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "cache file changed");
    Ok(bytes)
}

fn install(dir: &Path, key: &str, bytes: &[u8], repair: bool) -> Result<Verdict> {
    let path = dir.join(key);
    let mut staged = NamedTempFile::new_in(dir)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    match staged.persist_noclobber(&path) {
        Ok(_) => {}
        Err(error) if error.error.kind() == ErrorKind::AlreadyExists => {
            if read(&path, bytes.len() as u64).is_ok_and(|old| old == bytes) {
                return Ok(Verdict::Duplicate);
            }
            ensure!(
                repair && path.symlink_metadata()?.is_file(),
                "cache conflict"
            );
            error.file.persist(&path)?;
        }
        Err(error) => return Err(error.into()),
    }
    File::open(dir)?.sync_all()?;
    Ok(Verdict::Accepted)
}

impl Store {
    pub(super) fn open(root: &Path) -> Result<Self> {
        DirBuilder::new().mode(0o700).recursive(true).create(root)?;
        ensure!(root.symlink_metadata()?.is_dir(), "invalid cache root");
        Ok(Self(directory(root, &["v1"])?))
    }

    fn project(&self, scope: &Scope) -> Result<PathBuf> {
        scope.validate()?;
        let repo = if scope.repo.bytes().any(|b| b.is_ascii_uppercase()) {
            format!("~{}", BlobRef::new(scope.repo.as_bytes()).sha256)
        } else {
            scope.repo.clone()
        };
        directory(&self.0, &[&repo, &scope.project])
    }

    pub(super) fn put(&self, scope: &Scope, blob: &BlobRef, bytes: &[u8]) -> Result<()> {
        blob.verify(bytes)?;
        let dir = directory(&self.project(scope)?, &["blobs"])?;
        install(&dir, &blob.sha256, bytes, true)?;
        Ok(())
    }

    pub(super) fn get(&self, scope: &Scope, blob: &BlobRef) -> Result<Vec<u8>> {
        blob.validate()?;
        ensure!(blob.size <= MAX_BLOB_SIZE, "cache blob too large");
        let dir = directory(&self.project(scope)?, &["blobs"])?;
        let bytes = read(&dir.join(&blob.sha256), blob.size)?;
        blob.verify(&bytes)?;
        Ok(bytes)
    }

    pub(super) fn commit(&self, reference: CacheRef) -> Result<Verdict> {
        reference.validate()?;
        let scope = &reference.scope;
        let record = self.get(scope, &reference.record)?;
        let manifest = decode_record(&reference, &record)?;
        for blob in bounded_outputs(manifest.blob_sizes()?)? {
            self.get(scope, &blob)?;
        }
        let dir = directory(&self.project(scope)?, &["records", &reference.weak])?;
        install(
            &dir,
            &reference.strong,
            &serde_json::to_vec(&reference)?,
            false,
        )
    }

    pub(super) fn find(&self, request: FindRequest) -> Result<Vec<CacheRef>> {
        request.validate()?;
        let dir = directory(&self.project(&request.scope)?, &["records"])?.join(&request.weak);
        match dir.symlink_metadata() {
            Ok(meta) => ensure!(meta.is_dir(), "invalid cache index"),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        }
        let mut matches = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if entry.file_name().len() != 64 {
                continue;
            }
            let Ok(bytes) = read(&entry.path(), 1024) else {
                continue;
            };
            let Ok(reference) = serde_json::from_slice::<CacheRef>(&bytes) else {
                continue;
            };
            if reference.scope == request.scope
                && reference.weak == request.weak
                && entry.file_name() == reference.strong.as_str()
                && reference.validate().is_ok()
            {
                matches.push(reference);
            }
        }
        matches.sort_unstable_by(|a, b| a.strong.cmp(&b.strong));
        Ok(matches)
    }
}
