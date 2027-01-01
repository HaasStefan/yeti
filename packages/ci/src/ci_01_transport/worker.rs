use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinSet, spawn_blocking};
use tokio::time::{sleep_until, timeout};
use tokio_stream::wrappers::ReceiverStream;
use tonic::Streaming;
use tonic::transport::Channel;
use yeti_task::task_05_cache::Blobs;

use super::blobs::{Budget, TIMEOUT};
use super::{Tls, read_blob, write_blob};
use crate::ci_01_contract::Assignment;
use crate::ci_01_worker;
use crate::wire::control::Command;
use crate::wire::coordinator_client::CoordinatorClient;
use crate::wire::worker_event::Event;
use crate::wire::{
    AttemptKey, BlobRef, BlobRequest, Capacity, Completion, Control, Diagnostic, Heartbeat,
    Register, Reservation, RunKey, Verdict, WorkerEvent,
};

type Lease = watch::Receiver<Option<Instant>>;
const STOP_GRACE: Duration = Duration::from_secs(10);

fn cancelled(lease: &Lease) -> bool {
    lease.has_changed().is_err() || lease.borrow().is_none_or(|until| Instant::now() >= until)
}

async fn cancellation(mut lease: Lease) {
    while !cancelled(&lease) {
        let deadline = *lease.borrow_and_update();
        let Some(until) = deadline else { break };
        tokio::select! {
            _ = sleep_until(until.into()) => {}
            _ = lease.changed() => {}
        }
    }
}

fn request(key: &AttemptKey, blob: BlobRef) -> BlobRequest {
    BlobRequest {
        scope: key.run.scope.clone(),
        key: Some(key.clone()),
        blob,
    }
}

async fn fetch(channel: &Channel, assignment: &Assignment) -> Result<Blobs> {
    let mut inputs = Blobs::new();
    let mut budget = Budget::default();
    for blob in assignment
        .inputs
        .changes
        .iter()
        .filter_map(|item| item.blob.as_ref())
    {
        if let Some(bytes) = inputs.get(&blob.sha256) {
            ensure!(bytes.len() as u64 == blob.size, "inconsistent input size");
        } else {
            budget.add(blob.size)?;
            let bytes = read_blob(channel.clone(), request(&assignment.key, blob.clone())).await?;
            inputs.insert(blob.sha256.clone(), bytes);
        }
    }
    Ok(inputs)
}

async fn stage(channel: Channel, key: &AttemptKey, blobs: Blobs) -> Result<()> {
    let mut budget = Budget::default();
    for (sha256, bytes) in blobs {
        let size = bytes.len() as u64;
        budget.add(size)?;
        write_blob(
            channel.clone(),
            request(key, BlobRef { sha256, size }),
            bytes,
        )
        .await?;
    }
    Ok(())
}

fn failed_transfer(completion: Completion, error: anyhow::Error) -> Completion {
    Completion {
        stage: None,
        error: Some(Diagnostic {
            code: "ci_transfer".into(),
            message: match error.downcast_ref::<tonic::Status>() {
                Some(status) => format!("Blob transfer failed: {}", status.code()),
                None => "Cannot transfer or verify a CI blob.".into(),
            },
            action: "Check CI connectivity and the blob limits, then retry the run.".into(),
        }),
        ..completion
    }
}

async fn execute(
    channel: Channel,
    assignment: Assignment,
    mut lease: Lease,
) -> Result<Option<Completion>> {
    let key = assignment.key.clone();
    let inputs = tokio::select! {
        biased;
        _ = cancellation(lease.clone()) => return Ok(None),
        result = async {
            lease.changed().await?;
            fetch(&channel, &assignment).await
        } => match result {
            Ok(inputs) => inputs,
            Err(error) => {
                let failure = Completion { key, exit_code: 1, ..Default::default() };
                return Ok(Some(failed_transfer(failure, error)));
            }
        }
    };
    let signal = lease.clone();
    let result = spawn_blocking(move || {
        if cancelled(&signal) {
            return Ok(None);
        }
        ci_01_worker::execute(&assignment, &inputs, &|| cancelled(&signal))
    })
    .await?;
    let (completion, blobs) = match result {
        Ok(Some(outputs)) => outputs,
        Ok(None) => return Ok(None),
        Err(error) if ci_01_worker::confirmed_stopped(&error) => {
            return Ok(Some(Completion {
                key,
                exit_code: 1,
                error: Some(Diagnostic {
                    code: "ci_execution".into(),
                    message: ci_01_worker::failure_category(&error),
                    action: error
                        .downcast_ref::<ci_01_worker::RetainedView>()
                        .map_or_else(
                            || "Check the worker guest and private view before retrying.".into(),
                            ToString::to_string,
                        ),
                }),
                ..Default::default()
            }));
        }
        Err(error) => return Err(error),
    };
    ensure!(completion.key == key, "executor returned wrong lease");
    completion.validate()?;
    tokio::select! {
        biased;
        _ = cancellation(lease) => Ok(None),
        result = stage(channel, &key, blobs) => match result {
            Ok(()) => Ok(Some(completion)),
            Err(error) => Ok(Some(failed_transfer(completion, error))),
        }
    }
}

struct Active {
    started: Instant,
    heartbeat: Instant,
    period: Duration,
    signal: watch::Sender<Option<Instant>>,
    reservation: Option<Reservation>,
    stop_by: Option<Instant>,
}

impl Active {
    fn stop(&mut self) -> Instant {
        self.signal.send_replace(None);
        *self.stop_by.get_or_insert(Instant::now() + STOP_GRACE)
    }

    fn renew(&mut self, ms: u64) -> Result<()> {
        let now = Instant::now();
        if self.signal.borrow().is_some_and(|deadline| now < deadline) {
            self.signal.send_replace(Some(until(now, ms)?));
            self.period = Duration::from_millis((ms / 3).max(1));
            self.heartbeat = now + self.period;
        }
        Ok(())
    }
}

fn until(now: Instant, ms: u64) -> Result<Instant> {
    ensure!(ms > 0, "missing lease duration");
    now.checked_add(Duration::from_millis(ms))
        .context("invalid lease duration")
}

struct Worker {
    channel: Channel,
    register: Register,
    events: mpsc::Sender<WorkerEvent>,
    run: Option<RunKey>,
    active: BTreeMap<AttemptKey, Active>,
    jobs: JoinSet<Result<(AttemptKey, Option<Completion>)>>,
    decisions: JoinSet<Result<(AttemptKey, Verdict)>>,
}

impl Worker {
    fn send(&self, event: Event) -> Result<()> {
        self.events
            .try_send(WorkerEvent { event: Some(event) })
            .map_err(|_| anyhow::anyhow!("worker event queue unavailable"))
    }

    fn free(&self) -> Capacity {
        let mut free = self.register.capacity;
        for reservation in self.active.values().filter_map(|active| active.reservation) {
            free.cpu -= reservation.cpu;
            free.memory_mib -= reservation.memory_mib;
            free.slots -= 1;
        }
        free
    }

    fn assign(&mut self, assignment: Assignment) -> Result<()> {
        let key = assignment.key.clone();
        ensure!(
            key.worker_id == self.register.worker_id
                && key.run.scope == self.register.scope
                && key.run.snapshot == self.register.snapshot
                && self.run.get_or_insert_with(|| key.run.clone()) == &key.run,
            "unexpected worker, scope, snapshot or run"
        );
        let free = self.free();
        ensure!(!self.active.contains_key(&key), "duplicate attempt");
        ensure!(
            free.slots > 0
                && free.cpu >= assignment.reservation.cpu
                && free.memory_mib >= assignment.reservation.memory_mib,
            "assignment exceeds available resources"
        );
        let now = Instant::now();
        let (signal, lease) = watch::channel(Some(until(now, assignment.lease_ms)?));
        self.send(Event::Started(key.clone()))?;
        self.active.insert(
            key.clone(),
            Active {
                started: now,
                heartbeat: now,
                period: Duration::from_millis((assignment.lease_ms / 3).max(1)),
                signal,
                reservation: Some(assignment.reservation),
                stop_by: None,
            },
        );
        let channel = self.channel.clone();
        self.jobs
            .spawn(async move { Ok((key, execute(channel, assignment, lease).await?)) });
        Ok(())
    }

    fn heartbeat(&mut self) -> Result<Instant> {
        let now = Instant::now();
        let mut wake = now + TIMEOUT;
        let mut free = self.free();
        if cfg!(target_os = "linux") && self.active.values().any(|a| a.heartbeat <= now) {
            let current = crate::ci_01_schedule::guest_capacity(free.slots)?;
            free.cpu = free.cpu.min(current.cpu);
            free.memory_mib = free.memory_mib.min(current.memory_mib);
            free.slots = current.slots;
        }
        for (key, active) in &mut self.active {
            let deadline = *active.signal.borrow();
            let Some(deadline) = deadline.filter(|until| now < *until) else {
                let stop_by = active.stop();
                ensure!(
                    now < stop_by,
                    "worker stop unconfirmed for {}",
                    key.lease_id
                );
                wake = wake.min(stop_by);
                continue;
            };
            if active.heartbeat <= now {
                let beat = Heartbeat {
                    key: key.clone(),
                    free,
                    elapsed_ms: now.duration_since(active.started).as_millis() as u64,
                };
                self.events
                    .try_send(WorkerEvent {
                        event: Some(Event::Heartbeat(beat)),
                    })
                    .map_err(|_| anyhow::anyhow!("heartbeat queue unavailable"))?;
                active.heartbeat = now + active.period;
            }
            wake = wake.min(active.heartbeat).min(deadline);
        }
        Ok(wake)
    }

    fn finish(&mut self, key: AttemptKey, result: Option<Completion>) -> Result<()> {
        let active = self.active.get_mut(&key).context("unknown attempt")?;
        let live = active
            .signal
            .borrow()
            .is_some_and(|end| Instant::now() < end);
        let Some(completion) = result.filter(|_| live) else {
            self.active.remove(&key);
            return self.send(Event::Stopped(key));
        };
        active.reservation = None;
        let lease = active.signal.subscribe();
        let mut client = CoordinatorClient::new(self.channel.clone());
        self.decisions.spawn(async move {
            let verdict = tokio::select! {
                reply = client.complete(completion) => reply?.into_inner().verdict(),
                _ = cancellation(lease) => Verdict::Stale,
            };
            Ok((key, verdict))
        });
        Ok(())
    }

    async fn drive(&mut self, mut stream: Streaming<Control>) -> Result<()> {
        let mut draining = false;
        loop {
            if draining && self.active.is_empty() && self.decisions.is_empty() {
                return Ok(());
            }
            let wake = self.heartbeat()?;
            tokio::select! {
                _ = sleep_until(wake.into()) => {}
                Some(job) = self.jobs.join_next() => {
                    let (key, result) = job??;
                    self.finish(key, result)?;
                }
                Some(decision) = self.decisions.join_next() => {
                    let (key, verdict) = decision??;
                    self.active.remove(&key);
                    match verdict {
                        Verdict::Accepted | Verdict::Duplicate => {}
                        Verdict::Stale => self.send(Event::Stopped(key))?,
                        Verdict::Rejected => bail!("orchestrator rejected completion for {}", key.task_id),
                    }
                }
                message = stream.message(), if !draining || !self.jobs.is_empty() => {
                    let control = message?.context("orchestrator disconnected")?;
                    match control.command.context("missing control")? {
                        Command::Assign(assignment) => {
                            ensure!(!draining, "assignment after drain");
                            self.assign(assignment.try_into()?)?;
                        }
                        Command::Renew(renewal) => {
                            if let Some(active) = self.active.get_mut(&renewal.key) {
                                active.renew(renewal.lease_ms)?;
                            }
                        }
                        Command::Cancel(key) => {
                            if let Some(active) = self.active.get_mut(&key) {
                                active.stop();
                            }
                        }
                        Command::Drain(_) => draining = true,
                    }
                }
            }
        }
    }
}

pub async fn worker(uri: &str, tls: Tls, register: Register) -> Result<()> {
    register.capabilities()?;
    let channel = tls.connect(uri).await?;
    let (events, receiver) = mpsc::channel(64);
    let mut worker = Worker {
        channel: channel.clone(),
        register: register.clone(),
        events,
        run: None,
        active: BTreeMap::new(),
        jobs: JoinSet::new(),
        decisions: JoinSet::new(),
    };
    worker.send(Event::Register(register))?;
    let mut client = CoordinatorClient::new(channel);
    let stream = timeout(TIMEOUT, client.work(ReceiverStream::new(receiver)))
        .await??
        .into_inner();
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let mut result = tokio::select! {
        result = worker.drive(stream) => result,
        _ = terminate.recv() => Err(anyhow::anyhow!("worker terminated")),
        _ = tokio::signal::ctrl_c() => Err(anyhow::anyhow!("worker interrupted")),
    };
    worker.active.clear();
    let cleanup = async {
        while let Some(job) = worker.jobs.join_next().await {
            if let Ok(Err(error)) = job {
                result = Err(error);
            }
        }
    };
    timeout(STOP_GRACE, cleanup)
        .await
        .context("worker stop unconfirmed after cancellation")?;
    result
}
