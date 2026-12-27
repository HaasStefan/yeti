use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde_json::from_value;
use tempfile::tempdir_in;
use yeti_task::model::{Access, Run};
use yeti_task::task_01_engine::{Evidence, GuestIdentity, Identities};
use yeti_task::task_05_cache::{collect_changes, observe};
use yeti_task::task_05_history::Store;

use super::*;
use crate::ci_01_cache::RemoteCache;
use crate::ci_01_contract::{
    BlobRef, Capacity, CiConfig, Manifest, RunKey, Scope, Snapshot, Stage,
};
use crate::ci_01_orchestrator::{Plan, project_lock};
use crate::ci_01_worker::verify_stage;

fn verify(
    engine: &Engine<'_, '_>,
    root: &Path,
    id: &str,
    stage: Stage,
    blobs: &Blobs,
) -> Result<Verified> {
    verify_stage(root, &stage, blobs)?;
    let pending = engine.cache.stage_task(
        root,
        &engine.artifacts.keys.weak[id],
        engine.artifacts.plan.task(id)?,
        &stage.observations,
    )?;
    Verified::new(stage, pending, None)
}

fn lease(engine: &mut Engine<'_, '_>, id: &str, stage: &Stage) -> Result<Completion> {
    let lease = engine
        .scheduler
        .next(Instant::now())?
        .context("missing lease")?;
    assert_eq!(lease.key.task_id, id);
    assert!(engine.scheduler.started(&lease.key, Instant::now()));
    engine.journal.assigned(&lease, true, None)?;
    let reply = Completion {
        key: lease.key.clone(),
        stage: Some(BlobRef::new(&serde_json::to_vec(stage)?)),
        stdout: Some("build output sensitive-value".into()),
        cpu_ms: 15,
        peak_kib: 128,
        ..Completion::default()
    };
    engine.pool.leases.insert(lease.key.clone(), lease);
    Ok(reply)
}

#[test]
fn ci_01_orchestrator_rejects_late_writer_without_publication() -> Result<()> {
    let state = tempdir_in(".")?;
    fs::set_permissions(state.path(), fs::Permissions::from_mode(0o700))?;
    let view = tempdir_in(".")?;
    let worker = tempdir_in(".")?;
    let _guard = project_lock(state.path())?;
    assert!(project_lock(state.path()).is_err());
    let run = Run {
        id: "run".into(),
        project: "demo".into(),
        revision: "1".repeat(40),
        state: "running".into(),
        started_ms: 1,
        finished_ms: None,
        graph: from_value(json!({"version":1,"tasks":[
            {"id":"read","name":"Read","command":["read"],"env":{"KEY":"sensitive-value"}},
            {"id":"write","name":"Write","command":["write"]}
        ]}))?,
    };
    let guest = GuestIdentity {
        image: "1".repeat(64),
        kernel: "6.18".into(),
        arch: "x86_64".into(),
        tools: "2".repeat(64),
        workspace: "/workspace".into(),
        fspy: "3".repeat(64),
    };
    let keys = Identities::for_guest(&run.graph, &guest)?;
    let config: Config = from_value(json!({"version":1,"project":"demo"}))?;
    let ci = CiConfig::parse(br#"{"version":1,"reserveCpu":1,"reserveMemoryMiB":128}"#)?;
    let plan = Plan::resolve(run.graph.clone(), &ci, &[])?;
    let key = RunKey {
        run_id: run.id.clone(),
        scope: Scope {
            repo: "repo".into(),
            project: run.project.clone(),
        },
        snapshot: Snapshot {
            commit: run.revision.clone(),
            tree: "2".repeat(40),
        },
        graph_digest: plan.graph_digest().into(),
    };
    let capacity = Capacity {
        cpu: 3,
        memory_mib: 4096,
        slots: 2,
    };
    let local = WorkerCaps {
        worker_id: "local".into(),
        guest,
        capacity,
    };
    let store = Store::open(state.path())?;
    let cache = Cache::open(state.path(), &run.project)?;
    store.begin_with_signatures(&run, &keys.weak)?;
    let scheduler = Scheduler::new(
        key.clone(),
        run.graph.clone(),
        config.clone(),
        ci.clone(),
        BTreeMap::new(),
        local,
        LEASE_MS,
    )?;
    let remote = RemoteCache::from_env(key.scope.clone(), &ci, false);
    let evidence = Evidence::new(&config, &run.graph, BTreeMap::new())?;
    let artifacts = Artifacts::new(state.path(), key, keys, remote, evidence, plan);
    let mut journal = Journal::new(&store, &run, Instant::now());
    journal.joined("local", capacity)?;
    let mut engine = Engine::new(&config, &cache, scheduler, artifacts, &mut journal);
    let read = Stage {
        observations: vec![observe(view.path(), "artifact", Access::Absent)?],
        outputs: Manifest::default(),
    };
    let reply = lease(&mut engine, "read", &read)?;
    let verified = verify(&engine, view.path(), "read", read, &Blobs::new())?;
    assert_eq!(
        engine.record(&reply, Ok(Some(verified)))?.verdict(),
        Verdict::Accepted
    );
    assert_eq!(
        engine.record(&reply, Ok(None))?.verdict(),
        Verdict::Duplicate
    );
    let mut altered = reply.clone();
    altered.exit_code = 1;
    assert_eq!(
        engine.record(&altered, Ok(None))?.verdict(),
        Verdict::Rejected
    );
    fs::write(worker.path().join("artifact"), "built")?;
    let (changes, blobs) = collect_changes(worker.path(), &["artifact".into()])?;
    let write = Stage {
        observations: vec![observe(worker.path(), "artifact", Access::Write)?],
        outputs: Manifest {
            changes: changes.into_iter().map(Into::into).collect(),
        },
    };
    let reply = lease(&mut engine, "write", &write)?;
    let verified = verify(&engine, view.path(), "write", write, &blobs)?;
    let failure = engine.record(&reply, Ok(Some(verified))).unwrap_err();
    assert!(failure.to_string().contains("missing dependency"));
    for key in engine.scheduler.cancel() {
        engine.revoke(&key, "cancel")?;
    }
    let results = engine.into_artifacts();
    let path = state.path().join("results/run");
    assert!(
        results
            .publish(&path)
            .unwrap_err()
            .to_string()
            .contains("missing result for write")
    );
    assert!(!path.exists());
    assert!(!cache.contains_weak(&results.keys.weak["read"])?);
    let summary = journal.finish(&results, Err(failure), path);
    assert_eq!(summary["state"], "failed");
    assert!(summary["output"].is_null());
    assert!(!summary.to_string().contains("build output"));
    assert!(!summary.to_string().contains("sensitive-value"));
    assert!(summary["attempts"][0].get("stdout").is_none());
    assert_eq!(
        store.attempts(&run.id)?[0].stdout,
        "build output [redacted]"
    );
    assert_eq!(summary["workers"][0]["cpuMs"], 15);
    Ok(())
}
