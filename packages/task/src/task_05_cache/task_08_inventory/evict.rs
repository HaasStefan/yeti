use std::collections::BTreeSet;
use std::fmt;
use std::fs::File;

use anyhow::{Result, ensure};
use rusqlite::{Transaction, TransactionBehavior, params};
use rustix::fs::{AtFlags, FlockOperation, flock, statat, unlinkat};
use rustix::io::Errno;
use serde_json::{Value, json};

use super::{Cache, Inventory, fingerprint, open_dir, valid_hash, version};

#[derive(Debug, Eq, PartialEq)]
pub enum EvictionError {
    Busy,
    Invalid,
    Stale,
}

impl fmt::Display for EvictionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Busy => "cache in use; wait for active work to finish",
            Self::Invalid => "select 1 to 100 distinct cache entry IDs or the whole project",
            Self::Stale => "cache changed; refresh the inventory and preview again",
        })
    }
}

impl std::error::Error for EvictionError {}

#[derive(Default)]
struct Plan {
    token: String,
    rows: Vec<i64>,
    keys: Vec<(usize, String)>,
    reclaimable: u64,
    shared: u64,
    skipped: usize,
    failures: Vec<String>,
}

impl Inventory {
    fn plan(&self, project: &str, ids: Option<&[String]>) -> Result<Plan> {
        let mut selected = BTreeSet::new();
        if let Some(ids) = ids {
            ensure!((1..=100).contains(&ids.len()), EvictionError::Invalid);
            for id in ids {
                ensure!(
                    valid_hash(id) && selected.insert(id),
                    EvictionError::Invalid
                );
                ensure!(self.entries.contains_key(id), EvictionError::Stale);
            }
        }
        let mut plan = Plan {
            token: fingerprint(("eviction-v1", project, ids, self))?,
            ..Plan::default()
        };
        let mut remove = BTreeSet::new();
        let mut keep = BTreeSet::new();
        let mut unknown = false;
        for (id, entry) in &self.entries {
            if ids.is_none() || selected.contains(id) {
                plan.rows.push(entry.row);
                remove.extend(&entry.outputs);
            } else {
                unknown |= entry.task.is_none();
                keep.extend(&entry.outputs);
            }
        }
        let mut shared = BTreeSet::new();
        for (index, (key, blob)) in self.blobs.iter().enumerate() {
            if ids.is_some() && !remove.contains(key) {
                continue;
            }
            if keep.contains(key) {
                if shared.insert(&blob.identity) {
                    plan.shared += blob.bytes.unwrap_or_default();
                }
            } else if unknown {
                continue;
            } else if blob.valid(key) {
                plan.keys.push((index, key.clone()));
                plan.reclaimable += blob.bytes.unwrap_or_default();
            } else {
                plan.failures.push(format!(
                    "Artifact {} is damaged or unsafe. Inspect local cache storage.",
                    index + 1
                ));
            }
        }
        if unknown {
            plan.skipped = plan.rows.len();
            plan.rows.clear();
            plan.failures.push("Damaged retained records prevent safe eviction. Repair the cache or preview the whole project.".into());
        }
        Ok(plan)
    }
}

impl Cache {
    fn exclusive(&self) -> Result<File> {
        let dir = open_dir(&self.files)?;
        match flock(&dir, FlockOperation::NonBlockingLockExclusive) {
            Err(Errno::WOULDBLOCK) => Err(EvictionError::Busy.into()),
            result => {
                result?;
                Ok(dir)
            }
        }
    }

    pub fn preview(&self, ids: Option<&[String]>) -> Result<Value> {
        let dir = self.exclusive()?;
        let tx = self.db.unchecked_transaction()?;
        let plan = Inventory::scan(self, Some(&dir))?.plan(&self.project, ids)?;
        tx.commit()?;
        Ok(json!({
            "token":plan.token, "entries":plan.rows.len(), "artifactCount":plan.keys.len(),
            "reclaimableBytes":plan.reclaimable, "sharedBytes":plan.shared,
            "skipped":plan.skipped, "failures":plan.failures,
        }))
    }

    pub fn evict(&self, ids: Option<&[String]>, token: &str) -> Result<Value> {
        ensure!(valid_hash(token), EvictionError::Invalid);
        self.apply_eviction(&self.exclusive()?, ids, Some(token))
    }

    pub fn clear(&self) -> Result<Value> {
        match self.exclusive() {
            Ok(dir) => self.apply_eviction(&dir, None, None),
            Err(e) if e.downcast_ref() == Some(&EvictionError::Busy) => {
                let skipped: u64 = self.db.query_row(
                    "SELECT count(*) FROM cache_entries WHERE project=?",
                    [&self.project],
                    |row| row.get(0),
                )?;
                Ok(json!({"entries":0, "skipped":skipped, "reclaimedBytes":0, "failures":[]}))
            }
            Err(e) => Err(e),
        }
    }

    fn apply_eviction(
        &self,
        dir: &File,
        ids: Option<&[String]>,
        token: Option<&str>,
    ) -> Result<Value> {
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        let inventory = Inventory::scan(self, Some(dir))?;
        let mut plan = inventory.plan(&self.project, ids)?;
        ensure!(
            token.is_none_or(|token| token == plan.token),
            EvictionError::Stale
        );
        {
            let mut delete = tx.prepare("DELETE FROM cache_entries WHERE project=? AND rowid=?")?;
            for row in &plan.rows {
                ensure!(
                    delete.execute(params![self.project, row])? == 1,
                    EvictionError::Stale
                );
            }
        }
        if !plan.rows.is_empty() || !plan.keys.is_empty() {
            self.bump_revision()?;
        }
        tx.commit()?;
        let mut reclaimed = 0;
        for (index, key) in &plan.keys {
            let blob = &inventory.blobs[key];
            let remove = || -> Result<()> {
                let stat = statat(dir, key.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
                ensure!(version(&stat)? == blob.version, EvictionError::Stale);
                unlinkat(dir, key.as_str(), AtFlags::empty())?;
                Ok(())
            };
            match remove() {
                Ok(()) => reclaimed += blob.bytes.unwrap_or_default(),
                Err(_) => plan.failures.push(format!(
                    "Artifact {} could not be removed. Refresh and preview again.",
                    index + 1
                )),
            }
        }
        Ok(json!({
            "entries":plan.rows.len(), "skipped":plan.skipped,
            "reclaimedBytes":reclaimed, "failures":plan.failures,
        }))
    }
}
