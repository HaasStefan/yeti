use std::collections::BTreeSet;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use yeti_protocol::{valid_commit, valid_name};
use yeti_task::model::{Access, Graph, Observation, Task};
use yeti_task::task_05_cache as cache;

use crate::wire;
pub use crate::wire::{
    AttemptKey, BlobChunk, BlobRef, BlobRequest, CacheRef, Capacity, Completion, Decision,
    Diagnostic, FindRequest, Reservation, RunKey, Scope, Snapshot, Verdict,
};
pub use yeti_task::task_01_engine::GuestIdentity;
pub use yeti_task::task_05_cache::ChangeKind;

pub const CHUNK_SIZE: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CacheMode {
    #[default]
    Off,
    Pull,
    Push,
    Sync,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CiConfig {
    pub version: u32,
    pub reserve_cpu: u32,
    #[serde(rename = "reserveMemoryMiB")]
    pub reserve_memory_mib: u64,
    #[serde(default)]
    pub repeatable: Vec<String>,
    #[serde(default)]
    pub shareable: Vec<String>,
    #[serde(default)]
    pub cache: CacheMode,
}

impl CiConfig {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.trim_ascii_start().starts_with(b"{"),
            ".yeti/ci.json: expected an object"
        );
        let mut reader = serde_json::Deserializer::from_slice(bytes);
        let config: Self = serde_path_to_error::deserialize(&mut reader)
            .map_err(|error| anyhow::anyhow!(".yeti/ci.json: {error}"))?;
        reader.end().context("invalid .yeti/ci.json")?;
        ensure!(config.version == 1, "version must be 1");
        ensure!(config.reserve_cpu > 0, "reserveCpu must be positive");
        ensure!(
            config.reserve_memory_mib > 0,
            "reserveMemoryMiB must be positive"
        );
        for (field, list) in [
            ("repeatable", &config.repeatable),
            ("shareable", &config.shareable),
        ] {
            let mut seen = BTreeSet::new();
            for id in list {
                ensure!(valid_task_id(id), "{field}: expected a Task ID");
                ensure!(seen.insert(id), "{field}: duplicate task ID {id}");
            }
        }
        Ok(config)
    }

    pub fn validate_tasks(&self, graph: &Graph) -> Result<()> {
        let tasks: BTreeSet<_> = graph.tasks.iter().map(|task| &task.id).collect();
        for (field, list) in [
            ("repeatable", &self.repeatable),
            ("shareable", &self.shareable),
        ] {
            for id in list {
                ensure!(tasks.contains(id), "{field}: unknown task ID {id}");
            }
        }
        Ok(())
    }
}

pub fn valid_task_id(id: &str) -> bool {
    id.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphanumeric() || b"_@".contains(b))
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_@.:/+-".contains(&b))
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Scope {
    pub fn validate(&self) -> Result<()> {
        ensure!(valid_name(&self.repo), "invalid repository name");
        ensure!(
            valid_name(&self.project) && !self.project.bytes().any(|b| b.is_ascii_uppercase()),
            "invalid Task project"
        );
        Ok(())
    }
}

impl Snapshot {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            valid_commit(&self.commit)
                && valid_commit(&self.tree)
                && self.commit.len() == self.tree.len(),
            "expected full commit and tree IDs using the same Git object format"
        );
        Ok(())
    }
}

impl RunKey {
    pub fn validate(&self) -> Result<()> {
        self.scope.validate()?;
        self.snapshot.validate()?;
        ensure!(valid_name(&self.run_id), "invalid run ID");
        ensure!(digest(&self.graph_digest), "invalid graph digest");
        Ok(())
    }
}

impl AttemptKey {
    pub fn validate(&self) -> Result<()> {
        self.run.validate()?;
        ensure!(valid_task_id(&self.task_id), "invalid task ID");
        ensure!(self.attempt > 0, "attempt must be positive");
        ensure!(valid_name(&self.worker_id), "invalid worker ID");
        ensure!(valid_name(&self.lease_id), "invalid lease ID");
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkerCaps {
    pub worker_id: String,
    pub guest: GuestIdentity,
    pub capacity: Capacity,
}

impl WorkerCaps {
    pub fn validate(&self) -> Result<()> {
        ensure!(valid_name(&self.worker_id), "invalid worker ID");
        self.guest.validate()?;
        ensure!(
            self.capacity.cpu > 0 && self.capacity.memory_mib > 0 && self.capacity.slots > 0,
            "worker requires positive CPU, memory and slots"
        );
        Ok(())
    }

    pub fn register(&self, scope: Scope, snapshot: Snapshot) -> Result<wire::Register> {
        self.validate()?;
        scope.validate()?;
        snapshot.validate()?;
        ensure!(self.worker_id != "local", "reserved worker ID");
        Ok(wire::Register {
            scope,
            snapshot,
            worker_id: self.worker_id.clone(),
            guest_json: serde_json::to_vec(&self.guest)?,
            capacity: self.capacity,
        })
    }
}

impl wire::Register {
    pub fn capabilities(&self) -> Result<WorkerCaps> {
        self.scope.validate()?;
        self.snapshot.validate()?;
        ensure!(self.worker_id != "local", "reserved worker ID");
        let caps = WorkerCaps {
            worker_id: self.worker_id.clone(),
            guest: serde_json::from_slice(&self.guest_json)?,
            capacity: self.capacity,
        };
        caps.validate()?;
        Ok(caps)
    }
}

impl BlobRef {
    pub fn new(bytes: &[u8]) -> Self {
        Self {
            sha256: format!("{:x}", Sha256::digest(bytes)),
            size: bytes.len() as u64,
        }
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(digest(&self.sha256), "expected lowercase SHA-256 digest");
        Ok(())
    }

    pub fn verify(&self, bytes: &[u8]) -> Result<()> {
        ensure!(self.size == bytes.len() as u64, "wrong blob size");
        ensure!(*self == Self::new(bytes), "wrong blob digest");
        Ok(())
    }
}

impl BlobRequest {
    pub fn validate(&self) -> Result<()> {
        self.scope.validate()?;
        if let Some(key) = &self.key {
            key.validate()?;
            ensure!(key.run.scope == self.scope, "blob scope mismatch");
        }
        self.blob.validate()
    }
}

impl BlobChunk {
    pub fn validate(&self, expected: &BlobRequest, offset: u64) -> Result<()> {
        ensure!(self.request == *expected, "blob request changed");
        ensure!(self.offset == offset, "noncontiguous blob transfer");
        ensure!(self.data.len() <= CHUNK_SIZE, "blob chunk exceeds 64 KiB");
        let size = expected.blob.size;
        ensure!(
            self.data.is_empty() == (size == 0),
            "invalid empty blob chunk"
        );
        ensure!(
            offset <= size && self.data.len() as u64 <= size - offset,
            "blob chunk exceeds declared size"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub path: String,
    pub kind: ChangeKind,
    pub mode: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blob: Option<BlobRef>,
}

impl From<cache::Change> for Change {
    fn from(change: cache::Change) -> Self {
        Self {
            path: change.path,
            kind: change.kind,
            mode: change.mode,
            blob: change.blob.map(|blob| BlobRef {
                sha256: blob.sha256,
                size: blob.size,
            }),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub changes: Vec<Change>,
}

pub(crate) fn validate_path(path: &str) -> Result<()> {
    ensure!(
        path.len() < 4096
            && !path.contains(['\0', '\\'])
            && !matches!(path.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic())
            && !path.split('/').any(|part| matches!(part, "" | "." | "..")
                || part.len() > 255
                || part.eq_ignore_ascii_case(".git")),
        "unsafe workspace path"
    );
    Ok(())
}

impl Manifest {
    pub fn validate(&self) -> Result<()> {
        let mut paths = BTreeSet::new();
        for change in &self.changes {
            validate_path(&change.path)?;
            ensure!(paths.insert(&change.path), "duplicate manifest path");
            ensure!(change.mode <= 0o777, "unsupported mode");
            ensure!(
                change.blob.is_some() == (change.kind == ChangeKind::File),
                "only files require a blob"
            );
            ensure!(
                change.kind != ChangeKind::Delete || change.mode == 0,
                "invalid delete mode"
            );
            if let Some(blob) = &change.blob {
                blob.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stage {
    pub observations: Vec<Observation>,
    pub outputs: Manifest,
}

impl Stage {
    pub fn validate(&self) -> Result<()> {
        self.outputs.validate()?;
        let mut changes = BTreeSet::new();
        for observation in &self.observations {
            let changed = matches!(observation.kind, Access::Write | Access::Delete);
            if observation.path != "." || changed {
                validate_path(&observation.path)?;
            }
            ensure!(
                match observation.kind {
                    Access::Delete | Access::Absent => observation.digest.is_none(),
                    _ => observation.digest.as_deref().is_some_and(digest),
                },
                "invalid observation digest"
            );
            if changed {
                ensure!(
                    changes.insert((&observation.path, observation.kind)),
                    "duplicate output observation"
                );
            }
        }
        for output in &self.outputs.changes {
            let kind = if output.kind == ChangeKind::Delete {
                Access::Delete
            } else {
                Access::Write
            };
            ensure!(
                changes.remove(&(&output.path, kind)),
                "unobserved output change"
            );
        }
        ensure!(changes.is_empty(), "missing observed output");
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    pub key: AttemptKey,
    pub task: Task,
    pub reservation: Reservation,
    pub inputs: Manifest,
    pub lease_ms: u64,
}

impl Assignment {
    pub fn validate(&self) -> Result<()> {
        self.key.validate()?;
        ensure!(self.task.id == self.key.task_id, "assignment task mismatch");
        ensure!(self.lease_ms > 0, "lease must be positive");
        ensure!(
            self.reservation.cpu > 0 && self.reservation.memory_mib > 0,
            "invalid reservation"
        );
        self.inputs.validate()
    }
}

impl TryFrom<wire::Assignment> for Assignment {
    type Error = anyhow::Error;

    fn try_from(message: wire::Assignment) -> Result<Self> {
        let assignment = Self {
            key: message.key,
            task: serde_json::from_slice(&message.task_json)?,
            reservation: message.reservation,
            inputs: serde_json::from_slice(&message.inputs_json)?,
            lease_ms: message.lease_ms,
        };
        assignment.validate()?;
        Ok(assignment)
    }
}

impl TryFrom<Assignment> for wire::Assignment {
    type Error = anyhow::Error;

    fn try_from(value: Assignment) -> Result<Self> {
        value.validate()?;
        Ok(Self {
            key: value.key,
            task_json: serde_json::to_vec(&value.task)?,
            reservation: value.reservation,
            inputs_json: serde_json::to_vec(&value.inputs)?,
            lease_ms: value.lease_ms,
        })
    }
}

impl Completion {
    pub fn validate(&self) -> Result<()> {
        self.key.validate()?;
        for stream in [&self.stdout, &self.stderr].into_iter().flatten() {
            ensure!(stream.len() <= 1024 * 1024, "task stream exceeds 1 MiB");
        }
        ensure!(
            self.error.is_some() != self.stage.is_some(),
            "expected one stage or error"
        );
        ensure!(
            !self.resource_failure || self.exit_code != 0,
            "invalid resource failure"
        );
        if let Some(stage) = &self.stage {
            stage.validate()?;
        }
        Ok(())
    }
}

impl FindRequest {
    pub fn validate(&self) -> Result<()> {
        self.scope.validate()?;
        ensure!(digest(&self.weak), "invalid weak fingerprint");
        Ok(())
    }
}

impl CacheRef {
    pub fn validate(&self) -> Result<()> {
        self.scope.validate()?;
        ensure!(
            digest(&self.weak) && digest(&self.strong),
            "invalid cache fingerprint"
        );
        self.record.validate()
    }
}
