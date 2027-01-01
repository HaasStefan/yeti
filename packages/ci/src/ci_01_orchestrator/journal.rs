use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use yeti_task::model::{Attempt, Event, Run};
use yeti_task::task_05_history::{Store, redact};

use super::Artifacts;
use crate::ci_01_contract::{AttemptKey, Capacity, Completion, Diagnostic};
use crate::ci_01_schedule::Lease;

struct Usage {
    joined: u64,
    left: Option<u64>,
    busy_since: u64,
    active: usize,
    active_ms: u64,
    cpu_ms: u64,
    peak_kib: u64,
}

impl Usage {
    fn summary(&self, worker: &str, elapsed: u64) -> Value {
        let end = self.left.unwrap_or(elapsed);
        let active = if self.active == 0 {
            0
        } else {
            end.saturating_sub(self.busy_since)
        };
        json!({
            "workerId":worker, "elapsedMs":end - self.joined, "activeMs":self.active_ms + active,
            "cpuMs":self.cpu_ms, "peakKiB":self.peak_kib
        })
    }
}

pub(super) struct Journal<'a> {
    store: &'a Store,
    run: &'a Run,
    clock: Instant,
    warnings: BTreeSet<String>,
    active: BTreeMap<AttemptKey, Attempt>,
    workers: BTreeMap<String, Usage>,
    misses: BTreeMap<String, u64>,
    failure_code: Option<String>,
}

impl<'a> Journal<'a> {
    pub fn new(store: &'a Store, run: &'a Run, clock: Instant) -> Self {
        Self {
            store,
            run,
            clock,
            warnings: BTreeSet::new(),
            active: BTreeMap::new(),
            workers: BTreeMap::new(),
            misses: BTreeMap::new(),
            failure_code: None,
        }
    }

    pub fn elapsed(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    pub fn warn(&mut self, message: &str) {
        self.warnings.insert(redact(&self.run.graph, message));
    }

    pub fn retained(&mut self, error: &anyhow::Error) {
        if let Some(view) = error.downcast_ref::<crate::ci_01_worker::RetainedView>() {
            self.warnings.insert(view.to_string());
        }
    }

    pub fn worker_failure(&mut self, category: &str) {
        if crate::ci_01_worker::safe_category(category) {
            self.failure_code = Some(category.to_owned());
        }
    }

    pub fn emit(
        &self,
        task: Option<&str>,
        attempt: Option<u32>,
        kind: &str,
        data: Value,
    ) -> Result<()> {
        self.store.event(&Event {
            run_id: self.run.id.clone(),
            sequence: 0,
            elapsed_ms: self.elapsed(),
            task_id: task.map(str::to_owned),
            attempt,
            kind: kind.into(),
            data,
        })?;
        Ok(())
    }

    pub fn event(&self, key: &AttemptKey, kind: &str, mut data: Value) -> Result<()> {
        data["workerId"] = json!(key.worker_id);
        data["leaseId"] = json!(key.lease_id);
        self.emit(Some(&key.task_id), Some(key.attempt), kind, data)
    }

    pub fn joined(&mut self, id: &str, capacity: Capacity) -> Result<()> {
        let joined = if id == "local" { 0 } else { self.elapsed() };
        self.workers.insert(
            id.into(),
            Usage {
                joined,
                left: None,
                busy_since: 0,
                active: 0,
                active_ms: 0,
                cpu_ms: 0,
                peak_kib: 0,
            },
        );
        self.emit(
            None,
            None,
            "registered",
            json!({"workerId":id, "capacity":capacity}),
        )
    }

    pub fn left(&mut self, id: &str) -> Result<()> {
        let now = self.elapsed();
        if let Some(worker) = self.workers.get_mut(id) {
            worker.left.get_or_insert(now);
        }
        self.emit(None, None, "disconnected", json!({"workerId":id}))
    }

    fn attempt(&self, id: &str, number: u32, cache: &str, start_ms: u64) -> Attempt {
        Attempt {
            run_id: self.run.id.clone(),
            task_id: id.into(),
            attempt: number,
            state: "running".into(),
            start_ms,
            end_ms: None,
            cpu_ms: 0,
            peak_kib: 0,
            cache: cache.into(),
            reason: None,
            exit_code: None,
            stdout: String::new(),
            stderr: String::new(),
        }
    }

    pub fn hit(&self, id: &str, source: &str, start: Instant, strong: &str) -> Result<()> {
        let start_ms = start.saturating_duration_since(self.clock).as_millis() as u64;
        let mut attempt = self.attempt(id, 1, "hit", start_ms);
        attempt.state = "succeeded".into();
        attempt.end_ms = Some(self.elapsed());
        self.store.record(&attempt)?;
        self.emit(
            Some(id),
            Some(1),
            "cache",
            json!({"decision":"hit","source":source,"strong":strong}),
        )?;
        self.emit(
            Some(id),
            Some(1),
            "completed",
            json!({"state":"succeeded","exitCode":null,"reason":null}),
        )
    }

    pub fn miss(&mut self, id: &str, elapsed: u64) {
        self.misses.insert(id.into(), elapsed);
    }

    pub fn assigned(&mut self, lease: &Lease, enabled: bool) -> Result<()> {
        let key = &lease.key;
        let decision = if enabled { "miss" } else { "bypass" };
        let now = self.elapsed();
        let attempt = self.attempt(&key.task_id, key.attempt, decision, now);
        let worker = self
            .workers
            .get_mut(&key.worker_id)
            .context("unknown worker")?;
        if worker.active == 0 {
            worker.busy_since = now;
        }
        worker.active += 1;
        self.store.record(&attempt)?;
        self.active.insert(key.clone(), attempt);
        self.event(key, "assigned", json!(lease.reservation))?;
        let lookup_ms = self
            .misses
            .get(&key.task_id)
            .filter(|_| key.attempt == 1)
            .copied()
            .unwrap_or_default();
        self.event(
            key,
            "cache",
            json!({"decision":decision,"source":null,"lookupMs":lookup_ms}),
        )
    }

    pub fn completed(
        &mut self,
        lease: &Lease,
        result: Option<&Completion>,
        reason: Option<&str>,
    ) -> Result<()> {
        let key = &lease.key;
        let mut attempt = self.active.remove(key).context("unknown active attempt")?;
        let end = self.elapsed();
        attempt.end_ms = Some(end);
        attempt.reason = reason.map(str::to_owned);
        attempt.state = if reason.is_some() {
            "failed"
        } else {
            "succeeded"
        }
        .into();
        if let Some(reply) = result {
            if let Some(error) = &reply.error {
                if matches!(error.code.as_str(), "ci_stage" | "ci_execution") {
                    self.worker_failure(&error.message);
                    if let Some(category) = &self.failure_code {
                        attempt.reason = Some(category.clone());
                    }
                    if error
                        .action
                        .strip_prefix("inspect retained private view ci-")
                        .is_some_and(|name| {
                            name.len() == 32 && name.bytes().all(|byte| byte.is_ascii_hexdigit())
                        })
                    {
                        self.warnings
                            .insert(format!("{}: {}", key.worker_id, error.action));
                    }
                }
            }
            attempt.exit_code = Some(reply.exit_code);
            attempt.cpu_ms = reply.cpu_ms;
            attempt.peak_kib = reply.peak_kib;
            attempt.stdout = reply.stdout.clone().unwrap_or_default();
            attempt.stderr = reply.stderr.clone().unwrap_or_default();
            self.event(
                key,
                "sample",
                json!({"cpuMs":reply.cpu_ms,"peakKiB":reply.peak_kib}),
            )?;
            if reply.resource_failure {
                self.event(key, "resourceFailure", json!(lease.reservation))?;
            }
        }
        let worker = self
            .workers
            .get_mut(&key.worker_id)
            .context("unknown worker")?;
        worker.active -= 1;
        if worker.active == 0 {
            worker.active_ms += worker.left.unwrap_or(end).saturating_sub(worker.busy_since);
        }
        worker.cpu_ms = worker.cpu_ms.saturating_add(attempt.cpu_ms);
        worker.peak_kib = worker.peak_kib.max(attempt.peak_kib);
        self.store.record(&attempt)?;
        self.event(
            key,
            "completed",
            json!({
                "state":attempt.state,"exitCode":attempt.exit_code,"reason":attempt.reason
            }),
        )
    }

    pub fn finish(
        mut self,
        results: &Artifacts<'_>,
        outcome: Result<()>,
        output: PathBuf,
    ) -> Value {
        let succeeded = outcome.is_ok();
        let state = if succeeded { "succeeded" } else { "failed" };
        for warning in results.evidence.warnings() {
            self.warn(warning);
        }
        let error = outcome.err().map(|cause| Diagnostic {
            code: self.failure_code.take().unwrap_or_else(|| "ci_run_failed".into()),
            message: redact(&self.run.graph, &cause.to_string()),
            action: "Check the failed task, worker capacity and guest settings. Retry from a clean commit.".into(),
        });
        let event = self.emit(None, None, "finished", json!({"state":state,"error":error}));
        let elapsed = self.elapsed();
        let saved = self
            .store
            .finish(&self.run.id, state, self.run.started_ms + elapsed);
        if event.is_err() || saved.is_err() {
            self.warn("Could not finalize history. Check project storage before the next run.");
        }
        let mut attempts = self.store.attempts(&self.run.id).unwrap_or_else(|_| {
            self.warn("Could not read attempt history. Check project storage.");
            Vec::new()
        });
        for attempt in &mut attempts {
            attempt.stdout.clear();
            attempt.stderr.clear();
        }
        let events = self
            .store
            .events(&self.run.id, 0, i64::MAX as usize)
            .unwrap_or_else(|_| {
                self.warn("Could not read events. Check project storage.");
                Vec::new()
            });
        let workers: Vec<_> = self
            .workers
            .iter()
            .map(|(id, usage)| usage.summary(id, elapsed))
            .collect();
        let conditional: Vec<_> = results
            .plan
            .selected
            .tasks
            .iter()
            .filter(|task| results.keys.conditional.contains(&task.id))
            .map(|task| &task.id)
            .collect();
        let chain = results.plan.timed_chain(&attempts, &self.misses);
        let attempts: Vec<_> = attempts
            .into_iter()
            .map(|attempt| {
                let mut data = json!(attempt);
                if let Some(object) = data.as_object_mut() {
                    object.remove("stdout");
                    object.remove("stderr");
                }
                data
            })
            .collect();
        json!({
            "version":1,"runId":self.run.id,"state":state,"error":error,"events":events,
            "attempts":attempts,"elapsedMs":elapsed,"workers":workers,
            "criticalChainMs":chain,
            "snapshot":results.key.snapshot,"graphDigest":results.key.graph_digest,
            "warnings":self.warnings,"conditional":conditional,"output":succeeded.then_some(output)
        })
    }
}
