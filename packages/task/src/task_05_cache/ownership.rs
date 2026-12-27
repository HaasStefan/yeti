use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use rusqlite::params;

use super::{Access, Cache, Observation, Record, Workspace, digest, exclusions, files};

fn workspace_id(root: &Path) -> String {
    digest(root.as_os_str().as_encoded_bytes())
}

impl Record {
    fn superseded(&self, key: &str, root: &Workspace) -> Result<bool> {
        if self.weak != key {
            return Ok(true);
        }
        let ignored = exclusions(&self.ignore_paths)?;
        for input in &self.inputs {
            if self.affected(input) {
                continue;
            }
            let path = &input.path;
            if input.kind == Access::Absent {
                if root.observe(path, Access::Metadata, false).is_ok() {
                    return Ok(true);
                }
            } else if root.absent(path)?
                || root
                    .observe(path, input.kind, ignored.is_match(path))
                    .is_ok_and(|now| now != *input)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Cache {
    pub fn open_for(state: &Path, project: &str, root: &Path) -> Result<Self> {
        let mut cache = Self::open(state, project)?;
        cache.root = Some(cache.view(root)?);
        Ok(cache)
    }

    pub(super) fn view(&self, root: &Path) -> Result<PathBuf> {
        let view = root.canonicalize()?;
        ensure!(
            self.root.as_ref().is_none_or(|bound| *bound == view),
            "cache ownership belongs to another workspace"
        );
        Ok(view)
    }

    fn bound(&self) -> Result<&Path> {
        self.root
            .as_deref()
            .context("open the cache for a workspace to access writer claims")
    }

    pub fn writers(&self) -> Result<BTreeMap<String, String>> {
        let mut statement = self
            .db
            .prepare("SELECT path, task FROM cache_writers WHERE project=? AND workspace=?")?;
        let rows = statement
            .query_map(params![self.project, workspace_id(self.bound()?)], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn writers_for(&self, keys: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>> {
        let root = self.bound()?;
        let workspace = Workspace::open(root)?;
        let mut active = BTreeMap::new();
        let tx = self.db.unchecked_transaction()?;
        for (path, task) in self.writers()? {
            if workspace.absent(&path)? {
                let obsolete = match keys.get(&task) {
                    None => true,
                    Some(key) => self
                        .writer(root, &path)
                        .and_then(|record| record.superseded(key, &workspace))
                        .unwrap_or(false),
                };
                if obsolete && self.retire_absent(&task, &path)? {
                    continue;
                }
            }
            active.insert(path, task);
        }
        tx.commit()?;
        Ok(active)
    }

    pub fn retire_absent(&self, task: &str, path: &str) -> Result<bool> {
        let root = self.bound()?;
        if !Workspace::open(root)?.absent(path)? {
            return Ok(false);
        }
        Ok(self.db.execute(
            "DELETE FROM cache_writers WHERE project=? AND workspace=? AND path=? AND task=?",
            params![self.project, workspace_id(root), path, task],
        )? == 1)
    }

    pub(super) fn writer(&self, root: &Path, path: &str) -> Result<Record> {
        let (task, checksum, bytes): (String, String, Vec<u8>) = self.db.query_row(
            "SELECT w.task, w.checksum, e.record FROM cache_writers w
             JOIN cache_evidence e USING (project, checksum)
             WHERE w.project=? AND w.workspace=? AND w.path=?",
            params![self.project, workspace_id(root), path],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let record = self.decode(&checksum, &bytes)?;
        ensure!(
            record.task == task && record.outputs.contains_key(path),
            "missing writer evidence"
        );
        Ok(record)
    }

    pub fn verify_writer(&self, root: &Path, path: &str, weak: &str) -> Result<()> {
        self.verify(root, path, weak).with_context(|| {
            format!(
                "unknown or stale producer for {path}; run a clean build to establish ownership"
            )
        })
    }

    fn verify(&self, root: &Path, path: &str, weak: &str) -> Result<()> {
        let record = self.writer(&self.view(root)?, path)?;
        ensure!(record.weak == weak, "incompatible producer");
        let root = Workspace::open(root)?;
        record.validate(&root, true)?;
        for (output, node) in &record.outputs {
            ensure!(
                root.node(output)? == *node,
                "generated output changed: {output}"
            );
        }
        Ok(())
    }

    pub fn mark_stale(&self, task_id: &str, observations: &[Observation]) -> Result<()> {
        let workspace = workspace_id(self.bound()?);
        let tx = self.db.unchecked_transaction()?;
        for change in observations {
            if matches!(change.kind, Access::Write | Access::Delete) {
                files::validate_path(&change.path)?;
                tx.execute(
                    "INSERT INTO cache_writers VALUES (?, ?, ?, ?, '')
                     ON CONFLICT(project, workspace, path) DO UPDATE SET checksum=''",
                    params![self.project, workspace, change.path, task_id],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub(super) fn claim(
        &self,
        root: &Path,
        record: &Record,
        checksum: &str,
        bytes: &[u8],
        publish: bool,
    ) -> Result<()> {
        if record.outputs.is_empty() {
            return Ok(());
        }
        let workspace = workspace_id(root);
        self.db.execute(
            "INSERT OR REPLACE INTO cache_evidence VALUES (?, ?, ?)",
            params![self.project, checksum, bytes],
        )?;
        for path in record.outputs.keys() {
            let changed = self.db.execute(
                "INSERT INTO cache_writers VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(project, workspace, path) DO UPDATE SET
                 checksum=CASE WHEN task=?4 THEN ?5 ELSE '' END
                 WHERE NOT ?6 OR task=?4",
                params![
                    self.project,
                    workspace,
                    path,
                    record.task,
                    checksum,
                    publish
                ],
            )?;
            ensure!(changed == 1, "double write at {path}; assign one writer");
        }
        Ok(())
    }
}
