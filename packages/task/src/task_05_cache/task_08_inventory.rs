mod evict;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;
use std::path::Path;

use anyhow::{Result, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use rustix::fs::{
    AtFlags, Dir, FileType, FlockOperation, Mode, OFlags, Stat, flock, fstat, openat, statat,
};
use rustix::io::Errno;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::store::{open_dir, valid_hash};
use super::{Cache, Node, digest, fingerprint};
pub use evict::EvictionError;

#[derive(Serialize)]
struct Artifact {
    identity: String,
    version: String,
    bytes: Option<u64>,
    content: Option<String>,
}

fn version(stat: &Stat) -> Result<String> {
    fingerprint((
        stat.st_dev,
        stat.st_ino,
        stat.st_mode,
        stat.st_nlink,
        stat.st_size,
        stat.st_mtime,
        stat.st_mtime_nsec,
        stat.st_ctime,
        stat.st_ctime_nsec,
    ))
}

impl Artifact {
    fn inspect(dir: &File, key: &str) -> Result<Self> {
        let stat = statat(dir, key, AtFlags::SYMLINK_NOFOLLOW)?;
        let regular = FileType::from_raw_mode(stat.st_mode).is_file();
        let mut blob = Self {
            identity: fingerprint((stat.st_dev, stat.st_ino))?,
            version: version(&stat)?,
            bytes: regular.then_some(stat.st_size.unsigned_abs()),
            content: None,
        };
        if regular && stat.st_nlink == 1 {
            blob.content = blob.hash_file(dir, key).ok();
        }
        Ok(blob)
    }

    fn hash_file(&self, dir: &File, key: &str) -> Result<String> {
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOFOLLOW;
        let mut file = File::from(openat(dir, key, flags, Mode::empty())?);
        ensure!(version(&fstat(&file)?)? == self.version, "artifact changed");
        let mut hash = Sha256::new();
        io::copy(&mut file, &mut hash)?;
        ensure!(version(&fstat(&file)?)? == self.version, "artifact changed");
        Ok(format!("{:x}", hash.finalize()))
    }

    fn valid(&self, key: &str) -> bool {
        self.content.as_deref() == Some(key)
    }
}

#[derive(Serialize)]
struct Entry {
    row: i64,
    version: String,
    task: Option<String>,
    outputs: Vec<String>,
}

#[derive(Default, Serialize)]
struct Inventory {
    revision: i64,
    entries: BTreeMap<String, Entry>,
    blobs: BTreeMap<String, Artifact>,
}

impl Inventory {
    fn scan(cache: &Cache, dir: Option<&File>) -> Result<Self> {
        let mut inventory = Self::default();
        if cache.db.table_exists(None, "cache_revisions")? {
            inventory.revision = cache
                .db
                .query_row(
                    "SELECT revision FROM cache_revisions WHERE project=?",
                    [&cache.project],
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or_default();
        }
        if cache.db.table_exists(None, "cache_entries")? {
            inventory.read_entries(cache)?;
        }
        if let Some(dir) = dir {
            for item in Dir::read_from(dir)? {
                let item = item?;
                if let Ok(key) = item.file_name().to_str() {
                    if valid_hash(key) {
                        inventory
                            .blobs
                            .insert(key.into(), Artifact::inspect(dir, key)?);
                    }
                }
            }
        }
        Ok(inventory)
    }

    fn read_entries(&mut self, cache: &Cache) -> Result<()> {
        let mut statement = cache.db.prepare(
            "SELECT rowid, CAST(weak AS BLOB), CAST(strong AS BLOB),
                    CAST(checksum AS BLOB), CAST(record AS BLOB)
             FROM cache_entries WHERE project=?",
        )?;
        let mut rows = statement.query([&cache.project])?;
        while let Some(row) = rows.next()? {
            let weak = row.get_ref(1)?.as_blob()?;
            let strong = row.get_ref(2)?.as_blob()?;
            let checksum = row.get_ref(3)?.as_blob()?;
            let data = row.get_ref(4)?.as_blob()?;
            let id = fingerprint(("entry-v1", &cache.project, weak, strong))?;
            let mut entry = Entry {
                row: row.get(0)?,
                version: fingerprint((checksum, digest(data)))?,
                task: None,
                outputs: Vec::new(),
            };
            let parse = || -> Result<_> {
                let record = cache.decode(std::str::from_utf8(checksum)?, data)?;
                ensure!(
                    record.weak.as_bytes() == weak && record.strong()?.as_bytes() == strong,
                    "inconsistent cache entry"
                );
                let mut outputs = Vec::new();
                for node in record.outputs.into_values() {
                    if let Node::File { hash, .. } = node {
                        ensure!(valid_hash(&hash), "invalid cache artifact");
                        outputs.push(hash);
                    }
                }
                Ok((record.task, outputs))
            };
            if let Ok((task, outputs)) = parse() {
                entry.task = Some(task);
                entry.outputs = outputs;
            }
            ensure!(
                self.entries.insert(id, entry).is_none(),
                "duplicate cache entry identity"
            );
        }
        Ok(())
    }

    fn page(&self, offset: usize, limit: usize) -> Value {
        let mut entries = Vec::new();
        let mut references = BTreeSet::new();
        let mut logical = 0_u64;
        let mut damaged = 0;
        for (index, (id, entry)) in self.entries.iter().enumerate() {
            let mut bytes = 0_u64;
            let mut distinct = BTreeSet::new();
            let mut missing = 0;
            let mut corrupt = usize::from(entry.task.is_none());
            damaged += corrupt;
            for key in &entry.outputs {
                references.insert(key);
                let blob = self.blobs.get(key);
                bytes += blob.and_then(|file| file.bytes).unwrap_or_default();
                if distinct.insert(key) {
                    match blob {
                        None => missing += 1,
                        Some(file) if !file.valid(key) => corrupt += 1,
                        _ => {}
                    }
                }
            }
            logical += bytes;
            if index >= offset && entries.len() < limit {
                entries.push(json!({
                    "id":id, "taskId":entry.task, "artifactCount":distinct.len(),
                    "logicalBytes":bytes, "missingCount":missing, "corruptCount":corrupt,
                }));
            }
        }
        let mut identities = BTreeSet::new();
        let used: BTreeSet<_> = references
            .iter()
            .filter_map(|key| self.blobs.get(*key))
            .map(|blob| &blob.identity)
            .collect();
        let mut stored = 0_u64;
        let mut orphans = 0;
        let mut orphan_bytes = 0_u64;
        let mut corrupt = damaged;
        for (key, blob) in &self.blobs {
            corrupt += usize::from(!blob.valid(key));
            if let Some(size) = blob.bytes {
                if identities.insert(&blob.identity) {
                    stored += size;
                    if damaged == 0 && !used.contains(&blob.identity) {
                        orphans += 1;
                        orphan_bytes += size;
                    }
                }
            }
        }
        let missing = references
            .into_iter()
            .filter(|key| !self.blobs.contains_key(*key))
            .count();
        let next = offset.saturating_add(entries.len());
        json!({
            "entryCount":self.entries.len(), "artifactCount":identities.len(),
            "artifactBytes":stored, "logicalBytes":logical, "missingCount":missing,
            "corruptCount":corrupt, "orphanCount":orphans, "orphanBytes":orphan_bytes,
            "entries":entries, "nextOffset":(next < self.entries.len()).then_some(next),
        })
    }
}

impl Cache {
    pub fn read_inventory(
        state: &Path,
        project: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value> {
        let path = state.join("yeti.sqlite3");
        let db = if path.try_exists()? {
            Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
            )?
        } else {
            Connection::open_in_memory()?
        };
        Self {
            db,
            project: project.to_owned(),
            files: state.join(format!("cache-{}", digest(project.as_bytes()))),
            root: None,
        }
        .inventory(offset, limit)
    }

    pub fn inventory(&self, offset: usize, limit: usize) -> Result<Value> {
        ensure!((1..=100).contains(&limit), EvictionError::Invalid);
        let lease = match open_dir(&self.files) {
            Ok(dir) => {
                flock(&dir, FlockOperation::LockShared)?;
                Some(dir)
            }
            Err(e) if e.downcast_ref::<Errno>() == Some(&Errno::NOENT) => None,
            Err(e) => return Err(e),
        };
        let tx = self.db.unchecked_transaction()?;
        let inventory = Inventory::scan(self, lease.as_ref())?;
        tx.commit()?;
        Ok(inventory.page(offset, limit))
    }
}
