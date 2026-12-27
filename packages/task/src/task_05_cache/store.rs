use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::Path;
use std::time::Duration;

use anyhow::{Result, ensure};
use rusqlite::{Connection, OpenFlags, params};
use rustix::fs::{FlockOperation, Mode, OFlags, flock, open, openat};
use tempfile::NamedTempFile;

use super::{Cache, Hit, Node, Pending, Record, Workspace, digest, files};

pub(super) fn open_dir(path: &Path) -> Result<File> {
    Ok(File::from(open(
        path,
        OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?))
}

fn private_dir(path: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(path)?;
    open_dir(path)?.set_permissions(fs::Permissions::from_mode(0o700))?;
    Ok(())
}

pub(super) fn valid_hash(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn load_blob(dir: &File, key: &str) -> Result<Vec<u8>> {
    ensure!(valid_hash(key), "invalid artifact digest");
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let mut file = File::from(openat(dir, key, flags, Mode::empty())?);
    ensure!(
        file.metadata()?.is_file(),
        "expected a regular cache artifact"
    );
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    ensure!(digest(&bytes) == key, "damaged cache artifact {key}");
    Ok(bytes)
}

impl Cache {
    pub fn open(state: &Path, project: &str) -> Result<Self> {
        private_dir(state)?;
        let files = state.join(format!("cache-{}", digest(project.as_bytes())));
        private_dir(&files)?;
        let db = Connection::open_with_flags(
            state.join("yeti.sqlite3"),
            OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS cache_entries (
                project TEXT NOT NULL, weak TEXT NOT NULL, strong TEXT NOT NULL,
                checksum TEXT NOT NULL, record BLOB NOT NULL,
                PRIMARY KEY (project, weak, strong)
             );
             CREATE TABLE IF NOT EXISTS cache_revisions (
                project TEXT PRIMARY KEY, revision INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS cache_evidence (
                project TEXT NOT NULL, checksum TEXT NOT NULL, record BLOB NOT NULL,
                PRIMARY KEY (project, checksum)
             );
             CREATE TABLE IF NOT EXISTS cache_writers (
                project TEXT NOT NULL, workspace TEXT NOT NULL, path TEXT NOT NULL,
                task TEXT NOT NULL, checksum TEXT NOT NULL, PRIMARY KEY (project, workspace, path)
             );",
        )?;
        Ok(Self {
            db,
            project: project.to_owned(),
            files,
            root: None,
        })
    }

    pub(super) fn lease(&self) -> Result<File> {
        let file = open_dir(&self.files)?;
        flock(&file, FlockOperation::LockShared)?;
        Ok(file)
    }

    pub(super) fn decode(&self, checksum: &str, bytes: &[u8]) -> Result<Record> {
        ensure!(digest(bytes) == checksum, "corrupt cache record");
        let record: Record = serde_json::from_slice(bytes)?;
        ensure!(record.project == self.project, "incompatible cache record");
        for path in record.outputs.keys() {
            files::validate_path(path)?;
            ensure!(path != ".", "invalid workspace root change");
        }
        Ok(record)
    }

    pub fn contains_weak(&self, weak: &str) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM cache_entries WHERE project=? AND weak=?)",
            params![self.project, weak],
            |row| row.get(0),
        )?)
    }

    pub fn lookup(&self, root: &Path, weak: &str) -> Result<Option<Hit>> {
        let lease = self.lease()?;
        let view = self.view(root)?;
        let root = Workspace::open(root)?;
        let mut statement = self.db.prepare(
            "SELECT strong, checksum, record FROM cache_entries
             WHERE project=? AND weak=? ORDER BY strong",
        )?;
        let mut rows = statement.query(params![self.project, weak])?;
        while let Some(row) = rows.next()? {
            let candidate = || -> Result<_> {
                let strong: String = row.get(0)?;
                let record = self.decode(&row.get::<_, String>(1)?, &row.get::<_, Vec<u8>>(2)?)?;
                ensure!(
                    record.superseded.is_empty(),
                    "writer evidence is not reusable"
                );
                ensure!(record.weak == weak, "invalid weak fingerprint");
                ensure!(record.strong()? == strong, "invalid strong fingerprint");
                record.validate(&root, false)?;
                let mut blobs = BTreeMap::new();
                for node in record.outputs.values() {
                    if let Node::File { hash, .. } = node {
                        if !blobs.contains_key(hash) {
                            blobs.insert(hash.clone(), load_blob(&lease, hash)?);
                        }
                    }
                }
                record.validate(&root, false)?;
                Ok((record, strong, blobs))
            };
            if let Ok((record, strong, blobs)) = candidate() {
                return Ok(Some(Hit {
                    observations: record.observations()?,
                    strong,
                    root: view,
                    record,
                    blobs,
                    imported: None,
                    _lease: lease,
                }));
            }
        }
        Ok(None)
    }

    pub fn publish(&self, pending: Vec<Pending>) -> Result<()> {
        self.commit(pending, true)
    }

    pub fn remember(&self, pending: Vec<Pending>) -> Result<()> {
        self.commit(pending, false)
    }

    pub(super) fn commit(&self, pending: Vec<Pending>, publish: bool) -> Result<()> {
        let lease = self.lease()?;
        let tx = self.db.unchecked_transaction()?;
        if publish && !pending.is_empty() {
            self.bump_revision()?;
        }
        let mut artifacts = BTreeMap::new();
        for Pending {
            root,
            record,
            strong,
            blobs,
            verified,
        } in pending
        {
            ensure!(
                verified
                    && (!publish || record.superseded.is_empty())
                    && record.project == self.project
                    && record.strong()? == strong
                    && self.root.as_ref().is_none_or(|bound| *bound == root),
                "invalid staged record"
            );
            let bytes = serde_json::to_vec(&record)?;
            let checksum = digest(&bytes);
            self.claim(&root, &record, &checksum, &bytes, publish)?;
            if publish {
                artifacts.extend(blobs);
                tx.execute(
                    "INSERT OR REPLACE INTO cache_entries VALUES (?, ?, ?, ?, ?)",
                    params![self.project, record.weak, strong, checksum, bytes],
                )?;
            }
        }
        tx.execute(
            "DELETE FROM cache_evidence WHERE project=?1 AND checksum NOT IN
             (SELECT checksum FROM cache_writers WHERE project=?1)",
            [&self.project],
        )?;
        for (key, bytes) in artifacts {
            if load_blob(&lease, &key).is_err() {
                let mut temp = NamedTempFile::new_in(&self.files)?;
                temp.write_all(&bytes)?;
                temp.as_file().sync_all()?;
                temp.persist(self.files.join(key))?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub(super) fn bump_revision(&self) -> Result<()> {
        self.db.execute(
            "INSERT INTO cache_revisions VALUES (?, 1)
             ON CONFLICT(project) DO UPDATE SET revision=revision+1",
            [&self.project],
        )?;
        Ok(())
    }
}
