use std::time::{Duration, Instant};

use prost::Message;

use super::{AttemptKey, BlobRef, Lease, Phase, Scheduler};
use crate::ci_01_contract::{Completion, Decision, Diagnostic, Verdict};
use crate::wire::{Heartbeat, Renewal};

fn decision(verdict: Verdict) -> Decision {
    Decision {
        verdict: verdict.into(),
        error: None,
    }
}

fn rejected(message: impl ToString) -> Decision {
    Decision {
        verdict: Verdict::Rejected.into(),
        error: Some(Diagnostic {
            code: "invalid_completion".into(),
            message: message.to_string(),
            action: "Send the original completion for the running lease.".into(),
        }),
    }
}

impl Scheduler {
    pub fn live(&self, key: &AttemptKey, now: Instant) -> bool {
        self.failure.is_none()
            && self.held.get(&key.lease_id).is_some_and(|active| {
                active.lease.key == *key
                    && matches!(active.phase, Phase::Leased | Phase::Running)
                    && now < active.deadline
            })
    }

    pub fn started(&mut self, key: &AttemptKey, now: Instant) -> bool {
        if !self.live(key, now) {
            return false;
        }
        let active = self.held.get_mut(&key.lease_id).unwrap();
        if active.phase != Phase::Leased {
            return false;
        }
        active.phase = Phase::Running;
        true
    }

    fn renew(&mut self, key: &AttemptKey, now: Instant) -> bool {
        if !self.live(key, now) {
            return false;
        }
        let Some(deadline) = now.checked_add(Duration::from_millis(self.lease_ms)) else {
            return false;
        };
        self.held.get_mut(&key.lease_id).unwrap().deadline = deadline;
        true
    }

    pub fn renew_local(&mut self, key: &AttemptKey, now: Instant) -> bool {
        key.worker_id == "local" && self.renew(key, now)
    }

    pub fn heartbeat(&mut self, heartbeat: &Heartbeat, now: Instant) -> Option<Renewal> {
        let key = &heartbeat.key;
        if !self.renew(key, now) {
            return None;
        }
        let worker = self.workers.get_mut(&key.worker_id).unwrap();
        let mut free = worker.limit;
        for active in self
            .held
            .values()
            .filter(|active| active.lease.key.worker_id == key.worker_id)
        {
            free.take(active.lease.reservation);
        }
        free.cpu = free.cpu.min(heartbeat.free.cpu);
        free.memory_mib = free.memory_mib.min(heartbeat.free.memory_mib);
        free.slots = free.slots.min(heartbeat.free.slots);
        worker.available = free;
        Some(Renewal {
            key: key.clone(),
            lease_ms: self.lease_ms,
        })
    }

    fn release(&mut self, key: &AttemptKey) -> Lease {
        let lease = self.held.remove(&key.lease_id).unwrap().lease;
        let worker = self.workers.get_mut(&key.worker_id).unwrap();
        if !worker.connected {
            return lease;
        }
        if self
            .held
            .values()
            .any(|active| active.lease.key.worker_id == key.worker_id)
        {
            worker.available.cpu += lease.reservation.cpu;
            worker.available.memory_mib += lease.reservation.memory_mib;
            worker.available.slots += 1;
        } else {
            worker.available = worker.limit;
        }
        lease
    }

    pub fn stopped(&mut self, key: &AttemptKey) -> bool {
        if !self
            .held
            .get(&key.lease_id)
            .is_some_and(|active| active.phase == Phase::Revoked && active.lease.key == *key)
        {
            return false;
        }
        self.release(key);
        true
    }

    pub fn confirm_stopped(&mut self, key: &AttemptKey) -> bool {
        if self.stopped(key) {
            return true;
        }
        let Some(active) = self.held.get_mut(&key.lease_id) else {
            return false;
        };
        if active.lease.key != *key || active.phase == Phase::Stopped {
            return false;
        }
        active.phase = Phase::Stopped;
        true
    }

    fn revoke(&mut self, through: Option<Instant>) -> Vec<AttemptKey> {
        let mut revoked = Vec::new();
        let mut stopped = Vec::new();
        for active in self.held.values_mut() {
            if active.phase == Phase::Revoked || through.is_some_and(|now| active.deadline > now) {
                continue;
            }
            if active.phase == Phase::Stopped {
                stopped.push(active.lease.key.clone());
            }
            active.phase = Phase::Revoked;
            revoked.push(active.lease.key.clone());
        }
        for key in stopped {
            self.release(&key);
        }
        revoked
    }

    pub fn expire(&mut self, now: Instant) -> Vec<AttemptKey> {
        let expired = self.revoke(Some(now));
        for key in &expired {
            if !self.repeatable.contains(&key.task_id) || key.attempt > self.config.max_retries {
                self.fail(format!(
                    "{}: lease {} expired on {}; check the worker and retry the run",
                    key.task_id, key.lease_id, key.worker_id
                ));
            }
        }
        expired
    }

    pub fn cancel(&mut self) -> Vec<AttemptKey> {
        if !self.succeeded() {
            self.fail("run cancelled".into());
        }
        self.revoke(None)
    }

    pub fn check(&self, reply: &Completion, now: Instant) -> Option<Decision> {
        let key = &reply.key;
        if let Err(error) = reply.validate() {
            return Some(rejected(error));
        }
        if let Some(saved) = self.replies.get(key) {
            return Some(if *saved == BlobRef::new(&reply.encode_to_vec()) {
                decision(Verdict::Duplicate)
            } else {
                rejected("conflicting completion")
            });
        }
        if !self.live(key, now) {
            return Some(decision(Verdict::Stale));
        }
        if self.held[&key.lease_id].phase != Phase::Running {
            return Some(rejected("attempt has not started"));
        }
        None
    }

    pub fn complete_verified(
        &mut self,
        reply: &Completion,
        now: Instant,
        safe_to_retry: bool,
    ) -> Decision {
        if let Some(decision) = self.check(reply, now) {
            return decision;
        }
        let key = &reply.key;
        self.replies
            .insert(key.clone(), BlobRef::new(&reply.encode_to_vec()));
        let lease = self.release(key);
        if reply.error.is_some() {
            self.fail(format!(
                "{}: worker transfer or output verification failed; check observation and worker availability",
                key.task_id
            ));
        } else if reply.exit_code == 0 {
            self.done.insert(key.task_id.clone());
        } else if reply.resource_failure
            && safe_to_retry
            && key.attempt <= self.config.max_retries
            && key.attempt < u32::MAX
            && self.workers.values().any(|worker| {
                worker.connected
                    && worker.limit.memory_mib > lease.reservation.memory_mib
                    && self.jobs[&key.task_id]
                        .reservation(&self.config, worker.limit)
                        .is_ok()
            })
        {
            self.jobs.get_mut(&key.task_id).unwrap().failed_reservation = Some(lease.reservation);
        } else if reply.resource_failure {
            self.fail(format!(
                "{}: resource limit at {} CPU and {} MiB; check for partial writes, increase capacity or maxRetries",
                key.task_id, lease.reservation.cpu, lease.reservation.memory_mib
            ));
        } else {
            self.fail(format!(
                "{}: attempt {} failed with exit code {}; check the task log",
                key.task_id, key.attempt, reply.exit_code
            ));
        }
        decision(Verdict::Accepted)
    }
}
