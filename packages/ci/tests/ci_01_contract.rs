use prost::Message;
use serde_json::json;
use yeti_ci::{ci_01_contract::*, wire};
use yeti_task::model::{Access, Graph, Observation};

fn key() -> AttemptKey {
    AttemptKey {
        run: RunKey {
            scope: Scope {
                repo: "demo".into(),
                project: "web-app".into(),
            },
            snapshot: Snapshot {
                commit: "1".repeat(40),
                tree: "2".repeat(40),
            },
            run_id: "run-1".into(),
            graph_digest: "3".repeat(64),
        },
        task_id: "web:test".into(),
        worker_id: "vm-1".into(),
        attempt: 1,
        lease_id: "lease-1".into(),
    }
}

fn output() -> Change {
    Change {
        path: "out/test".into(),
        kind: ChangeKind::File,
        mode: 0o755,
        blob: Some(BlobRef::new(b"test")),
    }
}

#[test]
fn ci_01_contract_settings_reject_unapproved_inputs() {
    let config = json!({"version":1,"reserveCpu":1,"reserveMemoryMiB":512});
    let parsed = CiConfig::parse(config.to_string().as_bytes()).unwrap();
    assert_eq!(parsed.cache, CacheMode::Off);
    assert!(parsed.shareable.is_empty());
    for (field, value) in [
        ("version", json!(2)),
        ("reserveCpu", json!(0)),
        ("reserveMemoryMiB", json!(-1)),
        ("repeatable", json!(["test", "test"])),
        ("cache", json!("unknown")),
        ("credentials", json!("not-allowed")),
    ] {
        let mut invalid = config.clone();
        invalid[field] = value;
        let error = CiConfig::parse(invalid.to_string().as_bytes()).unwrap_err();
        assert!(error.to_string().contains(field), "{error}");
    }
    let mut selected = config;
    selected["shareable"] = json!(["web:test"]);
    let parsed = CiConfig::parse(selected.to_string().as_bytes()).unwrap();
    let graph = Graph {
        version: 1,
        tasks: vec![],
    };
    assert!(parsed.validate_tasks(&graph).is_err());
}

#[test]
fn ci_01_contract_assignment_checks_scope_and_identity() {
    let key = key();
    let caps = WorkerCaps {
        worker_id: key.worker_id.clone(),
        guest: GuestIdentity {
            image: "a".repeat(64),
            tools: "b".repeat(64),
            fspy: "c".repeat(64),
            kernel: "6.18.0".into(),
            arch: "x86_64".into(),
            workspace: "/workspace".into(),
        },
        capacity: Capacity {
            cpu: 2,
            memory_mib: 1024,
            slots: 2,
        },
    };
    let mut registration = caps
        .register(key.run.scope.clone(), key.run.snapshot.clone())
        .unwrap();
    assert_eq!(registration.capabilities().unwrap(), caps);
    registration.worker_id = "local".into();
    assert!(registration.capabilities().is_err());
    let assignment = Assignment {
        key,
        task: serde_json::from_value(
            json!({"id":"web:test","name":"Test","command":["make","test"]}),
        )
        .unwrap(),
        reservation: Reservation {
            cpu: 1,
            memory_mib: 512,
        },
        inputs: Manifest {
            changes: vec![output()],
        },
        lease_ms: 30_000,
    };
    let encoded = wire::Assignment::try_from(assignment.clone())
        .unwrap()
        .encode_to_vec();
    let mut received = wire::Assignment::decode(&*encoded).unwrap();
    assert_eq!(Assignment::try_from(received.clone()).unwrap(), assignment);
    received.key.run.scope.project = "../other".into();
    assert!(Assignment::try_from(received.clone()).is_err());
    received.key = assignment.key;
    received.key.task_id = "other".into();
    assert!(Assignment::try_from(received).is_err());
}

#[test]
fn ci_01_contract_stage_requires_observed_safe_outputs() {
    let mut stage = Stage {
        observations: vec![Observation {
            path: "out/test".into(),
            kind: Access::Write,
            digest: Some("e".repeat(64)),
        }],
        outputs: Manifest {
            changes: vec![output()],
        },
    };
    stage.validate().unwrap();
    stage.outputs.changes.push(output());
    assert!(stage.validate().is_err());
    stage.outputs.changes.clear();
    assert!(stage.validate().is_err());
    for path in ["../out", "/out", "a/.git/config", "a\\b", "x//y"] {
        let mut change = output();
        change.path = path.into();
        stage.observations[0].path = path.into();
        stage.outputs.changes = vec![change];
        assert!(stage.validate().is_err(), "{path}");
    }
}

#[test]
fn ci_01_contract_completion_checks_streams_and_stage() {
    let completion = Completion {
        key: key(),
        stage: Some(BlobRef::new(b"stage")),
        stdout: Some("build output".into()),
        ..Default::default()
    };
    let mut received = Completion::decode(&*completion.encode_to_vec()).unwrap();
    received.validate().unwrap();
    received.stderr = Some("ä".repeat(512 * 1024 + 1));
    assert!(received.validate().is_err());
    received.stderr = None;
    received.error = Some(Diagnostic {
        code: "observer".into(),
        message: "Incomplete observations".into(),
        action: "Check the guest observer.".into(),
    });
    assert!(received.validate().is_err());
    received.stage = None;
    received.validate().unwrap();
}

#[test]
fn ci_01_contract_blob_stream_rejects_switches_gaps_and_corruption() {
    let key = key();
    let request = BlobRequest {
        scope: key.run.scope.clone(),
        key: Some(key),
        blob: BlobRef::new(b"test"),
    };
    request.validate().unwrap();
    let mut chunk = BlobChunk {
        request: request.clone(),
        offset: 0,
        data: b"te".to_vec(),
    };
    chunk.validate(&request, 0).unwrap();
    assert!(chunk.validate(&request, 2).is_err());
    chunk.request.scope.project = "other".into();
    assert!(chunk.request.validate().is_err());
    assert!(chunk.validate(&request, 0).is_err());
    assert!(request.blob.verify(b"tes").is_err());
    assert!(request.blob.verify(b"best").is_err());
    let mut candidate = CacheRef {
        scope: request.scope,
        weak: "1".repeat(64),
        strong: "2".repeat(64),
        record: request.blob,
    };
    candidate.validate().unwrap();
    candidate.record.sha256 = "A".repeat(64);
    assert!(candidate.validate().is_err());
}
