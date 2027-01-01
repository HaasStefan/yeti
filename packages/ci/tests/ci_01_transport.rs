use std::time::Duration;

use rcgen::{BasicConstraints, Certificate, CertificateParams, IsCa, KeyPair};
use serde_json::json;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::Channel;
use tonic::{Code, Streaming};
use yeti_ci::ci_01_contract::*;
use yeti_ci::ci_01_transport::*;
use yeti_ci::wire::blobs_client::BlobsClient;
use yeti_ci::wire::control::Command;
use yeti_ci::wire::coordinator_client::CoordinatorClient;
use yeti_ci::wire::worker_event::Event;
use yeti_ci::wire::{Control, Register, WorkerEvent};
use yeti_task::task_05_cache::Blobs;

fn certificate(ca: &Certificate, authority: &KeyPair) -> (Tls, String) {
    let key = KeyPair::generate().unwrap();
    let leaf = CertificateParams::new(vec!["127.0.0.1".into()])
        .unwrap()
        .signed_by(&key, ca, authority)
        .unwrap();
    (
        Tls::new(
            ca.pem().into_bytes(),
            leaf.pem().into_bytes(),
            key.serialize_pem().into_bytes(),
        ),
        BlobRef::new(leaf.der()).sha256,
    )
}

struct Fixture {
    server: Server,
    uri: String,
    client: Tls,
    other: Tls,
    register: Register,
    run: RunKey,
}

impl Fixture {
    async fn start() -> Self {
        let authority = KeyPair::generate().unwrap();
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca = params.self_signed(&authority).unwrap();
        let (tls, _) = certificate(&ca, &authority);
        let (client, hash) = certificate(&ca, &authority);
        let (other, _) = certificate(&ca, &authority);
        let grants = json!([{
            "repo":"demo","project":"web","role":"worker","workerId":"vm-1","sha256":hash
        }]);
        let allowlist = Allowlist::parse(grants.to_string().as_bytes()).unwrap();
        let run = RunKey {
            scope: Scope {
                repo: "demo".into(),
                project: "web".into(),
            },
            snapshot: Snapshot {
                commit: "a".repeat(40),
                tree: "b".repeat(40),
            },
            run_id: "run-1".into(),
            graph_digest: "c".repeat(64),
        };
        let caps = WorkerCaps {
            worker_id: "vm-1".into(),
            guest: GuestIdentity {
                image: "a".repeat(64),
                tools: "b".repeat(64),
                fspy: "c".repeat(64),
                kernel: "6.18.0".into(),
                arch: "x86_64".into(),
                workspace: "/workspace".into(),
            },
            capacity: Capacity {
                cpu: 1,
                memory_mib: 512,
                slots: 1,
            },
        };
        let register = caps
            .register(run.scope.clone(), run.snapshot.clone())
            .unwrap();
        let server = listen(
            "127.0.0.1:0".parse().unwrap(),
            tls,
            allowlist,
            run.clone(),
            caps.guest,
        )
        .await
        .unwrap();
        Self {
            uri: format!("https://{}", server.addr),
            server,
            client,
            other,
            register,
            run,
        }
    }

    fn assignment(&self, lease: &str, lease_ms: u64) -> Assignment {
        Assignment {
            key: AttemptKey {
                run: self.run.clone(),
                task_id: "web:test".into(),
                worker_id: self.register.worker_id.clone(),
                attempt: 1,
                lease_id: lease.into(),
            },
            task: serde_json::from_value(json!({
                "id":"web:test","name":"Test","command":["not-executed"]
            }))
            .unwrap(),
            reservation: Reservation {
                cpu: 1,
                memory_mib: 512,
            },
            inputs: Manifest::default(),
            lease_ms,
        }
    }

    async fn event(&mut self) -> PeerEvent {
        timeout(Duration::from_secs(5), self.server.events.recv())
            .await
            .unwrap()
            .unwrap()
    }

    async fn peer(&mut self) -> Peer {
        let PeerEvent::Registered(register, peer) = self.event().await else {
            panic!("expected registration");
        };
        assert_eq!(register, self.register);
        peer
    }
}

async fn work(
    channel: Channel,
    event: Event,
) -> Result<(mpsc::Sender<WorkerEvent>, Streaming<Control>), Code> {
    let (tx, rx) = mpsc::channel(4);
    tx.send(WorkerEvent { event: Some(event) }).await.unwrap();
    let response = CoordinatorClient::new(channel)
        .work(ReceiverStream::new(rx))
        .await
        .map_err(|error| error.code())?;
    Ok((tx, response.into_inner()))
}

#[test]
fn ci_01_identity_rejects_ambiguous_worker_grants() {
    let worker = json!({
        "repo":"demo","project":"web","role":"worker","workerId":"vm-1","sha256":"a".repeat(64)
    });
    let mut second = worker.clone();
    second["sha256"] = json!("b".repeat(64));
    let grants = |other| Allowlist::parse(json!([worker, other]).to_string().as_bytes());
    assert!(grants(second.clone()).is_err());
    second["project"] = json!("another");
    assert!(grants(second.clone()).is_ok());
    second["project"] = json!("web");
    second["sha256"] = worker["sha256"].clone();
    second["workerId"] = json!("vm-2");
    assert!(grants(second).is_err());
    let orchestrator = |digest| {
        json!({
            "repo":"demo","project":"web","role":"orchestrator","sha256":digest
        })
    };
    assert!(grants(orchestrator("a".repeat(64))).is_err());
    let valid = json!([
        worker,
        orchestrator("b".repeat(64)),
        orchestrator("c".repeat(64))
    ]);
    assert!(Allowlist::parse(valid.to_string().as_bytes()).is_ok());
}

#[tokio::test]
async fn ci_01_identity_binds_guest_scope_and_certificate() {
    let mut fixture = Fixture::start().await;
    let channel = fixture.client.connect(&fixture.uri).await.unwrap();
    let other = fixture.other.connect(&fixture.uri).await.unwrap();
    assert!(
        fixture
            .client
            .connect(&fixture.uri.replace("https:", "http:"))
            .await
            .is_err()
    );
    assert!(
        fixture
            .client
            .connect(&fixture.uri.replace("127.0.0.1", "localhost"))
            .await
            .is_err()
    );
    let registration = fixture.register.clone();
    let mut wrong_worker = registration.clone();
    wrong_worker.worker_id = "vm-2".into();
    let mut wrong_scope = registration.clone();
    wrong_scope.scope.project = "other".into();
    let mut wrong_guest = registration.clone();
    let mut guest = registration.capabilities().unwrap().guest;
    guest.tools = "f".repeat(64);
    wrong_guest.guest_json = serde_json::to_vec(&guest).unwrap();
    let mut wrong_commit = registration.clone();
    wrong_commit.snapshot.commit = "d".repeat(40);
    for (client, register, code) in [
        (other, registration.clone(), Code::PermissionDenied),
        (channel.clone(), wrong_worker, Code::PermissionDenied),
        (channel.clone(), wrong_scope, Code::PermissionDenied),
        (channel.clone(), wrong_guest, Code::FailedPrecondition),
        (channel.clone(), wrong_commit, Code::FailedPrecondition),
    ] {
        assert_eq!(
            work(client, Event::Register(register)).await.unwrap_err(),
            code
        );
    }
    let key = fixture.assignment("lease", 1000).key;
    assert_eq!(
        work(channel.clone(), Event::Started(key.clone()))
            .await
            .unwrap_err(),
        Code::InvalidArgument
    );
    let (events, mut controls) = work(channel.clone(), Event::Register(registration.clone()))
        .await
        .unwrap();
    let _peer = fixture.peer().await;
    assert_eq!(
        work(channel, Event::Register(registration))
            .await
            .unwrap_err(),
        Code::AlreadyExists
    );
    let mut wrong_key = key;
    wrong_key.worker_id = "another-worker".into();
    events
        .send(WorkerEvent {
            event: Some(Event::Started(wrong_key)),
        })
        .await
        .unwrap();
    assert_eq!(
        controls.message().await.unwrap_err().code(),
        Code::PermissionDenied
    );
    assert!(matches!(fixture.event().await, PeerEvent::Disconnected(id) if id == "vm-1"));
    fixture.server.shutdown().await.unwrap();
}

fn blob(key: &AttemptKey, bytes: &[u8]) -> BlobRequest {
    BlobRequest {
        scope: key.run.scope.clone(),
        key: Some(key.clone()),
        blob: BlobRef::new(bytes),
    }
}

async fn adjudicate(
    fixture: &mut Fixture,
    channel: Channel,
    completion: Completion,
    blobs: Blobs,
    verdict: Verdict,
) {
    let mut coordinator = CoordinatorClient::new(channel);
    let rpc = coordinator.complete(completion.clone());
    let decide = async {
        let PeerEvent::Complete(received, staged, reply) = fixture.event().await else {
            panic!("expected completion");
        };
        assert_eq!(received, completion);
        assert_eq!(staged, blobs);
        reply
            .send(Decision {
                verdict: verdict.into(),
                error: None,
            })
            .unwrap();
    };
    let (response, ()) = tokio::join!(rpc, decide);
    assert_eq!(response.unwrap().into_inner().verdict(), verdict);
}

#[tokio::test]
async fn ci_01_transfer_scopes_staging_and_rejects_partial_blobs() {
    let mut fixture = Fixture::start().await;
    let channel = fixture.client.connect(&fixture.uri).await.unwrap();
    let (events, mut controls) = work(channel.clone(), Event::Register(fixture.register.clone()))
        .await
        .unwrap();
    let peer = fixture.peer().await;
    let mut assignment = fixture.assignment("lease", 30_000);
    let key = assignment.key.clone();
    let bytes = vec![7; CHUNK_SIZE + 1];
    let input = blob(&key, &bytes);
    assignment.inputs.changes.push(Change {
        path: "input".into(),
        kind: ChangeKind::File,
        mode: 0o644,
        blob: Some(input.blob.clone()),
    });
    let secret = blob(&key, b"unassigned");
    peer.assign(
        assignment.clone(),
        Blobs::from([
            (input.blob.sha256.clone(), bytes.clone()),
            (secret.blob.sha256.clone(), b"unassigned".to_vec()),
        ]),
    )
    .unwrap();
    assert_eq!(
        controls.message().await.unwrap().unwrap().command,
        Some(Command::Assign(assignment.try_into().unwrap()))
    );
    events
        .send(WorkerEvent {
            event: Some(Event::Started(key.clone())),
        })
        .await
        .unwrap();
    assert!(matches!(fixture.event().await, PeerEvent::Started(k) if k == key));
    assert_eq!(
        read_blob(channel.clone(), input.clone()).await.unwrap(),
        bytes
    );
    assert!(read_blob(channel.clone(), secret).await.is_err());
    let mut stale = input.clone();
    stale.key.as_mut().unwrap().attempt = 2;
    let mut wrong_scope = input.clone();
    wrong_scope.scope.repo = "another".into();
    let mut missing = input.clone();
    missing.key = None;
    let mut blobs = BlobsClient::new(channel.clone());
    for request in [stale, wrong_scope, missing] {
        assert!(blobs.read_blob(request.clone()).await.is_err());
        assert!(
            blobs
                .write_blob(tokio_stream::iter([BlobChunk {
                    request,
                    offset: 0,
                    data: vec![7],
                }]))
                .await
                .is_err()
        );
    }
    let empty = blob(&key, b"");
    let mut oversized = BlobChunk {
        request: empty.clone(),
        offset: 0,
        data: vec![1],
    };
    oversized.request.blob.size = MAX_BLOB_SIZE + 1;
    assert_eq!(
        blobs
            .write_blob(tokio_stream::iter([oversized]))
            .await
            .unwrap_err()
            .code(),
        Code::ResourceExhausted
    );
    for (request, data) in [
        (input.clone(), vec![7]),
        (blob(&key, b"ok"), b"no".to_vec()),
    ] {
        let chunk = BlobChunk {
            request,
            offset: 0,
            data,
        };
        assert_eq!(
            blobs
                .write_blob(tokio_stream::iter([chunk]))
                .await
                .unwrap_err()
                .code(),
            Code::DataLoss
        );
    }
    let chunk = BlobChunk {
        request: empty.clone(),
        offset: 0,
        data: vec![],
    };
    assert!(
        blobs
            .write_blob(tokio_stream::iter([chunk.clone(), chunk]))
            .await
            .is_err()
    );
    write_blob(channel.clone(), empty.clone(), vec![])
        .await
        .unwrap();
    let stage = br#"{"observations":[],"outputs":{"changes":[]}}"#.to_vec();
    let reference = blob(&key, &stage);
    write_blob(channel.clone(), reference.clone(), stage.clone())
        .await
        .unwrap();
    assert!(read_blob(channel.clone(), reference.clone()).await.is_err());
    let staged = Blobs::from([
        (reference.blob.sha256.clone(), stage),
        (empty.blob.sha256, vec![]),
    ]);
    let completion = Completion {
        key: key.clone(),
        stage: Some(reference.blob),
        ..Default::default()
    };
    adjudicate(
        &mut fixture,
        channel.clone(),
        completion.clone(),
        staged,
        Verdict::Accepted,
    )
    .await;
    peer.revoke(&key);
    assert!(read_blob(channel.clone(), input.clone()).await.is_err());
    assert!(write_blob(channel.clone(), input, bytes).await.is_err());
    adjudicate(
        &mut fixture,
        channel.clone(),
        completion.clone(),
        Blobs::new(),
        Verdict::Duplicate,
    )
    .await;
    let mut late = completion;
    late.key.attempt = 2;
    adjudicate(&mut fixture, channel, late, Blobs::new(), Verdict::Stale).await;
    drop(controls);
    drop(events);
    fixture.server.shutdown().await.unwrap();
}

#[tokio::test]
async fn ci_01_transfer_worker_reports_lost_input_before_execution_and_drains() {
    let mut fixture = Fixture::start().await;
    let uri = fixture.uri.clone();
    let tls = fixture.client.clone();
    let register = fixture.register.clone();
    let handle = tokio::spawn(async move { worker(&uri, tls, register).await });
    let peer = fixture.peer().await;
    let mut assignment = fixture.assignment("lease", 30_000);
    let key = assignment.key.clone();
    let input = BlobRef::new(b"required");
    assignment.inputs.changes.push(Change {
        path: "input".into(),
        kind: ChangeKind::File,
        mode: 0o644,
        blob: Some(input.clone()),
    });
    peer.assign(
        assignment,
        Blobs::from([(input.sha256, b"required".to_vec())]),
    )
    .unwrap();
    assert!(matches!(fixture.event().await, PeerEvent::Started(k) if k == key));
    assert!(matches!(fixture.event().await, PeerEvent::Heartbeat(beat) if beat.key == key));
    peer.renew(&key, 30_000).unwrap();
    peer.revoke(&key);
    let PeerEvent::Complete(message, staged, reply) = fixture.event().await else {
        panic!("expected completion");
    };
    assert_eq!(message.key, key);
    assert_eq!(message.error.unwrap().code, "ci_transfer");
    assert!(message.stage.is_none() && staged.is_empty());
    reply
        .send(Decision {
            verdict: Verdict::Accepted.into(),
            error: None,
        })
        .unwrap();
    peer.drain("finished").unwrap();
    fixture.server.shutdown().await.unwrap();
    timeout(Duration::from_secs(5), handle)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn ci_01_transfer_prelaunch_failure_is_not_a_lost_worker() {
    let mut fixture = Fixture::start().await;
    let uri = fixture.uri.clone();
    let tls = fixture.client.clone();
    let register = fixture.register.clone();
    let handle = tokio::spawn(async move { worker(&uri, tls, register).await });
    let peer = fixture.peer().await;
    let mut assignment = fixture.assignment("preflight", 30_000);
    let key = assignment.key.clone();
    let input = BlobRef::new(b"required");
    for path in ["file", "file/nested"] {
        assignment.inputs.changes.push(Change {
            path: path.into(),
            kind: ChangeKind::File,
            mode: 0o644,
            blob: Some(input.clone()),
        });
    }
    peer.assign(
        assignment,
        Blobs::from([(input.sha256, b"required".to_vec())]),
    )
    .unwrap();
    assert!(matches!(fixture.event().await, PeerEvent::Started(k) if k == key));
    assert!(matches!(fixture.event().await, PeerEvent::Heartbeat(beat) if beat.key == key));
    peer.renew(&key, 30_000).unwrap();
    let PeerEvent::Complete(message, staged, reply) = fixture.event().await else {
        panic!("expected confirmed prelaunch failure");
    };
    assert_eq!(message.key, key);
    assert_ne!(message.exit_code, 0);
    assert!(message.stage.is_none() && staged.is_empty());
    let error = message.error.unwrap();
    assert_eq!(error.code, "ci_execution");
    assert_eq!(error.message, "ci_input_transfer");
    peer.revoke(&key);
    reply
        .send(Decision {
            verdict: Verdict::Accepted.into(),
            error: None,
        })
        .unwrap();
    peer.drain("finished").unwrap();
    timeout(Duration::from_secs(5), handle)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    fixture.server.shutdown().await.unwrap();
}

#[tokio::test]
async fn ci_01_worker_loss_stops_unrenewed_and_disconnected_attempts() {
    let mut fixture = Fixture::start().await;
    let uri = fixture.uri.clone();
    let tls = fixture.client.clone();
    let register = fixture.register.clone();
    let handle = tokio::spawn(async move { worker(&uri, tls, register).await });
    let peer = fixture.peer().await;
    for (lease, duration) in [("expire", 150), ("cancel", 30_000), ("lost", 30_000)] {
        let assignment = fixture.assignment(lease, duration);
        let key = assignment.key.clone();
        peer.assign(assignment, Blobs::new()).unwrap();
        assert!(matches!(fixture.event().await, PeerEvent::Started(k) if k == key));
        assert!(
            matches!(fixture.event().await, PeerEvent::Heartbeat(beat) if beat.key == key && beat.free.slots == 0)
        );
        if lease == "lost" {
            break;
        }
        if lease == "cancel" {
            peer.cancel(&key).unwrap();
        }
        loop {
            match fixture.event().await {
                PeerEvent::Heartbeat(beat) if beat.key == key => {}
                PeerEvent::Stopped(k) if k == key => break,
                _ => panic!("unexpected event for {lease}"),
            }
        }
        assert!(peer.renew(&key, duration).is_err());
    }
    fixture.server.shutdown().await.unwrap();
    assert!(
        timeout(Duration::from_secs(5), handle)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
}
