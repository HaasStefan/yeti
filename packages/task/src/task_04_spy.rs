use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::model::{Observation, Task};

#[cfg(any(target_os = "linux", test))]
mod evidence;
#[cfg(target_os = "linux")]
mod guest;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceSample {
    pub elapsed_ms: u64,
    pub cpu_ms: u64,
    #[serde(rename = "memoryKiB")]
    pub memory_kib: u64,
}

#[derive(Debug)]
pub struct Execution {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub cpu_ms: u64,
    pub peak_kib: u64,
    pub sample_origin: std::time::Instant,
    pub samples: Vec<ResourceSample>,
    pub observations: Vec<Observation>,
    pub resource_failure: bool,
}

pub(crate) struct Batch {
    #[cfg(target_os = "linux")]
    root: std::path::PathBuf,
    #[cfg(target_os = "linux")]
    view: String,
    #[cfg(target_os = "linux")]
    before: evidence::Snapshot,
}

pub(crate) fn capture(root: &Path) -> Result<Batch> {
    #[cfg(target_os = "linux")]
    {
        guest::capture(root)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = root;
        anyhow::bail!("TASK-04 requires the dedicated Linux guest; use yeti exec")
    }
}

#[cfg(not(target_os = "linux"))]
impl Batch {
    pub(crate) fn execute(&self, _: &Task, _: u32, _: u64) -> Result<Execution> {
        anyhow::bail!("TASK-04 requires the dedicated Linux guest; use yeti exec")
    }
}

pub fn execute(root: &Path, task: &Task, cpu: u32, memory_mib: u64) -> Result<Execution> {
    capture(root)?.execute(task, cpu, memory_mib)
}

pub fn execute_cancellable(
    root: &Path,
    task: &Task,
    cpu: u32,
    memory_mib: u64,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Execution>> {
    if cancelled() {
        return Ok(None);
    }
    #[cfg(target_os = "linux")]
    {
        guest::execute_cancellable(root, task, cpu, memory_mib, cancelled)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (root, task, cpu, memory_mib);
        anyhow::bail!("TASK-04 requires the dedicated Linux guest; use yeti exec")
    }
}
