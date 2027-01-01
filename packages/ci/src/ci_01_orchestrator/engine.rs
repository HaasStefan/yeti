use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::oneshot;
use tokio::task::JoinSet;
use tokio::time::{interval, timeout};
use yeti_task::model::Config;
use yeti_task::task_05_cache::{Blobs, Cache};

use super::{Artifacts, Journal, LEASE_MS, artifacts::Verified};
use crate::ci_01_contract::{Assignment, AttemptKey, Completion, Decision, Verdict, WorkerCaps};
use crate::ci_01_schedule::{Lease, Scheduler, capacity};
use crate::ci_01_transport::{Allowlist, Peer, PeerEvent, Server, Tls, listen};
use crate::ci_01_worker::execute;
use crate::wire::Heartbeat;

#[cfg(test)]
mod tests;

const GRACE: Duration = Duration::from_secs(5);

enum Job {
    Lookup(String, Instant, u64, Result<Option<Box<Verified>>>),
    Executed(AttemptKey, Result<Option<Box<(Completion, Blobs)>>>),
    Verified(AttemptKey, Result<Box<Verified>>),
}

struct Reply {
    message: Completion,
    waiters: Vec<oneshot::Sender<Decision>>,
}

impl Reply {
    fn send(self, mut decision: Decision) {
        for waiter in self.waiters {
            let _ = waiter.send(decision.clone());
            if decision.verdict() == Verdict::Accepted {
                decision.verdict = Verdict::Duplicate.into();
            }
        }
    }
}

fn verdict(value: Verdict) -> Decision {
    Decision {
        verdict: value.into(),
        error: None,
    }
}

#[derive(Default)]
struct Pool {
    peers: BTreeMap<String, Peer>,
    leases: BTreeMap<AttemptKey, Lease>,
    local: BTreeMap<AttemptKey, Arc<AtomicBool>>,
    verifying: BTreeMap<AttemptKey, Reply>,
    jobs: JoinSet<Job>,
    checking: BTreeSet<String>,
    misses: BTreeSet<String>,
}

impl Drop for Pool {
    fn drop(&mut self) {
        for stop in self.local.values() {
            stop.store(true, Ordering::Release);
        }
    }
}

pub(super) struct Engine<'a, 'b> {
    config: &'a Config,
    cache: &'a Cache,
    scheduler: Scheduler,
    artifacts: Artifacts<'a>,
    journal: &'b mut Journal<'a>,
    pool: Pool,
}

impl<'a, 'b> Engine<'a, 'b> {
    pub fn new(
        config: &'a Config,
        cache: &'a Cache,
        scheduler: Scheduler,
        artifacts: Artifacts<'a>,
        journal: &'b mut Journal<'a>,
    ) -> Self {
        Self {
            config,
            cache,
            scheduler,
            artifacts,
            journal,
            pool: Pool::default(),
        }
    }

    pub fn into_artifacts(self) -> Artifacts<'a> {
        self.artifacts
    }

    pub async fn run(&mut self, local: WorkerCaps) -> Result<()> {
        let mut interrupt = signal(SignalKind::interrupt())?;
        let mut terminate = signal(SignalKind::terminate())?;
        self.journal.emit(None, None, "resolved", json!({
            "graphDigest":self.artifacts.key.graph_digest,
            "selected":self.artifacts.plan.selected.tasks.iter().map(|task| &task.id).collect::<Vec<_>>()
        }))?;
        self.journal.joined("local", local.capacity)?;
        let mut server = match std::env::var_os("YETI_CI_LISTEN") {
            None => None,
            Some(value) => {
                let address = value
                    .to_str()
                    .context("expected a UTF-8 YETI_CI_LISTEN")?
                    .parse()
                    .context("expected a socket address in YETI_CI_LISTEN")?;
                let tls = Tls::from_env().context("check the coordinator TLS settings")?;
                let allowlist = Allowlist::from_env().context("check the coordinator allowlist")?;
                Some(
                    listen(
                        address,
                        tls,
                        allowlist,
                        self.artifacts.key.clone(),
                        local.guest,
                    )
                    .await
                    .context("could not start YETI_CI_LISTEN; check the socket and TLS settings")?,
                )
            }
        };
        let outcome = tokio::select! {
            biased;
            _ = interrupt.recv() => Err(anyhow::anyhow!("run cancelled by SIGINT")),
            _ = terminate.recv() => Err(anyhow::anyhow!("run cancelled by SIGTERM")),
            result = self.drive(&mut server) => result,
        };
        if outcome.is_err() {
            for key in self.scheduler.cancel() {
                let _ = self.revoke(&key, "cancel");
            }
        }
        if let Some(mut server) = server {
            self.drain(&mut server).await;
            if server.shutdown().await.is_err() {
                self.journal
                    .warn("Coordinator shutdown failed. Inspect the listener.");
            }
        }
        while let Some(job) = self.pool.jobs.join_next().await {
            if let Ok(
                Job::Executed(_, Err(error))
                | Job::Verified(_, Err(error))
                | Job::Lookup(_, _, _, Err(error)),
            ) = job
            {
                self.journal.retained(&error);
            }
        }
        outcome?;
        tokio::select! {
            biased;
            _ = interrupt.recv() => bail!("run cancelled by SIGINT"),
            _ = terminate.recv() => bail!("run cancelled by SIGTERM"),
            _ = tokio::task::yield_now() => Ok(()),
        }
    }

    async fn drain(&mut self, server: &mut Server) {
        for peer in self.pool.peers.values() {
            let _ = peer.drain("run finished");
        }
        let _ = timeout(Duration::from_secs(3), async {
            while !self.pool.peers.is_empty() {
                let Some(event) = server.events.recv().await else {
                    break;
                };
                match event {
                    PeerEvent::Registered(_, peer) => {
                        let _ = peer.drain("run finished");
                    }
                    PeerEvent::Complete(reply, _, waiter) => {
                        let decision = self
                            .scheduler
                            .check(&reply, Instant::now())
                            .unwrap_or_else(|| verdict(Verdict::Stale));
                        let _ = waiter.send(decision);
                    }
                    PeerEvent::Disconnected(id) => {
                        self.pool.peers.remove(&id);
                        let _ = self.journal.left(&id);
                    }
                    PeerEvent::Stopped(key) => {
                        if self.scheduler.confirm_stopped(&key) {
                            let _ = self.journal.event(&key, "stopped", json!({}));
                        }
                    }
                    PeerEvent::Heartbeat(_) | PeerEvent::Started(_) => {}
                }
            }
        })
        .await;
    }

    async fn drive(&mut self, server: &mut Option<Server>) -> Result<()> {
        let mut deadline = server.as_ref().map(|_| Instant::now() + GRACE);
        let mut blocked = None;
        let mut tick = interval(Duration::from_millis(200));
        let mut renew_at = Instant::now() + Duration::from_millis(LEASE_MS / 3);
        loop {
            let now = Instant::now();
            let expired = self.scheduler.expire(now);
            let mut expiry_error = Ok(());
            for key in expired {
                let failed = self.pool.verifying.get(&key).is_some_and(|reply| {
                    reply.message.exit_code != 0 || reply.message.error.is_some()
                });
                expiry_error = self.revoke(&key, "expired").and(expiry_error);
                if failed {
                    expiry_error = Err(anyhow::anyhow!(
                        "{}: failed worker reply expired before verification; do not retry partial work",
                        key.task_id
                    ));
                    continue;
                }
                if self.scheduler.failure().is_none() {
                    expiry_error = expiry_error.and(self.journal.event(
                        &key,
                        "retry",
                        json!({"reason":"lease expired"}),
                    ));
                }
            }
            expiry_error?;
            if let Some(reason) = self.scheduler.failure() {
                bail!("{reason}");
            }
            if self.scheduler.succeeded() && deadline.is_none() {
                return Ok(());
            }
            if now >= renew_at {
                let current = capacity(self.config);
                for key in self.pool.local.keys() {
                    if let Ok(free) = current.as_ref() {
                        self.scheduler.heartbeat(
                            &Heartbeat {
                                key: key.clone(),
                                free: *free,
                                elapsed_ms: self.journal.elapsed(),
                            },
                            now,
                        );
                    } else {
                        self.scheduler.renew_local(key, now);
                    }
                }
                renew_at = now + Duration::from_millis(LEASE_MS / 3);
            }
            if deadline.is_some_and(|end| end <= now) {
                deadline = None;
            }
            self.preflight()?;
            if deadline.is_none() {
                while let Some(lease) = self
                    .scheduler
                    .next_filtered(Instant::now(), &self.pool.misses)?
                {
                    self.dispatch(lease)?;
                }
                self.drain_idle();
                if self.scheduler.active() == 0 && self.pool.checking.is_empty() {
                    ensure!(
                        now.saturating_duration_since(*blocked.get_or_insert(now)) < GRACE,
                        "no confirmed free capacity for {}; check stopped workers before retrying",
                        self.scheduler.ready().join(", ")
                    );
                } else {
                    blocked = None;
                }
            }
            tokio::select! {
                _ = tick.tick() => (),
                job = self.pool.jobs.join_next(), if !self.pool.jobs.is_empty() => {
                    self.job(job.context("missing worker result")?.context("coordinator job failed")?)?;
                }
                event = async { server.as_mut().unwrap().events.recv().await }, if server.is_some() => {
                    self.peer(event.context("coordinator listener stopped")?)?;
                    if !self.pool.peers.is_empty() {
                        deadline = deadline.map(|end| end.min(Instant::now() + Duration::from_secs(2)));
                    }
                }
            }
        }
    }

    fn drain_idle(&mut self) {
        if self.config.max_retries != 0
            || self.pool.peers.is_empty()
            || self.artifacts.remaining() != self.pool.leases.len()
        {
            return;
        }
        self.pool.peers.retain(|worker, peer| {
            if self.pool.leases.keys().any(|key| key.worker_id == *worker) {
                return true;
            }
            self.scheduler.disconnect(worker);
            let _ = peer.drain("all remaining attempts are assigned");
            false
        });
    }

    fn preflight(&mut self) -> Result<()> {
        for id in self.scheduler.ready() {
            if self.pool.misses.contains(&id) || self.pool.checking.contains(&id) {
                continue;
            }
            self.scheduler
                .set_transfer_bytes(&id, self.artifacts.transfer_size(&id)?);
            if self.config.cache_enabled() && self.artifacts.needs_lookup(self.cache, &id)? {
                if self.pool.checking.len() >= self.config.max_parallelism {
                    continue;
                }
                let probe = self.artifacts.verification(&id)?;
                self.pool.checking.insert(id.clone());
                self.pool.jobs.spawn_blocking(move || {
                    let start = Instant::now();
                    let result = probe.lookup().map(|hit| hit.map(Box::new));
                    Job::Lookup(id, start, start.elapsed().as_millis() as u64, result)
                });
            } else {
                self.pool.misses.insert(id);
            }
        }
        Ok(())
    }

    fn dispatch(&mut self, lease: Lease) -> Result<()> {
        let key = lease.key.clone();
        self.journal.assigned(&lease, self.config.cache_enabled())?;
        let inputs = self.artifacts.inputs(&key.task_id)?;
        let assignment = Assignment {
            key: key.clone(),
            reservation: lease.reservation,
            lease_ms: lease.lease_ms,
            task: self.artifacts.plan.task(&key.task_id)?.clone(),
            inputs: inputs.manifest,
        };
        assignment.validate()?;
        self.pool.leases.insert(key.clone(), lease);
        if key.worker_id == "local" {
            ensure!(
                self.scheduler.started(&key, Instant::now()),
                "local lease expired before launch"
            );
            self.journal.event(&key, "started", json!({}))?;
            let cancelled = Arc::new(AtomicBool::new(false));
            self.pool.local.insert(key.clone(), cancelled.clone());
            self.pool.jobs.spawn_blocking(move || {
                let result = execute(&assignment, &inputs.blobs, &|| {
                    cancelled.load(Ordering::Acquire)
                });
                Job::Executed(key, result.map(|value| value.map(Box::new)))
            });
        } else {
            self.pool
                .peers
                .get(&key.worker_id)
                .context("worker disconnected before dispatch")?
                .assign(assignment, inputs.blobs)
                .context("failed to dispatch worker inputs")?;
        }
        Ok(())
    }

    fn revoke(&mut self, key: &AttemptKey, kind: &str) -> Result<()> {
        if let Some(cancelled) = self.pool.local.remove(key) {
            cancelled.store(true, Ordering::Release);
        }
        if let Some(peer) = self.pool.peers.get(&key.worker_id) {
            let _ = peer.cancel(key);
        }
        if let Some(reply) = self.pool.verifying.remove(key) {
            reply.send(verdict(Verdict::Stale));
            if key.worker_id == "local" {
                self.scheduler.stopped(key);
            }
        }
        if let Some(lease) = self.pool.leases.remove(key) {
            self.journal.event(key, kind, json!({}))?;
            self.journal.completed(&lease, None, Some(kind))?;
        }
        Ok(())
    }

    fn peer(&mut self, event: PeerEvent) -> Result<()> {
        match event {
            PeerEvent::Registered(register, peer) => {
                if self.scheduler.register(&register).is_err() {
                    let _ = peer.drain("worker registration rejected");
                    return Ok(());
                }
                self.journal
                    .joined(&register.worker_id, register.capacity)?;
                self.pool.peers.insert(register.worker_id, peer);
            }
            PeerEvent::Disconnected(id) => {
                self.scheduler.disconnect(&id);
                self.pool.peers.remove(&id);
                self.journal.left(&id)?;
            }
            PeerEvent::Started(key) => {
                if self.scheduler.started(&key, Instant::now()) {
                    self.journal.event(&key, "started", json!({}))?;
                }
            }
            PeerEvent::Heartbeat(heartbeat) => {
                if let Some(renew) = self.scheduler.heartbeat(&heartbeat, Instant::now()) {
                    if let Some(peer) = self.pool.peers.get(&renew.key.worker_id) {
                        let _ = peer.renew(&renew.key, renew.lease_ms);
                    }
                }
            }
            PeerEvent::Stopped(key) => {
                if self.scheduler.confirm_stopped(&key) {
                    self.journal.event(&key, "stopped", json!({}))?;
                }
            }
            PeerEvent::Complete(reply, blobs, sender) => self.submit(reply, blobs, Some(sender))?,
        }
        Ok(())
    }

    fn job(&mut self, job: Job) -> Result<()> {
        match job {
            Job::Lookup(id, start, elapsed, result) => {
                self.pool.checking.remove(&id);
                if let Err(error) = &result {
                    self.journal.retained(error);
                }
                if let Some(hit) =
                    result.with_context(|| format!("{id}: could not verify cached outputs"))?
                {
                    let candidate = self.artifacts.checked(&id, &hit)?;
                    self.journal.hit(
                        &id,
                        hit.source.context("missing cache source")?,
                        start,
                        &hit.pending.strong,
                    )?;
                    self.artifacts.accept(&id, *hit, candidate)?;
                    self.scheduler.hit(&id)?;
                } else {
                    self.journal.miss(&id, elapsed);
                    self.pool.misses.insert(id);
                }
            }
            Job::Executed(key, result) => {
                if let Err(error) = &result {
                    self.journal.retained(error);
                }
                let outcome = result.map_err(|error| {
                    let category = crate::ci_01_worker::failure_category(&error);
                    self.journal.worker_failure(&category);
                    error.context(format!(
                        "{}: local execution failed ({category}); check the guest and any retained view",
                        key.task_id,
                    ))
                })?;
                if self.scheduler.stopped(&key) {
                    return Ok(());
                }
                let (reply, blobs) = *outcome.context("unexpected local cancellation")?;
                ensure!(reply.key == key, "local worker returned a different lease");
                self.submit(reply, blobs, None)?;
            }
            Job::Verified(key, result) => {
                if let Err(error) = &result {
                    self.journal.retained(error);
                }
                if let Some(reply) = self.pool.verifying.remove(&key) {
                    self.decide(reply, result.map(|verified| Some(*verified)))?;
                }
            }
        }
        Ok(())
    }

    fn submit(
        &mut self,
        message: Completion,
        blobs: Blobs,
        sender: Option<oneshot::Sender<Decision>>,
    ) -> Result<()> {
        let key = &message.key;
        if let Some(decision) = self.scheduler.check(&message, Instant::now()) {
            if let Some(sender) = sender {
                let _ = sender.send(decision);
            } else {
                ensure!(
                    decision.verdict() == Verdict::Stale,
                    "invalid local completion"
                );
                self.scheduler.confirm_stopped(key);
            }
            return Ok(());
        }
        if let Some(active) = self.pool.verifying.get_mut(key) {
            if let Some(sender) = sender {
                if active.message == message {
                    active.waiters.push(sender);
                } else {
                    let _ = sender.send(verdict(Verdict::Rejected));
                }
            }
            return Ok(());
        }
        let key = key.clone();
        let reply = Reply {
            message,
            waiters: sender.into_iter().collect(),
        };
        if reply.message.error.is_some() {
            return self.decide(reply, Ok(None));
        }
        let verification = self.artifacts.verification(&key.task_id)?;
        let message = reply.message.clone();
        self.pool.verifying.insert(key.clone(), reply);
        self.pool.jobs.spawn_blocking(move || {
            Job::Verified(key, verification.verify(&message, blobs).map(Box::new))
        });
        Ok(())
    }

    fn decide(&mut self, reply: Reply, result: Result<Option<Verified>>) -> Result<()> {
        let outcome = self.record(&reply.message, result);
        match outcome {
            Ok(decision) => {
                if decision.verdict() == Verdict::Stale {
                    if reply.message.key.worker_id == "local" {
                        self.scheduler.confirm_stopped(&reply.message.key);
                    }
                    if reply.message.exit_code != 0 || reply.message.error.is_some() {
                        reply.send(decision);
                        bail!(
                            "failed attempt expired during verification; inspect before retrying"
                        );
                    }
                }
                reply.send(decision);
            }
            Err(error) => {
                reply.send(verdict(Verdict::Rejected));
                return Err(error);
            }
        }
        Ok(())
    }

    fn record(
        &mut self,
        message: &Completion,
        result: Result<Option<Verified>>,
    ) -> Result<Decision> {
        let key = &message.key;
        if let Some(decision) = self.scheduler.check(message, Instant::now()) {
            return Ok(decision);
        }
        let verified = result.with_context(|| {
            format!(
                "{}: invalid or incomplete staged output; check worker inputs and observation",
                key.task_id
            )
        })?;
        let safe = verified
            .as_ref()
            .is_some_and(|value| value.stage.outputs.changes.is_empty());
        let success = message.exit_code == 0 && verified.is_some();
        let accepted = if success {
            let value = verified.context("missing result")?;
            let candidate = self.artifacts.checked(&key.task_id, &value)?;
            Some((value, candidate))
        } else {
            None
        };
        let decision = self
            .scheduler
            .complete_verified(message, Instant::now(), safe);
        if decision.verdict() != Verdict::Accepted {
            return Ok(decision);
        }
        let lease = self.pool.leases.remove(key).context("missing live lease")?;
        self.pool.local.remove(key);
        if let Some(peer) = self.pool.peers.get(&key.worker_id) {
            peer.revoke(key);
        }
        if let Some((value, candidate)) = accepted {
            self.artifacts.accept(&key.task_id, value, candidate)?;
            self.pool.misses.remove(&key.task_id);
        }
        let reason = if message.resource_failure {
            Some("resource limit")
        } else if message.error.is_some() {
            Some("worker transfer or execution failure")
        } else if !success {
            Some("command failed")
        } else {
            None
        };
        self.journal.completed(&lease, Some(message), reason)?;
        if !success && self.scheduler.failure().is_none() {
            self.journal.event(key, "retry", json!({"reason":reason}))?;
        }
        Ok(decision)
    }
}
