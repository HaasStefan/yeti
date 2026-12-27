use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use yeti_protocol::{State, Workspace, valid_commit, valid_name};

use crate::verify_01_removal::pinned;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub repositories: BTreeMap<String, Repository>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repository {
    pub path: PathBuf,
    pub uids: BTreeSet<u32>,
}

impl Config {
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.repositories.is_empty(), "no registered repositories");
        for (name, repo) in &self.repositories {
            ensure!(
                valid_name(name) && repo.path.is_absolute(),
                "invalid repository {name}"
            );
            ensure!(
                !repo.uids.is_empty() && repo.uids.iter().all(|uid| (1..u32::MAX).contains(uid)),
                "invalid UIDs for {name}"
            );
        }
        Ok(())
    }

    pub fn authorized(&self, repo: &str, uid: u32) -> Option<&Path> {
        self.repositories
            .get(repo)
            .filter(|entry| entry.uids.contains(&uid))
            .map(|entry| entry.path.as_path())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Creating,
    Ready,
    Removing,
    Released,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub id: String,
    pub uid: u32,
    pub gid: u32,
    pub name: String,
    pub repo: String,
    pub commit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_ms: Option<u64>,
    pub phase: Phase,
    pub baseline: Option<String>,
    pub retain: bool,
    pub saved: Option<String>,
    pub failed_step: Option<String>,
}

impl Record {
    fn validate(&self) -> Result<()> {
        ensure!(
            valid_name(&self.id)
                && valid_name(&self.repo)
                && valid_name(&self.name)
                && valid_commit(&self.commit)
                && (1..u32::MAX).contains(&self.uid)
                && (1..u32::MAX).contains(&self.gid),
            "invalid workspace identity"
        );
        ensure!(
            self.failed_step.as_deref().is_none_or(valid_name)
                && self.baseline.as_deref().is_none_or(valid_commit)
                && self.saved.as_deref().is_none_or(valid_name),
            "invalid workspace metadata"
        );
        ensure!(
            match self.phase {
                Phase::Creating => self.baseline.is_none() && !self.retain && self.saved.is_none(),
                Phase::Ready | Phase::Removing => self.baseline.is_some() && self.saved.is_none(),
                Phase::Released => self.retain == self.saved.is_some(),
            },
            "inconsistent workspace phase"
        );
        Ok(())
    }

    pub fn state(&self) -> State {
        if self.failed_step.is_some() {
            State::Recovery
        } else {
            match self.phase {
                Phase::Creating => State::Creating,
                Phase::Ready => State::Ready,
                Phase::Removing | Phase::Released => State::Removing,
            }
        }
    }

    pub fn describe(&self, root: &Path) -> Workspace {
        let state = self.state();
        Workspace {
            name: self.name.clone(),
            repo: self.repo.clone(),
            commit: self.commit.clone(),
            state,
            path: (state == State::Ready)
                .then(|| self.gate(root).join("view").display().to_string()),
            failed_step: self.failed_step.clone(),
        }
    }

    pub fn gate(&self, root: &Path) -> PathBuf {
        root.join("views").join(&self.id)
    }

    pub fn layers(&self, root: &Path) -> PathBuf {
        root.join("layers").join(&self.id)
    }

    pub fn base(&self, root: &Path) -> PathBuf {
        root.join("bases").join(&self.repo).join(&self.commit)
    }

    pub fn saved_path(&self, root: &Path, token: &str) -> PathBuf {
        root.join("saved")
            .join(self.uid.to_string())
            .join(format!("{}-{}-{token}", self.name, self.id))
    }

    pub fn begin_remove(&mut self, retain: bool) -> Result<()> {
        ensure!(
            matches!(self.phase, Phase::Ready | Phase::Removing),
            "not ready"
        );
        ensure!(retain || !self.retain, "retention required");
        self.phase = Phase::Removing;
        self.retain = retain;
        Ok(())
    }
}

pub struct Registry(pub PathBuf);

impl Registry {
    fn path(&self, record: &Record) -> PathBuf {
        self.0.join(format!("{}.json", record.id))
    }

    pub fn load(&self) -> Result<Vec<Record>> {
        let mut records = BTreeMap::new();
        for entry in fs::read_dir(&self.0)? {
            let entry = entry?;
            let path = entry.path();
            if entry
                .file_name()
                .as_encoded_bytes()
                .starts_with(b".pending-")
            {
                continue;
            }
            ensure!(entry.file_type()?.is_file(), "unexpected registry entry");
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&path)?;
            let record: Record = serde_json::from_reader(file)
                .with_context(|| format!("load {}", path.display()))?;
            record.validate()?;
            ensure!(path == self.path(&record), "record identity mismatch");
            let key = (record.uid, record.name.clone());
            ensure!(records.insert(key, record).is_none(), "duplicate workspace");
        }
        Ok(records.into_values().collect())
    }

    pub fn reserve(&self, record: &Record) -> Result<()> {
        ensure!(record.phase == Phase::Creating, "not a reservation");
        self.persist(record, true)
    }

    pub fn save(&self, record: &Record) -> Result<()> {
        self.persist(record, false)
    }

    fn persist(&self, record: &Record, new: bool) -> Result<()> {
        record.validate()?;
        let file = tempfile::Builder::new()
            .prefix(".pending-")
            .tempfile_in(&self.0)?;
        serde_json::to_writer(&file, record)?;
        file.as_file().sync_all()?;
        if new {
            file.persist_noclobber(self.path(record))?;
        } else {
            file.persist(self.path(record))?;
        }
        File::open(&self.0)?.sync_all()?;
        Ok(())
    }

    pub fn retire(&self, record: &Record) -> Result<bool> {
        ensure!(record.phase == Phase::Released, "workspace not released");
        fs::remove_file(self.path(record))?;
        File::open(&self.0)?.sync_all()?;
        Ok(!pinned(&record.repo, &record.commit, self.load()?.iter()))
    }
}
