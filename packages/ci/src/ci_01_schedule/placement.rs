use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use yeti_task::model::{Config, Graph, History};
use yeti_task::task_06_schedule::reserve;

use super::{Active, AttemptKey, Capacity, Job, Lease, Phase, Reservation, Scheduler, Worker};

const TRANSFER_BYTES_PER_MS: u64 = 100 * 1024;

pub(super) fn jobs(
    graph: Graph,
    mut history: BTreeMap<String, History>,
) -> Result<BTreeMap<String, Job>> {
    let mut jobs = BTreeMap::new();
    let mut children = BTreeMap::new();
    for task in graph.tasks {
        let id = task.id.clone();
        ensure!(!jobs.contains_key(&id), "{id}: duplicate task");
        for dep in &task.deps {
            *children.entry(dep.clone()).or_insert(0usize) += 1;
        }
        let history = history.remove(&id).unwrap_or_default();
        jobs.insert(
            id,
            Job {
                task,
                chain_ms: u128::from(history.duration_ms.max(1)),
                history,
                transfer_bytes: 0,
                attempts: 0,
                failed_reservation: None,
            },
        );
    }
    let mut leaves: Vec<_> = jobs
        .keys()
        .filter(|id| !children.contains_key(*id))
        .cloned()
        .collect();
    while let Some(id) = leaves.pop() {
        let child = &jobs[&id];
        let chain = child.chain_ms;
        for dep in child.task.deps.clone() {
            let job = jobs
                .get_mut(&dep)
                .with_context(|| format!("{id}: unknown prerequisite {dep}"))?;
            job.chain_ms = job
                .chain_ms
                .max(chain + u128::from(job.history.duration_ms.max(1)));
            let remaining = children.get_mut(&dep).unwrap();
            *remaining -= 1;
            if *remaining == 0 {
                leaves.push(dep);
            }
        }
    }
    ensure!(
        children.values().all(|&count| count == 0),
        "dependency cycle"
    );
    Ok(jobs)
}

impl Worker {
    pub(super) fn new(mut limit: Capacity, config: &Config) -> Self {
        limit.cpu = limit.cpu.min(config.cpu);
        limit.memory_mib = limit.memory_mib.min(config.memory_mib);
        Self {
            limit,
            available: limit,
            connected: true,
        }
    }
}

impl Capacity {
    fn fits(self, reservation: Reservation) -> bool {
        self.slots > 0 && self.cpu >= reservation.cpu && self.memory_mib >= reservation.memory_mib
    }

    pub(super) fn take(&mut self, reservation: Reservation) {
        self.slots -= 1;
        self.cpu -= reservation.cpu;
        self.memory_mib -= reservation.memory_mib;
    }
}

impl Job {
    pub(super) fn reservation(&self, config: &Config, limit: Capacity) -> Result<Reservation> {
        ensure!(
            limit.cpu > 0 && limit.memory_mib > 0,
            "{}: requires at least {} CPU and {} MiB, available {} CPU and {} MiB; increase capacity",
            self.task.id,
            self.task
                .cpu
                .map_or(1, |n| u64::from(n) * u64::from(self.task.weight)),
            self.task
                .memory_mib
                .map_or(1, |n| u128::from(n) * u128::from(self.task.weight)),
            limit.cpu,
            limit.memory_mib
        );
        let config = Config {
            cpu: limit.cpu,
            memory_mib: limit.memory_mib,
            ..config.clone()
        };
        let base = reserve(&self.task, &config, &self.history, 0)?;
        let mut request = Reservation {
            cpu: base.cpu,
            memory_mib: base.memory_mib,
        };
        if let Some(last) = self.failed_reservation {
            ensure!(
                last.memory_mib < limit.memory_mib,
                "{}: retry requires more than {} MiB, available {} MiB; increase capacity",
                self.task.id,
                last.memory_mib,
                limit.memory_mib
            );
            request.cpu = request.cpu.max(last.cpu.saturating_mul(2).min(limit.cpu));
            request.memory_mib = request
                .memory_mib
                .max(last.memory_mib.saturating_mul(2).min(limit.memory_mib));
        }
        Ok(request)
    }

    fn duration(&self, cpu: u32, local: bool) -> u64 {
        let transfer = if local {
            0
        } else {
            self.transfer_bytes.div_ceil(TRANSFER_BYTES_PER_MS)
        };
        self.history
            .duration_ms
            .max(1)
            .max(self.history.cpu_ms.div_ceil(u64::from(cpu)))
            .saturating_add(transfer)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Rank<'a> {
    chain: Reverse<u128>,
    finish_ms: u64,
    extra_vm_ms: u64,
    risk: u64,
    priority: Reverse<i32>,
    task: &'a str,
    worker: &'a str,
}

impl Scheduler {
    fn overlap(&self, now: Instant) -> BTreeMap<&str, u64> {
        let mut overlap = BTreeMap::new();
        for active in self.held.values() {
            if !matches!(active.phase, Phase::Leased | Phase::Running) {
                continue;
            }
            let elapsed = now.saturating_duration_since(active.start);
            let remaining = Duration::from_millis(active.predicted_ms).saturating_sub(elapsed);
            let key = active.lease.key.worker_id.as_str();
            let longest = overlap.entry(key).or_insert(0u64);
            *longest = (*longest).max(remaining.as_millis() as u64);
        }
        overlap
    }

    pub fn next(&mut self, now: Instant) -> Result<Option<Lease>> {
        self.next_filtered(now, &self.ready().into_iter().collect())
    }

    pub fn next_filtered(
        &mut self,
        now: Instant,
        ready: &BTreeSet<String>,
    ) -> Result<Option<Lease>> {
        if self.held.len() >= self.config.max_parallelism || self.failure.is_some() {
            return Ok(None);
        }
        let mut best = None;
        let mut errors = Vec::new();
        let overlap = self.overlap(now);
        for task in ready {
            let job = self.jobs.get(task).context("unknown ready task")?;
            if !self.eligible(job) {
                continue;
            }
            let mut possible = false;
            for (worker_id, worker) in &self.workers {
                if !worker.connected {
                    continue;
                }
                let reservation = match job.reservation(&self.config, worker.limit) {
                    Ok(request) => request,
                    Err(error) => {
                        errors.push(format!("{worker_id}: {error}"));
                        continue;
                    }
                };
                possible = true;
                if !worker.available.fits(reservation) {
                    continue;
                }
                let local = worker_id == "local";
                let finish_ms = job.duration(reservation.cpu, local);
                let extra_vm_ms = if local {
                    0
                } else {
                    finish_ms.saturating_sub(overlap.get(worker_id.as_str()).copied().unwrap_or(0))
                };
                let rank = Rank {
                    chain: Reverse(job.chain_ms),
                    finish_ms,
                    extra_vm_ms,
                    risk: u64::from(job.history.failures) + u64::from(job.attempts),
                    priority: Reverse(job.task.priority),
                    task,
                    worker: worker_id,
                };
                if best.as_ref().is_none_or(|(current, _)| rank < *current) {
                    best = Some((rank, reservation));
                }
            }
            ensure!(
                possible,
                "{task}: no worker can fit this task; {}",
                errors.join("; ")
            );
            errors.clear();
        }
        let Some((rank, reservation)) = best else {
            return Ok(None);
        };
        let deadline = now
            .checked_add(Duration::from_millis(self.lease_ms))
            .context("lease deadline overflow")?;
        let Rank {
            task,
            worker,
            finish_ms,
            ..
        } = rank;
        let job = self.jobs.get_mut(task).unwrap();
        let task_id = task.to_owned();
        let worker_id = worker.to_owned();
        self.sequence = self.sequence.checked_add(1).context("lease ID overflow")?;
        job.attempts = job
            .attempts
            .checked_add(1)
            .context("attempt number overflow")?;
        self.workers
            .get_mut(&worker_id)
            .unwrap()
            .available
            .take(reservation);
        let lease = Lease {
            key: AttemptKey {
                run: self.run.clone(),
                task_id,
                attempt: job.attempts,
                worker_id,
                lease_id: format!("lease-{}", self.sequence),
            },
            reservation,
            lease_ms: self.lease_ms,
        };
        self.held.insert(
            lease.key.lease_id.clone(),
            Active {
                lease: lease.clone(),
                start: now,
                predicted_ms: finish_ms,
                deadline,
                phase: Phase::Leased,
            },
        );
        Ok(Some(lease))
    }
}
