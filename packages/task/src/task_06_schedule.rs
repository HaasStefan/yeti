use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, ensure};

use crate::model::{Config, Graph, History, Task};

const EXACT_LIMIT: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reservation {
    pub id: String,
    pub cpu: u32,
    pub memory_mib: u64,
}

pub fn release(active: &mut Vec<Reservation>, id: &str) -> Result<Reservation> {
    let index = active
        .iter()
        .position(|reservation| reservation.id == id)
        .ok_or_else(|| anyhow::anyhow!("{id}: no active reservation to release"))?;
    Ok(active.remove(index))
}

pub fn can_retry(config: &Config, reservation: &Reservation, attempt: u32) -> bool {
    (1..=config.max_retries).contains(&attempt)
        && reservation.cpu <= config.cpu
        && reservation.memory_mib < config.memory_mib
}

#[derive(Clone, Copy)]
struct Budget {
    cpu: u32,
    memory_mib: u64,
    slots: usize,
}

impl Budget {
    fn take(self, reservation: &Reservation) -> Option<Self> {
        Some(Self {
            cpu: self.cpu.checked_sub(reservation.cpu)?,
            memory_mib: self.memory_mib.checked_sub(reservation.memory_mib)?,
            slots: self.slots.checked_sub(1)?,
        })
    }
}

pub fn reserve(
    task: &Task,
    config: &Config,
    history: &History,
    retries: u32,
) -> Result<Reservation> {
    let id = &task.id;
    ensure!(task.weight > 0, "{id}: weight must be positive");
    let max_cpu = u128::from(config.cpu);
    let max_memory = u128::from(config.memory_mib);
    let weight = u128::from(task.weight);
    let cpu = match task.cpu {
        Some(cpu) => u128::from(cpu) * weight,
        None => {
            let estimate = if history.cpu_ms > 0 {
                history.cpu_ms.div_ceil(history.duration_ms.max(1))
            } else {
                u64::from(config.cpu.div_ceil(2))
            };
            (u128::from(estimate) * weight).min(max_cpu)
        }
    };
    let memory = match task.memory_mib {
        Some(memory) => u128::from(memory) * weight,
        None => {
            let estimate = if history.peak_kib > 0 {
                (u128::from(history.peak_kib) * 5).div_ceil(4 * 1024)
            } else {
                max_memory.div_ceil(2)
            };
            let after_oom = u128::from(history.pressure_mib) * 2;
            (estimate * weight).max(after_oom).min(max_memory)
        }
    };
    ensure!(
        cpu > 0 && memory > 0,
        "{id}: cpu and memoryMiB must be positive"
    );
    ensure!(
        cpu <= max_cpu && memory <= max_memory,
        "{id}: requires {cpu} CPU and {memory} MiB, available {max_cpu} CPU and {max_memory} MiB; increase capacity or reduce demand"
    );
    let grow = |attempt: u32| {
        let shift = attempt.min(64);
        (
            (cpu << shift).min(max_cpu),
            (memory << shift).min(max_memory),
        )
    };
    let (cpu, memory) = grow(retries);
    ensure!(
        retries == 0 || grow(retries - 1).1 < memory,
        "{id}: retry requires more than {max_memory} MiB available; increase capacity"
    );
    Ok(Reservation {
        id: id.clone(),
        cpu: cpu as u32,
        memory_mib: memory as u64,
    })
}

struct Job<'a> {
    task: &'a Task,
    reservation: Reservation,
    active: bool,
    duration: u64,
    risk: u64,
}

pub fn choose(
    graph: &Graph,
    config: &Config,
    done: &BTreeSet<String>,
    active: &[Reservation],
    history: &BTreeMap<String, History>,
    retries: &BTreeMap<String, u32>,
) -> Result<Vec<Reservation>> {
    config.validate()?;
    let capacity = Budget {
        cpu: config.cpu,
        memory_mib: config.memory_mib,
        slots: config.max_parallelism,
    };
    let mut free = capacity;
    let mut running = BTreeMap::new();
    for reservation in active {
        let id = &reservation.id;
        ensure!(
            reservation.cpu > 0 && reservation.memory_mib > 0,
            "{id}: active reservation must be positive"
        );
        ensure!(
            !done.contains(id) && running.insert(id, reservation).is_none(),
            "{id}: duplicate or completed active task"
        );
        free = free.take(reservation).ok_or_else(|| {
            anyhow::anyhow!("{id}: active reservations exceed CPU, memory or parallelism limits")
        })?;
    }
    let unknown = History::default();
    let mut jobs = Vec::new();
    for task in &graph.tasks {
        let id = &task.id;
        if done.contains(id) {
            continue;
        }
        let prior = history.get(id).unwrap_or(&unknown);
        let count = retries.get(id).copied().unwrap_or_default();
        ensure!(
            count <= config.max_retries,
            "{id}: retry {count} exceeds maxRetries {}",
            config.max_retries
        );
        let active = running.remove(id);
        let reservation = if let Some(reservation) = active {
            ensure!(
                task.deps.iter().all(|dep| done.contains(dep)),
                "{id}: active before prerequisites succeeded"
            );
            reservation.clone()
        } else {
            reserve(task, config, prior, count)?
        };
        jobs.push(Job {
            task,
            reservation,
            active: active.is_some(),
            duration: prior.duration_ms.max(1),
            risk: u64::from(prior.failures) + u64::from(count),
        });
    }
    if let Some((id, _)) = running.first_key_value() {
        anyhow::bail!("{id}: unknown active task");
    }
    if jobs.is_empty() {
        return Ok(Vec::new());
    }
    jobs.sort_unstable_by_key(|job| (job.risk, Reverse(job.task.priority), &job.task.id));
    let ids: BTreeMap<_, _> = jobs
        .iter()
        .enumerate()
        .map(|(i, job)| (&job.task.id, i))
        .collect();
    ensure!(ids.len() == jobs.len(), "duplicate task ID");
    for job in &jobs {
        for dep in &job.task.deps {
            ensure!(
                done.contains(dep) || ids.contains_key(dep),
                "{}: unknown prerequisite {dep}",
                job.task.id
            );
        }
    }
    let selected = if jobs.len() <= EXACT_LIMIT {
        exact(&jobs, &ids, capacity)?
    } else {
        critical_path_heuristic(&jobs, &ids, free)?
    };
    Ok(selected
        .into_iter()
        .map(|i| jobs[i].reservation.clone())
        .collect())
}

type Indices<'a> = BTreeMap<&'a String, usize>;

#[derive(Clone, Copy, Default)]
struct State {
    completed: u8,
    remaining: [u64; EXACT_LIMIT],
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Plan {
    finish: u128,
    retry_exposure: u128,
    preferred_starts: Reverse<u8>,
}

fn exact(jobs: &[Job<'_>], ids: &Indices<'_>, capacity: Budget) -> Result<Vec<usize>> {
    let mut state = State::default();
    let mut deps = [0u8; EXACT_LIMIT];
    for (i, job) in jobs.iter().enumerate() {
        if job.active {
            state.remaining[i] = job.duration.saturating_sub(1).max(1);
        }
        for dep in job.task.deps.iter().filter_map(|id| ids.get(id)) {
            deps[i] |= 1 << dep;
        }
    }
    let best = search(jobs, &deps, capacity, state)
        .ok_or_else(|| anyhow::anyhow!("cannot schedule tasks: check dependency cycles"))?;
    let starts = best.preferred_starts.0.reverse_bits();
    Ok((0..jobs.len()).filter(|i| starts & (1 << i) != 0).collect())
}

fn search(
    jobs: &[Job<'_>],
    deps: &[u8; EXACT_LIMIT],
    capacity: Budget,
    state: State,
) -> Option<Plan> {
    let mut free = capacity;
    let mut ready = 0u8;
    let mut risk = 0;
    for (i, job) in jobs.iter().enumerate() {
        if state.remaining[i] != 0 {
            free = free.take(&job.reservation)?;
            risk += job.risk;
        } else if state.completed & (1 << i) == 0 && deps[i] & !state.completed == 0 {
            ready |= 1 << i;
        }
    }
    let mut best = None;
    let mut starts = ready;
    loop {
        let mut next = state;
        let mut available = Some(free);
        let mut exposure = risk;
        for (i, job) in jobs.iter().enumerate() {
            if starts & (1 << i) != 0 {
                available = available.and_then(|budget| budget.take(&job.reservation));
                next.remaining[i] = job.duration;
                exposure += job.risk;
            }
        }
        if let Some(budget) = available {
            let running = capacity.slots - budget.slots;
            if running > 0 {
                let tick = next.remaining.iter().copied().filter(|&n| n != 0).min()?;
                for (i, remaining) in next.remaining.iter_mut().enumerate() {
                    if *remaining != 0 {
                        *remaining -= tick;
                        if *remaining == 0 {
                            next.completed |= 1 << i;
                        }
                    }
                }
                let mut plan = Plan {
                    finish: u128::from(tick),
                    retry_exposure: if running > 1 {
                        u128::from(exposure) * u128::from(tick)
                    } else {
                        0
                    },
                    preferred_starts: Reverse(starts.reverse_bits()),
                };
                if next.completed.count_ones() as usize != jobs.len() {
                    let tail = search(jobs, deps, capacity, next)?;
                    plan.finish += tail.finish;
                    plan.retry_exposure += tail.retry_exposure;
                }
                if best.as_ref().is_none_or(|old| plan < *old) {
                    best = Some(plan);
                }
            }
        }
        if starts == 0 {
            return best;
        }
        starts = (starts - 1) & ready;
    }
}

fn critical_path_heuristic(
    jobs: &[Job<'_>],
    ids: &Indices<'_>,
    mut free: Budget,
) -> Result<Vec<usize>> {
    let mut children = vec![0usize; jobs.len()];
    let mut ready = Vec::new();
    for (i, job) in jobs.iter().enumerate() {
        let mut eligible = !job.active;
        for &parent in job.task.deps.iter().filter_map(|dep| ids.get(dep)) {
            children[parent] += 1;
            eligible = false;
        }
        if eligible {
            ready.push(i);
        }
    }
    let mut paths: Vec<_> = jobs.iter().map(|job| u128::from(job.duration)).collect();
    let mut leaves: Vec<_> = (0..jobs.len()).filter(|&i| children[i] == 0).collect();
    while let Some(i) = leaves.pop() {
        for &parent in jobs[i].task.deps.iter().filter_map(|dep| ids.get(dep)) {
            paths[parent] = paths[parent].max(paths[i] + u128::from(jobs[parent].duration));
            children[parent] -= 1;
            if children[parent] == 0 {
                leaves.push(parent);
            }
        }
    }
    ensure!(
        children.iter().all(|&n| n == 0),
        "cannot schedule tasks: check dependency cycles"
    );
    ready.sort_unstable_by_key(|&i| (Reverse(paths[i]), i));
    ready.retain(|&i| {
        if let Some(rest) = free.take(&jobs[i].reservation) {
            free = rest;
            true
        } else {
            false
        }
    });
    Ok(ready)
}
