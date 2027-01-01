use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde_json::{Value, from_value};
use tempfile::{TempDir, tempdir_in};
use yeti_task::model::{Access, Policy, Run};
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
    engine
        .journal
        .assigned(&lease, engine.config.cache_enabled())?;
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

struct Fixture {
    state: TempDir,
    run: Run,
    store: Store,
    cache: Cache,
    config: Config,
}

impl Fixture {
    fn new(tasks: Value, policy: Policy) -> Result<Self> {
        let state = tempdir_in(".")?;
        fs::set_permissions(state.path(), fs::Permissions::from_mode(0o700))?;
        let run = Run {
            id: "run".into(),
            project: "demo".into(),
            revision: "1".repeat(40),
            state: "running".into(),
            started_ms: 1,
            finished_ms: None,
            graph: from_value(json!({"version":1,"tasks":tasks}))?,
        };
        let config: Config = from_value(
            json!({"version":1,"project":"demo","maxParallelism":1,"doubleWrite":policy}),
        )?;
        let store = Store::open(state.path())?;
        let cache = Cache::open(state.path(), &run.project)?;
        Ok(Self {
            state,
            run,
            store,
            cache,
            config,
        })
    }

    fn start<'a, 'b>(&'a self, journal: &'b mut Journal<'a>) -> Result<Engine<'a, 'b>> {
        let Self {
            run,
            state,
            store,
            cache,
            config,
        } = self;
        let guest = GuestIdentity {
            image: "1".repeat(64),
            kernel: "6.18".into(),
            arch: "x86_64".into(),
            tools: "2".repeat(64),
            workspace: "/workspace".into(),
            fspy: "3".repeat(64),
        };
        let keys = Identities::for_guest(&run.graph, &guest)?;
        let mut ci = CiConfig::parse(br#"{"version":1,"reserveCpu":1,"reserveMemoryMiB":128}"#)?;
        if !config.cache_enabled() {
            ci.cache = crate::ci_01_contract::CacheMode::Sync;
            ci.shareable = run.graph.tasks.iter().map(|task| task.id.clone()).collect();
        }
        let plan =
            Plan::resolve(run.graph.clone(), &ci, &[])?.with_double_write(config.double_write);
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
        store.begin_with_signatures(run, &keys.weak)?;
        let scheduler = Scheduler::new(
            key.clone(),
            run.graph.clone(),
            config.clone(),
            ci.clone(),
            BTreeMap::new(),
            local,
            LEASE_MS,
        )?;
        let remote = RemoteCache::from_env(key.scope.clone(), &ci, !config.cache_enabled());
        let evidence = Evidence::new(config, &run.graph, BTreeMap::new())?;
        let artifacts = Artifacts::new(state.path(), key, keys, remote, evidence, plan);
        journal.joined("local", capacity)?;
        Ok(Engine::new(config, cache, scheduler, artifacts, journal))
    }
}

#[test]
fn ci_01_orchestrator_rejects_late_writer_without_publication() -> Result<()> {
    let fixture = Fixture::new(
        json!([
            {"id":"read","name":"Read","command":["read"],"env":{"KEY":"sensitive-value"}},
            {"id":"write","name":"Write","command":["write"]}
        ]),
        Policy::Error,
    )?;
    let Fixture {
        state,
        store,
        run,
        cache,
        ..
    } = &fixture;
    let view = tempdir_in(".")?;
    let worker = tempdir_in(".")?;
    let _guard = project_lock(state.path())?;
    assert!(project_lock(state.path()).is_err());
    let mut journal = Journal::new(store, run, Instant::now());
    let mut engine = fixture.start(&mut journal)?;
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
    let mut results = engine.into_artifacts();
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

#[test]
fn ci_01_orchestrator_excludes_queue_delay() -> Result<()> {
    let fixture = Fixture::new(
        json!([
            {"id":"first","name":"First","command":["first"]},
            {"id":"queued","name":"Queued","command":["queued"]}
        ]),
        Policy::Error,
    )?;
    let start = Instant::now() - Duration::from_secs(90);
    let mut journal = Journal::new(&fixture.store, &fixture.run, start);
    let mut engine = fixture.start(&mut journal)?;
    let view = tempdir_in(".")?;
    let stage = Stage {
        observations: vec![],
        outputs: Manifest::default(),
    };
    let first = lease(&mut engine, "first", &stage)?;
    engine.job(Job::Lookup("queued".into(), start, 37, Ok(None)))?;
    assert!(engine.scheduler.next(Instant::now())?.is_none());
    let completed = verify(&engine, view.path(), "first", stage.clone(), &Blobs::new())?;
    engine.record(&first, Ok(Some(completed)))?;
    let queued = lease(&mut engine, "queued", &stage)?;
    let completed = verify(&engine, view.path(), "queued", stage, &Blobs::new())?;
    engine.record(&queued, Ok(Some(completed)))?;
    let artifacts = engine.into_artifacts();
    let summary = journal.finish(&artifacts, Ok(()), view.path().to_owned());
    let attempts = fixture.store.attempts("run")?;
    let queued = &attempts[1];
    assert_eq!(queued.task_id, "queued");
    assert!(queued.start_ms >= 90_000);
    let executed = queued.end_ms.unwrap() - queued.start_ms;
    let history = fixture.store.history_for("demo", &artifacts.keys.weak)?;
    assert_eq!(history["queued"].duration_ms, executed);
    assert_eq!(
        summary["criticalChainMs"],
        history["first"].duration_ms.max(executed + 37)
    );
    assert!(
        summary["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["taskId"] == "queued"
                && event["kind"] == "cache"
                && event["data"]["lookupMs"] == 37)
    );
    Ok(())
}

#[tokio::test]
async fn ci_01_orchestrator_keeps_final_writer_without_cache() -> Result<()> {
    let fixture = Fixture::new(
        json!([
            {"id":"gen","name":"Generate","command":["gen"]},
            {"id":"fmt","name":"Format","command":["fmt"],"deps":["gen"]}
        ]),
        Policy::Warn,
    )?;
    let mut journal = Journal::new(&fixture.store, &fixture.run, Instant::now());
    let mut engine = fixture.start(&mut journal)?;
    let worker = tempdir_in(".")?;
    let view = tempdir_in(".")?;
    for (id, bytes, kind) in [
        ("gen", "before", Access::Absent),
        ("fmt", "after", Access::Read),
    ] {
        engine.preflight()?;
        assert!(engine.pool.checking.is_empty());
        let preimage = observe(worker.path(), "out", kind)?;
        fs::write(worker.path().join("out"), bytes)?;
        let (changes, blobs) = collect_changes(worker.path(), &["out".into()])?;
        let stage = Stage {
            observations: vec![preimage, observe(worker.path(), "out", Access::Write)?],
            outputs: Manifest {
                changes: changes.into_iter().map(Into::into).collect(),
            },
        };
        let reply = lease(&mut engine, id, &stage)?;
        let verified = verify(&engine, view.path(), id, stage, &blobs)?;
        assert_eq!(
            engine.record(&reply, Ok(Some(verified)))?.verdict(),
            Verdict::Accepted
        );
    }
    let mut results = engine.into_artifacts();
    let (merged, blobs) = results.final_view()?;
    assert_eq!(merged.owners["out"], "fmt");
    assert_eq!(blobs.len(), 1);
    assert_eq!(blobs[&BlobRef::new(b"after").sha256], b"after");
    results
        .commit(
            &fixture.cache,
            view.path(),
            false,
            &merged.owners,
            &mut journal,
        )
        .await;
    let bound = Cache::open_for(fixture.state.path(), "demo", view.path())?;
    assert_eq!(bound.writers()?["out"], "fmt");
    for weak in results.keys.weak.values() {
        assert!(!bound.contains_weak(weak)?);
    }
    let summary = journal.finish(&results, Ok(()), view.path().to_owned());
    assert!(
        summary["warnings"]
            .to_string()
            .contains("double write at out")
    );
    assert!(
        summary["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|event| event["kind"] != "upload")
    );
    assert!(
        summary["attempts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|attempt| attempt["cache"] == "bypass")
    );
    Ok(())
}

#[test]
fn ci_01_orchestrator_reports_only_safe_worker_categories() -> Result<()> {
    for (category, code) in [
        ("ci_stage_collect", "ci_stage_collect"),
        (
            "fspy_outcome_syscall_2_errno_9",
            "fspy_outcome_syscall_2_errno_9",
        ),
        ("arbitrary private value", "ci_run_failed"),
    ] {
        let fixture = Fixture::new(
            json!([{"id":"gen","name":"Generate","command":["gen"]}]),
            Policy::Error,
        )?;
        let mut journal = Journal::new(&fixture.store, &fixture.run, Instant::now());
        let mut engine = fixture.start(&mut journal)?;
        let mut reply = lease(
            &mut engine,
            "gen",
            &Stage {
                observations: vec![],
                outputs: Manifest::default(),
            },
        )?;
        reply.stage = None;
        reply.error = Some(crate::wire::Diagnostic {
            code: if category.starts_with("fspy_") {
                "ci_execution"
            } else {
                "ci_stage"
            }
            .into(),
            message: category.into(),
            action: "arbitrary private value".into(),
        });
        assert_eq!(
            engine.record(&reply, Ok(None))?.verdict(),
            Verdict::Accepted
        );
        let cause = anyhow::anyhow!(engine.scheduler.failure().unwrap().to_string());
        let results = engine.into_artifacts();
        let summary = journal.finish(
            &results,
            Err(cause),
            fixture.state.path().join("results/run"),
        );
        assert_eq!(summary["error"]["code"], code);
        assert!(!summary.to_string().contains("arbitrary private value"));
    }
    Ok(())
}
