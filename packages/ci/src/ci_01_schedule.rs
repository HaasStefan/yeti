use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use yeti_task::model::{Config, Graph, History, Task};

use crate::ci_01_contract::{
    AttemptKey, BlobRef, Capacity, CiConfig, GuestIdentity, Reservation, RunKey, WorkerCaps,
};
use crate::wire;

mod lease;
mod placement;

pub fn capacity(config: &Config) -> Result<Capacity> {
    config.validate()?;
    guest_capacity(u32::try_from(config.max_parallelism).unwrap_or(u32::MAX))
}

pub fn guest_capacity(slots: u32) -> Result<Capacity> {
    let cpu = u32::try_from(std::thread::available_parallelism()?.get())?;
    let info = std::fs::read_to_string("/proc/meminfo").context("read guest memory capacity")?;
    let memory_mib = info
        .lines()
        .find_map(|line| line.strip_prefix("MemAvailable:"))
        .and_then(|value| value.trim().strip_suffix("kB"))
        .context("expected MemAvailable in KiB")?
        .trim()
        .parse::<u64>()?
        / 1024;
    ensure!(memory_mib > 0, "guest needs at least 1 MiB of free memory");
    Ok(Capacity {
        cpu,
        memory_mib,
        slots: slots.min(cpu),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub key: AttemptKey,
    pub reservation: Reservation,
    pub lease_ms: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Leased,
    Running,
    Stopped,
    Revoked,
}

struct Active {
    lease: Lease,
    deadline: Instant,
    start: Instant,
    predicted_ms: u64,
    phase: Phase,
}

struct Job {
    task: Task,
    history: History,
    chain_ms: u128,
    transfer_bytes: u64,
    attempts: u32,
    failed_reservation: Option<Reservation>,
}

struct Worker {
    limit: Capacity,
    available: Capacity,
    connected: bool,
}

pub struct Scheduler {
    run: RunKey,
    config: Config,
    repeatable: BTreeSet<String>,
    guest: GuestIdentity,
    lease_ms: u64,
    sequence: u64,
    jobs: BTreeMap<String, Job>,
    workers: BTreeMap<String, Worker>,
    held: BTreeMap<String, Active>,
    replies: BTreeMap<AttemptKey, BlobRef>,
    done: BTreeSet<String>,
    failure: Option<String>,
}

impl Scheduler {
    pub fn new(
        run: RunKey,
        graph: Graph,
        config: Config,
        ci: CiConfig,
        history: BTreeMap<String, History>,
        local: WorkerCaps,
        lease_ms: u64,
    ) -> Result<Self> {
        run.validate()?;
        config.validate()?;
        local.validate()?;
        ensure!(local.worker_id == "local", "expected local worker");
        ensure!(config.project == run.scope.project, "project mismatch");
        ensure!(lease_ms > 0, "lease must be positive");
        let mut limit = local.capacity;
        limit.cpu = limit.cpu.saturating_sub(ci.reserve_cpu);
        limit.memory_mib = limit.memory_mib.saturating_sub(ci.reserve_memory_mib);
        let workers = BTreeMap::from([(local.worker_id, Worker::new(limit, &config))]);
        Ok(Self {
            run,
            config,
            repeatable: ci.repeatable.into_iter().collect(),
            guest: local.guest,
            lease_ms,
            sequence: 0,
            jobs: placement::jobs(graph, history)?,
            workers,
            held: BTreeMap::new(),
            replies: BTreeMap::new(),
            done: BTreeSet::new(),
            failure: None,
        })
    }

    pub fn register(&mut self, register: &wire::Register) -> Result<()> {
        let caps = register.capabilities()?;
        ensure!(register.scope == self.run.scope, "worker scope mismatch");
        ensure!(
            register.snapshot == self.run.snapshot,
            "worker snapshot mismatch"
        );
        ensure!(caps.guest == self.guest, "worker guest mismatch");
        let id = caps.worker_id;
        ensure!(
            !self.workers.get(&id).is_some_and(|worker| worker.connected)
                && !self
                    .held
                    .values()
                    .any(|active| active.lease.key.worker_id == id),
            "{id}: worker already registered or has outstanding leases"
        );
        self.workers
            .insert(id, Worker::new(caps.capacity, &self.config));
        Ok(())
    }

    pub fn disconnect(&mut self, worker_id: &str) {
        if let Some(worker) = self.workers.get_mut(worker_id) {
            worker.connected = false;
        }
    }

    fn eligible(&self, job: &Job) -> bool {
        self.failure.is_none()
            && !self.done.contains(&job.task.id)
            && job.task.deps.iter().all(|dep| self.done.contains(dep))
            && !self.held.values().any(|active| {
                active.phase != Phase::Revoked && active.lease.key.task_id == job.task.id
            })
    }

    pub fn ready(&self) -> Vec<String> {
        self.jobs
            .values()
            .filter(|job| self.eligible(job))
            .map(|job| job.task.id.clone())
            .collect()
    }

    pub fn set_transfer_bytes(&mut self, id: &str, bytes: u64) {
        if let Some(job) = self.jobs.get_mut(id) {
            job.transfer_bytes = bytes;
        }
    }

    pub fn hit(&mut self, id: &str) -> Result<()> {
        ensure!(
            self.jobs.get(id).is_some_and(|job| self.eligible(job)),
            "{id}: cache hit requires a ready task"
        );
        self.done.insert(id.into());
        Ok(())
    }

    pub fn active(&self) -> usize {
        self.held
            .values()
            .filter(|active| active.phase != Phase::Revoked)
            .count()
    }

    pub fn succeeded(&self) -> bool {
        self.failure.is_none() && self.done.len() == self.jobs.len()
    }

    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    fn fail(&mut self, reason: String) {
        if self.failure.is_none() {
            let unresolved = self
                .jobs
                .keys()
                .filter(|id| !self.done.contains(*id))
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            self.failure = Some(format!("{reason}; unresolved tasks: {unresolved}"));
        }
    }
}
