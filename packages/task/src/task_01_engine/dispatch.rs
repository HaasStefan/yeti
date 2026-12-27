use std::collections::{BTreeMap, BTreeSet};
use std::panic::AssertUnwindSafe;
use std::sync::mpsc;
use std::thread;

use anyhow::{Result, anyhow, ensure};
use serde_json::json;

use super::{
    Attempt, Build, Capture, Execution, Graph, Launch, Outcome, Reservation, RunFailure, Task,
};
use crate::task_06_schedule::{choose, release};

struct Job<'a> {
    task: &'a Task,
    attempt: Attempt,
}

fn execute_batch<'a>(
    build: &Build<'_>,
    capture: &Capture<'_>,
    mut jobs: Vec<Job<'a>>,
    active: &[Reservation],
) -> Vec<(Job<'a>, Result<Execution>)> {
    let worker = match capture() {
        Ok(worker) => worker,
        Err(error) => {
            return jobs
                .into_iter()
                .map(|job| (job, Err(anyhow!("capture task inputs: {error:#}"))))
                .collect();
        }
    };
    thread::scope(|scope| {
        let worker = &worker;
        let clock = build.clock;
        let (tx, rx) = mpsc::channel();
        for (index, (job, reservation)) in jobs.iter().zip(active).enumerate() {
            let task = job.task;
            let send = tx.clone();
            let spawn = thread::Builder::new().spawn_scoped(scope, move || {
                let output = std::panic::catch_unwind(AssertUnwindSafe(|| {
                    worker(task, reservation.cpu, reservation.memory_mib)
                }))
                .unwrap_or_else(|_| Err(anyhow!("task observer panicked; run a clean build")));
                send.send((index, clock.elapsed().as_millis() as u64, output))
                    .expect("coordinator drains every worker");
            });
            if let Err(error) = spawn {
                tx.send((index, build.elapsed(), Err(error.into())))
                    .expect("coordinator owns receiver");
            }
        }
        drop(tx);
        let mut results = BTreeMap::new();
        for (index, end_ms, output) in rx {
            let attempt = &mut jobs[index].attempt;
            attempt.end_ms = Some(end_ms);
            let measured = output.and_then(|output| {
                build.measure(&active[index], attempt, &output)?;
                Ok(output)
            });
            results.insert(index, measured);
        }
        jobs.into_iter().zip(results.into_values()).collect()
    })
}

impl Build<'_> {
    pub(super) fn schedule(
        &mut self,
        graph: &Graph,
        targets: &[String],
        capture: &Capture<'_>,
    ) -> Result<()> {
        self.emit(None, None, "requested", json!({"targets":targets}))?;
        self.dispatch(graph, capture)?;
        for warning in &self.evidence.warnings {
            self.emit(None, None, "warning", json!({"reason":warning}))?;
        }
        let entries = std::mem::take(&mut self.pending);
        if self.config.cache_enabled() {
            self.cache.publish(entries)
        } else {
            self.cache.remember(entries)
        }
    }

    fn dispatch(&mut self, graph: &Graph, capture: &Capture<'_>) -> Result<()> {
        let history = self
            .store
            .history_for(&self.config.project, &self.keys.weak)?;
        let tasks: BTreeMap<_, _> = graph.tasks.iter().map(|t| (t.id.as_str(), t)).collect();
        let mut queued = BTreeSet::new();
        while self.done.len() < tasks.len() {
            let mut active = Vec::new();
            let mut jobs = Vec::new();
            loop {
                for task in &graph.tasks {
                    if !self.done.contains(&task.id)
                        && task.deps.iter().all(|id| self.done.contains(id))
                        && queued.insert(task.id.as_str())
                    {
                        let attempt = self.retries.get(&task.id).copied().unwrap_or_default() + 1;
                        self.emit(Some(&task.id), Some(attempt), "queued", json!({}))?;
                    }
                }
                let mut replayed = false;
                for reservation in choose(
                    graph,
                    self.config,
                    &self.done,
                    &active,
                    &history,
                    &self.retries,
                )? {
                    let task = tasks[reservation.id.as_str()];
                    let mut attempt = self.attempt(&reservation);
                    match self.prepare(task, &reservation, &mut attempt) {
                        Ok(Launch::Execute) => {
                            active.push(reservation);
                            jobs.push(Job { task, attempt });
                        }
                        Ok(Launch::Replayed) => {
                            self.complete(attempt, Ok(Outcome::Succeeded))?;
                            replayed = true;
                        }
                        Err(error) => self.complete(attempt, Err(error))?,
                    }
                }
                if !replayed {
                    break;
                }
            }
            if jobs.is_empty() {
                ensure!(
                    self.done.len() == tasks.len(),
                    "no runnable task; check prerequisites and resource limits"
                );
                break;
            }
            let mut errors = Vec::new();
            for (Job { task, mut attempt }, output) in execute_batch(self, capture, jobs, &active) {
                let reservation = release(&mut active, &task.id)?;
                let result = output.and_then(|output| {
                    self.accept(task, &reservation, &mut attempt, output, errors.is_empty())
                });
                if matches!(result, Ok(Outcome::Retry)) {
                    queued.remove(task.id.as_str());
                }
                if let Err(error) = self.complete(attempt, result) {
                    errors.push(RunFailure::reason(&self.run.graph, &error));
                }
            }
            ensure!(errors.is_empty(), RunFailure(errors.join("; ")));
        }
        Ok(())
    }
}
