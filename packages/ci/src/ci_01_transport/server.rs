use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use prost::Message;
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::{ReceiverStream, TcpListenerStream};
use tonic::{Request, Response, Status, Streaming};
use yeti_task::task_05_cache::Blobs;

use super::blobs::{Budget, TIMEOUT};
use super::{Allowlist, BlobStream, Identity, Tls, blob_stream, receive_blob};
use crate::ci_01_contract::{Assignment, GuestIdentity};
use crate::wire::blobs_server::{self, BlobsServer};
use crate::wire::control::Command;
use crate::wire::coordinator_server::{Coordinator, CoordinatorServer};
use crate::wire::worker_event::Event;
use crate::wire::{
    AttemptKey, BlobChunk, BlobRef, BlobRequest, Completion, Control, Decision, Heartbeat,
    Register, Renewal, RunKey, WorkerEvent,
};

pub enum PeerEvent {
    Registered(Register, Peer),
    Started(AttemptKey),
    Heartbeat(Heartbeat),
    Stopped(AttemptKey),
    Disconnected(String),
    Complete(Completion, Blobs, oneshot::Sender<Decision>),
}

pub struct Server {
    pub addr: SocketAddr,
    pub events: mpsc::Receiver<PeerEvent>,
    stop: oneshot::Sender<()>,
    task: JoinHandle<Result<(), tonic::transport::Error>>,
}

impl Server {
    pub async fn shutdown(mut self) -> Result<()> {
        self.events.close();
        drop(self.events);
        let _ = self.stop.send(());
        match timeout(Duration::from_secs(3), &mut self.task).await {
            Ok(result) => result??,
            Err(_) => self.task.abort(),
        }
        Ok(())
    }
}

pub async fn listen(
    addr: SocketAddr,
    tls: Tls,
    allowlist: Allowlist,
    run: RunKey,
    guest: GuestIdentity,
) -> Result<Server> {
    run.validate()?;
    guest.validate()?;
    let listener = TcpListener::bind(addr).await?;
    let addr = listener.local_addr()?;
    let (tx, events) = mpsc::channel(64);
    let service = Arc::new(Service {
        run,
        guest,
        allowlist,
        events: tx,
        peers: Arc::default(),
        transfers: Arc::new(Semaphore::new(4)),
    });
    let router = tonic::transport::Server::builder()
        .tls_config(tls.server())?
        .max_concurrent_streams(64)
        .add_service(CoordinatorServer::from_arc(service.clone()))
        .add_service(BlobsServer::from_arc(service));
    let (stop, stopped) = oneshot::channel();
    let task = tokio::spawn(router.serve_with_incoming_shutdown(
        TcpListenerStream::new(listener),
        async move {
            let _ = stopped.await;
        },
    ));
    Ok(Server {
        addr,
        events,
        stop,
        task,
    })
}

struct Attempt {
    deadline: Instant,
    inputs: Blobs,
    budget: Budget,
    staged: Blobs,
}

#[derive(Clone)]
pub struct Peer {
    id: String,
    run: Arc<RunKey>,
    controls: mpsc::WeakSender<Result<Control, Status>>,
    attempts: Arc<Mutex<BTreeMap<AttemptKey, Attempt>>>,
}

fn deadline(lease_ms: u64) -> Result<Instant> {
    ensure!(lease_ms > 0, "missing lease");
    Instant::now()
        .checked_add(Duration::from_millis(lease_ms))
        .context("lease duration out of range")
}

impl Peer {
    fn send(&self, command: Command) -> Result<()> {
        self.controls
            .upgrade()
            .context("worker disconnected")?
            .try_send(Ok(Control {
                command: Some(command),
            }))
            .map_err(|_| anyhow::anyhow!("worker control queue unavailable"))
    }

    pub fn assign(&self, assignment: Assignment, mut inputs: Blobs) -> Result<()> {
        let key = assignment.key.clone();
        ensure!(
            key.worker_id == self.id && key.run == *self.run,
            "wrong worker or run"
        );
        let mut allowed = Blobs::new();
        let mut budget = Budget::default();
        for blob in assignment
            .inputs
            .changes
            .iter()
            .filter_map(|change| change.blob.as_ref())
        {
            if let Some(bytes) = inputs.remove(&blob.sha256) {
                budget.add(blob.size)?;
                blob.verify(&bytes)?;
                allowed.insert(blob.sha256.clone(), bytes);
            } else {
                ensure!(
                    allowed
                        .get(&blob.sha256)
                        .is_some_and(|bytes| bytes.len() as u64 == blob.size),
                    "missing assigned input"
                );
            }
        }
        let lease_ms = assignment.lease_ms;
        let control = Control {
            command: Some(Command::Assign(assignment.try_into()?)),
        };
        ensure!(
            control.encoded_len() <= 4 * 1024 * 1024,
            "assignment exceeds 4 MiB"
        );
        let mut attempts = self.attempts.lock().unwrap();
        ensure!(!attempts.contains_key(&key), "duplicate assignment");
        let controls = self.controls.upgrade().context("worker disconnected")?;
        let permit = controls
            .try_reserve()
            .context("worker control queue unavailable")?;
        attempts.insert(
            key,
            Attempt {
                deadline: deadline(lease_ms)?,
                inputs: allowed,
                budget: Budget::default(),
                staged: Blobs::new(),
            },
        );
        permit.send(Ok(control));
        Ok(())
    }

    pub fn renew(&self, key: &AttemptKey, lease_ms: u64) -> Result<()> {
        let mut attempts = self.attempts.lock().unwrap();
        let attempt = attempts.get_mut(key).context("unknown lease")?;
        ensure!(Instant::now() < attempt.deadline, "expired lease");
        let until = deadline(lease_ms)?;
        self.send(Command::Renew(Renewal {
            key: key.clone(),
            lease_ms,
        }))?;
        attempt.deadline = until;
        Ok(())
    }

    pub fn revoke(&self, key: &AttemptKey) {
        self.attempts.lock().unwrap().remove(key);
    }

    pub fn cancel(&self, key: &AttemptKey) -> Result<()> {
        self.revoke(key);
        self.send(Command::Cancel(key.clone()))
    }

    pub fn drain(&self, reason: &str) -> Result<()> {
        self.send(Command::Drain(reason.into()))
    }

    fn live<T>(
        &self,
        key: &AttemptKey,
        access: impl FnOnce(&mut Attempt) -> Result<T, Status>,
    ) -> Result<T, Status> {
        let mut attempts = self.attempts.lock().unwrap();
        let attempt = attempts
            .get_mut(key)
            .filter(|attempt| Instant::now() < attempt.deadline)
            .ok_or_else(|| Status::permission_denied("no live assignment"))?;
        access(attempt)
    }
}

struct Service {
    run: RunKey,
    guest: GuestIdentity,
    allowlist: Allowlist,
    events: mpsc::Sender<PeerEvent>,
    peers: Arc<Mutex<BTreeMap<String, Peer>>>,
    transfers: Arc<Semaphore>,
}

fn invalid(error: anyhow::Error) -> Status {
    Status::invalid_argument(error.to_string())
}

fn closed() -> Status {
    Status::unavailable("orchestrator closed")
}

impl Service {
    fn authorize(&self, identity: &Identity, key: &AttemptKey) -> Result<(), Status> {
        key.validate().map_err(invalid)?;
        identity.authorize(&key.run.scope, Some(&key.worker_id))?;
        if key.run != self.run {
            return Err(Status::permission_denied("wrong CI run"));
        }
        Ok(())
    }

    fn blob_peer(
        &self,
        identity: &Identity,
        request: &BlobRequest,
    ) -> Result<(Peer, AttemptKey), Status> {
        request.validate().map_err(invalid)?;
        let key = request
            .key
            .as_ref()
            .ok_or_else(|| Status::permission_denied("worker key required"))?;
        self.authorize(identity, key)?;
        let peer = self
            .peers
            .lock()
            .unwrap()
            .get(&key.worker_id)
            .cloned()
            .ok_or_else(|| Status::permission_denied("worker not registered"))?;
        peer.live(key, |_| Ok(()))?;
        Ok((peer, key.clone()))
    }
}

async fn forward(
    peer: &Peer,
    mut stream: Streaming<WorkerEvent>,
    events: &mpsc::Sender<PeerEvent>,
) -> Result<(), Status> {
    while let Some(message) = stream.message().await? {
        let (key, event) = match message.event {
            Some(Event::Started(key)) => (key.clone(), PeerEvent::Started(key)),
            Some(Event::Heartbeat(beat)) => (beat.key.clone(), PeerEvent::Heartbeat(beat)),
            Some(Event::Stopped(key)) => (key.clone(), PeerEvent::Stopped(key)),
            _ => return Err(Status::invalid_argument("expected attempt event")),
        };
        key.validate().map_err(invalid)?;
        if key.run != *peer.run || key.worker_id != peer.id {
            return Err(Status::permission_denied("wrong worker or run"));
        }
        events.send(event).await.map_err(|_| closed())?;
    }
    Ok(())
}

#[tonic::async_trait]
impl Coordinator for Service {
    type WorkStream = ReceiverStream<Result<Control, Status>>;

    async fn work(
        &self,
        request: Request<Streaming<WorkerEvent>>,
    ) -> Result<Response<Self::WorkStream>, Status> {
        let identity = self.allowlist.identity(&request)?;
        let mut stream = request.into_inner();
        let first = timeout(TIMEOUT, stream.message())
            .await
            .map_err(|_| Status::deadline_exceeded("registration timeout"))??;
        let Some(Event::Register(register)) = first.and_then(|message| message.event) else {
            return Err(Status::invalid_argument("register first"));
        };
        identity.authorize(&register.scope, Some(&register.worker_id))?;
        let caps = register.capabilities().map_err(invalid)?;
        if register.scope != self.run.scope
            || register.snapshot != self.run.snapshot
            || caps.guest != self.guest
        {
            return Err(Status::failed_precondition(
                "wrong repository, snapshot or guest",
            ));
        }
        let (controls, commands) = mpsc::channel(32);
        let peer = Peer {
            id: register.worker_id.clone(),
            run: Arc::new(self.run.clone()),
            controls: controls.downgrade(),
            attempts: Arc::default(),
        };
        let permit = self.events.reserve().await.map_err(|_| closed())?;
        {
            let mut peers = self.peers.lock().unwrap();
            if peers.contains_key(&peer.id) {
                return Err(Status::already_exists("worker already registered"));
            }
            peers.insert(peer.id.clone(), peer.clone());
        }
        permit.send(PeerEvent::Registered(register, peer.clone()));
        let events = self.events.clone();
        let peers = self.peers.clone();
        tokio::spawn(async move {
            tokio::select! {
                result = forward(&peer, stream, &events) => {
                    if let Err(error) = result {
                        let _ = controls.try_send(Err(error));
                    }
                }
                _ = controls.closed() => {}
                _ = events.closed() => {}
            }
            drop(controls);
            peer.attempts.lock().unwrap().clear();
            if let Ok(permit) = events.reserve().await {
                let mut peers = peers.lock().unwrap();
                peers.remove(&peer.id);
                permit.send(PeerEvent::Disconnected(peer.id));
            }
        });
        Ok(Response::new(ReceiverStream::new(commands)))
    }

    async fn complete(&self, request: Request<Completion>) -> Result<Response<Decision>, Status> {
        let identity = self.allowlist.identity(&request)?;
        let completion = request.into_inner();
        completion.validate().map_err(invalid)?;
        let key = &completion.key;
        self.authorize(&identity, key)?;
        let permit = self.events.reserve().await.map_err(|_| closed())?;
        let (reply, response) = oneshot::channel();
        {
            let peers = self.peers.lock().unwrap();
            let staged = peers
                .get(&key.worker_id)
                .and_then(|peer| {
                    peer.live(key, |attempt| Ok(std::mem::take(&mut attempt.staged)))
                        .ok()
                })
                .unwrap_or_default();
            permit.send(PeerEvent::Complete(completion, staged, reply));
        }
        Ok(Response::new(response.await.map_err(|_| closed())?))
    }
}

#[tonic::async_trait]
impl blobs_server::Blobs for Service {
    type ReadBlobStream = BlobStream;

    async fn read_blob(
        &self,
        request: Request<BlobRequest>,
    ) -> Result<Response<BlobStream>, Status> {
        let identity = self.allowlist.identity(&request)?;
        let request = request.into_inner();
        let (peer, key) = self.blob_peer(&identity, &request)?;
        let permit = self
            .transfers
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| closed())?;
        let bytes = peer.live(&key, |attempt| {
            attempt
                .inputs
                .get(&request.blob.sha256)
                .cloned()
                .ok_or_else(|| Status::permission_denied("unassigned input"))
        })?;
        let stream = blob_stream(request, bytes)?.map(move |chunk| {
            let _permit = &permit;
            peer.live(&key, |_| chunk)
        });
        Ok(Response::new(Box::pin(stream)))
    }

    async fn write_blob(
        &self,
        request: Request<Streaming<BlobChunk>>,
    ) -> Result<Response<BlobRef>, Status> {
        let identity = self.allowlist.identity(&request)?;
        let mut stream = request.into_inner();
        timeout(TIMEOUT, async {
            let first = stream
                .message()
                .await?
                .ok_or_else(|| Status::invalid_argument("missing blob"))?;
            let (peer, key) = self.blob_peer(&identity, &first.request)?;
            let blob = first.request.blob.clone();
            let _permit = self.transfers.acquire().await.map_err(|_| closed())?;
            let bytes = receive_blob(first, &mut stream).await?;
            peer.live(&key, |attempt| {
                if !attempt.staged.contains_key(&blob.sha256) {
                    attempt.budget.add(blob.size)?;
                    attempt.staged.insert(blob.sha256.clone(), bytes);
                }
                Ok(())
            })?;
            Ok(Response::new(blob))
        })
        .await
        .map_err(|_| Status::deadline_exceeded("upload timeout"))?
    }
}
