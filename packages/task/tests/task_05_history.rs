use std::collections::BTreeMap;

use anyhow::Result;
use rusqlite::{Connection, TransactionBehavior};
use serde_json::{from_value, json};
use tempfile::tempdir_in;
use yeti_task::model::{Attempt, Event, History, Run};
use yeti_task::task_05_history::{Store, redact, snapshot};

fn run(id: &str) -> Run {
    Run {
        id: id.into(),
        project: "web".into(),
        revision: "abc123".into(),
        state: "running".into(),
        started_ms: 1000,
        finished_ms: None,
        graph: from_value(json!({"version":1,"tasks":[{
            "id":"build","name":"Build","command":["make","build"]
        }]}))
        .unwrap(),
    }
}

fn attempt(id: &str) -> Attempt {
    Attempt {
        run_id: id.into(),
        task_id: "build".into(),
        attempt: 1,
        state: "running".into(),
        start_ms: 5,
        end_ms: None,
        cpu_ms: 13,
        peak_kib: 48,
        cache: "miss".into(),
        reason: None,
        exit_code: None,
        stdout: "building\n".into(),
        stderr: String::new(),
    }
}

fn event(id: &str, elapsed_ms: u64) -> Event {
    Event {
        sequence: 99,
        run_id: id.into(),
        task_id: Some("build".into()),
        attempt: Some(1),
        elapsed_ms,
        kind: "sample".into(),
        data: json!({"cpuMs":13,"memoryKiB":48}),
    }
}

#[test]
fn task_05_history_live_replay_and_recovery() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let writer = Store::open(&state)?;
    writer.begin(&run("one"))?;
    writer.begin(&Run {
        project: "other".into(),
        ..run("two")
    })?;
    writer.record(&attempt("one"))?;
    assert_eq!(writer.event(&event("one", 18))?, 1);
    let reader = Store::open(&state)?;
    assert_eq!(reader.run("one")?.state, "running");
    assert_eq!(reader.attempts("one")?, [attempt("one")]);
    let first = reader.events("one", 0, 1)?;
    assert_eq!(writer.event(&event("one", 24))?, 2);
    let more = reader.events("one", first[0].sequence, 1)?;
    assert_eq!(more[0].elapsed_ms, 24);
    drop(writer);
    drop(reader);
    let restarted = Store::open(&state)?;
    assert_eq!(restarted.events("one", 0, 10)?, [first, more].concat());
    restarted.recover("web")?;
    restarted.recover("web")?;
    let abandoned = restarted.run("one")?;
    assert_eq!(abandoned.state, "interrupted");
    assert_eq!(abandoned.finished_ms, None);
    assert_eq!(
        restarted.attempts("one")?,
        [Attempt {
            state: "interrupted".into(),
            ..attempt("one")
        }]
    );
    let recovered = restarted.events("one", 2, 10)?;
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].kind, "interrupted");
    assert_eq!(recovered[0].elapsed_ms, 24);
    assert!(restarted.history("web")?.is_empty());
    assert_eq!(restarted.run("two")?.state, "running");
    assert!(restarted.record(&attempt("one")).is_err());
    assert!(restarted.event(&event("one", 25)).is_err());
    Ok(())
}

#[test]
fn task_05_history_wal_readers_and_concurrent_event_sequences() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let writer = Store::open(&state)?;
    writer.begin(&run("live"))?;
    let mut cache = Connection::open(state.join("yeti.sqlite3"))?;
    let tx = cache.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let reader = Store::open(&state)?;
    assert_eq!(reader.run("live")?.state, "running");
    tx.commit()?;
    let emit = |store: Store| -> Result<()> {
        for time in 0..10 {
            store.event(&event("live", time))?;
        }
        Ok(())
    };
    let other = std::thread::spawn(move || emit(writer));
    emit(Store::open(&state)?)?;
    other.join().unwrap()?;
    let events = reader.events("live", 0, 100)?;
    assert!(events.iter().map(|e| e.sequence).eq(1..=20));
    Ok(())
}

#[test]
fn task_02_guest_resources_share_event_sequence() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let store = Store::open(&state)?;
    let mut active = run("live");
    active.graph.tasks[0].env = from_value(json!({
        "CPU":"cpuMs", "MEM":"memory", "PEAK":"peak", "TOKEN":"private-value"
    }))?;
    store.begin(&active)?;
    let guest = store.guest_writer("live")?;
    let reader = Store::open(&state)?;
    assert!(reader.event(&event("live", 0)).is_err());
    assert_eq!(guest.sample(0, 0, 64)?, 1);
    let first = reader.events("live", 0, 1)?;
    assert_eq!(first[0].data, json!({"cpuMs":0,"memoryKiB":64}));

    let gate = std::sync::Barrier::new(2);
    std::thread::scope(|scope| -> Result<()> {
        let start = &gate;
        let samples = scope.spawn(move || -> Result<()> {
            start.wait();
            for i in 1..=10 {
                guest.sample(i, 2 * i, 64 + i)?;
            }
            Ok(())
        });
        gate.wait();
        for i in 1..=10 {
            store.event(&Event {
                data: json!({"cpuMs":i,"memoryKiB":42,"peakKiB":48,"note":"private-value"}),
                ..event("live", i)
            })?;
        }
        samples.join().unwrap()
    })?;

    let rest = reader.events("live", 1, 20)?;
    store.finish("live", "succeeded", 1010)?;
    let replay = Store::open(&state)?.events("live", 0, 100)?;
    assert_eq!(replay, [first, rest].concat());
    assert!(replay.iter().map(|e| e.sequence).eq(1..=21));
    let mut guest_count = 0;
    for e in replay {
        if e.kind == "guestResource" {
            assert_eq!((e.task_id, e.attempt), (None, None));
            assert_eq!(e.elapsed_ms, guest_count);
            assert_eq!(
                e.data,
                json!({"cpuMs":2 * guest_count,"memoryKiB":64 + guest_count})
            );
            guest_count += 1;
        } else {
            assert_eq!(e.kind, "sample");
            assert_eq!(
                e.data,
                json!({"cpuMs":e.elapsed_ms,"memoryKiB":42,"peakKiB":48,"note":"[redacted]"})
            );
        }
    }
    assert_eq!(guest_count, 11);
    Ok(())
}

#[test]
fn task_02_guest_writer_rejects_invalid_or_closed_runs() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let store = Store::open(&state)?;
    let other = Store::open(&state)?;
    assert!(store.guest_writer("unknown").is_err());
    store.begin(&run("closed"))?;
    assert!(other.guest_writer("closed").is_err());
    let guest = store.guest_writer("closed")?;
    assert!(guest.sample(u64::MAX, 0, 0).is_err());
    assert_eq!(guest.sample(0, 0, 64)?, 1);
    store.finish("closed", "succeeded", 1010)?;
    assert!(store.guest_writer("closed").is_err());
    assert!(guest.sample(11, 12, 65).is_err());
    assert_eq!(other.events("closed", 0, 10)?.len(), 1);

    store.begin(&run("abandoned"))?;
    let interrupted = store.guest_writer("abandoned")?;
    other.recover("web")?;
    assert!(store.guest_writer("abandoned").is_err());
    assert!(interrupted.sample(1, 1, 1).is_err());
    let events = store.events("abandoned", 0, 10)?;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "interrupted");
    Ok(())
}

#[test]
fn task_05_history_atomic_errors_and_stable_run_pages() -> Result<()> {
    let dir = tempdir_in(".")?;
    let db = Store::open(&dir.path().join("state"))?;
    let mut malformed = run("a");
    malformed.graph.tasks.push(malformed.graph.tasks[0].clone());
    assert!(db.begin(&malformed).is_err());
    assert!(db.run("a").is_err());
    malformed.graph.version = 2;
    assert!(db.begin(&malformed).is_err());
    db.begin(&run("a"))?;
    assert!(db.begin(&run("busy")).is_err());
    assert!(
        db.record(&Attempt {
            task_id: "unknown".into(),
            ..attempt("a")
        })
        .is_err()
    );
    db.record(&attempt("a"))?;
    assert!(db.finish("a", "succeeded", 1010).is_err());
    assert!(db.finish("a", "failed", 999).is_err());
    assert_eq!(db.attempts("a")?, [attempt("a")]);
    db.finish("a", "failed", 1010)?;
    assert_eq!(db.attempts("a")?[0].state, "interrupted");
    db.begin(&run("b"))?;
    db.finish("b", "succeeded", 1100)?;
    db.begin(&Run {
        project: "other".into(),
        ..run("z")
    })?;
    let first = db.runs("web", 1, None)?;
    assert_eq!(first[0].id, "b");
    db.begin(&Run {
        started_ms: 2000,
        ..run("c")
    })?;
    let rest = db.runs("web", 3, Some(&first[0].id))?;
    assert_eq!(rest, [db.run("a")?]);
    assert!(db.runs("web", 1, Some("z")).is_err());
    assert!(db.runs("web", 1, Some("missing")).is_err());
    Ok(())
}

#[test]
fn task_02_history_redacts_before_writing_and_bounds_untrusted_output() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let db = Store::open(&state)?;
    let mut run = run("r");
    let task = &mut run.graph.tasks[0];
    task.env.insert("AUTH".into(), "hidden-value".into());
    task.env.insert("CI".into(), "1".into());
    task.command.push("--key=private-argument".into());
    task.labels
        .insert("password".into(), "private-label".into());
    task.labels.insert("owner".into(), "ui".into());
    task.tags = vec!["web".into(), "ci".into(), "web".into()];
    db.begin(&run)?;
    let graph = db.run("r")?.graph;
    assert_eq!(graph, snapshot(&run.graph));
    assert!(graph.tasks[0].env.is_empty());
    assert_eq!(graph.tasks[0].labels["owner"], "ui");
    assert_eq!(graph.tasks[0].tags, ["ci", "web"]);
    let mut log = attempt("r");
    log.reason = Some("hidden-value".into());
    log.stdout = "one '); DROP TABLE task_runs; hidden-value \x1b[0m\n".into();
    log.stderr = "ä💡".repeat(180_000);
    assert!(Store::open(&state)?.record(&log).is_err());
    db.record(&log)?;
    let stored = &db.attempts("r")?[0];
    assert_eq!(stored.stdout, redact(&run.graph, &log.stdout));
    assert!(!stored.stdout.contains('\x1b'));
    assert!(stored.stderr.ends_with("[truncated]"));
    let weak = "1".repeat(64);
    db.event(&Event {
        data: json!({"message":"hidden-value","nested":[{"apiKey":"hidden-token"}],"weak":weak}),
        ..event("r", 6)
    })?;
    assert_eq!(db.events("r", 0, 1)?[0].data["weak"], weak);
    for entry in std::fs::read_dir(state)? {
        let bytes = std::fs::read(entry?.path())?;
        for secret in [
            "hidden-value",
            "private-argument",
            "private-label",
            "hidden-token",
        ] {
            assert!(!bytes.windows(secret.len()).any(|v| v == secret.as_bytes()));
        }
    }
    Ok(())
}

#[test]
fn task_05_history_profiles_and_cache_independent_deletion() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let db = Store::open(&state)?;
    let cache = Connection::open(state.join("yeti.sqlite3"))?;
    cache.execute_batch(
        "CREATE TABLE cache_fixture (id TEXT); INSERT INTO cache_fixture VALUES ('a');",
    )?;
    let signature = BTreeMap::from([("build".into(), "tool-v1".into())]);
    let changed = BTreeMap::from([("build".into(), "tool-v2".into())]);
    db.begin_with_signatures(&run("a"), &signature)?;
    db.record(&attempt("a"))?;
    db.record(&Attempt {
        state: "failed".into(),
        exit_code: Some(1),
        end_ms: Some(25),
        cpu_ms: 40,
        ..attempt("a")
    })?;
    db.record(&Attempt {
        attempt: 2,
        state: "succeeded".into(),
        exit_code: Some(0),
        start_ms: 30,
        end_ms: Some(52),
        cpu_ms: 21,
        peak_kib: 64,
        ..attempt("a")
    })?;
    db.event(&event("a", 15))?;
    cache.execute("DELETE FROM cache_fixture", [])?;
    db.finish("a", "succeeded", 1060)?;
    let metrics = History {
        duration_ms: 20,
        cpu_ms: 40,
        peak_kib: 64,
        failures: 1,
        pressure_mib: 0,
    };
    assert_eq!(db.history("web")?["build"], metrics);
    assert_eq!(db.attempts("a")?.len(), 2);
    assert_eq!(db.attempts("a")?[0].stdout, "building\n");
    db.begin_with_signatures(&run("b"), &changed)?;
    db.record(&Attempt {
        state: "succeeded".into(),
        end_ms: Some(600),
        peak_kib: 8192,
        ..attempt("b")
    })?;
    assert!(db.delete_history("web").is_err());
    assert_eq!(db.events("a", 0, 1)?.len(), 1);
    db.finish("b", "succeeded", 1600)?;
    db.begin_with_signatures(&run("c"), &signature)?;
    db.record(&Attempt {
        state: "succeeded".into(),
        end_ms: Some(200),
        peak_kib: 256,
        cache: "hit".into(),
        ..attempt("c")
    })?;
    db.finish("c", "succeeded", 1200)?;
    assert_eq!(db.history_for("web", &signature)?["build"], metrics);
    assert_eq!(db.history_for("web", &changed)?["build"].peak_kib, 8192);
    assert!(db.history_for("other", &signature)?.is_empty());
    db.begin(&Run {
        project: "other".into(),
        ..run("other")
    })?;
    cache.execute("INSERT INTO cache_fixture VALUES ('a')", [])?;
    assert_eq!(db.delete_history("web")?, 3);
    assert!(db.run("a").is_err());
    assert!(db.attempts("a")?.is_empty());
    assert!(db.events("a", 0, 2)?.is_empty());
    assert!(db.history("web")?.is_empty());
    assert_eq!(db.run("other")?.state, "running");
    let id: String = cache.query_row("SELECT id FROM cache_fixture", [], |row| row.get(0))?;
    assert_eq!(id, "a");
    Ok(())
}

#[test]
fn task_05_history_remembers_confirmed_memory_limits_by_signature() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let db = Store::open(&state)?;
    let signature = BTreeMap::from([("build".into(), "v1".into())]);
    let changed = BTreeMap::from([("build".into(), "v2".into())]);
    let mut oom = run("oom");
    oom.graph.tasks[0]
        .env
        .insert("MODE".into(), "memory".into());
    db.begin_with_signatures(&oom, &signature)?;
    for (number, memory) in [(1, 32), (2, 64)] {
        let end_ms = u64::from(number) * 20;
        let current = Attempt {
            attempt: number,
            start_ms: end_ms - 15,
            ..attempt("oom")
        };
        db.record(&current)?;
        db.event(&Event {
            kind: "resourceFailure".into(),
            attempt: Some(number),
            data: json!({"cpu": 1, "memoryMiB": memory}),
            ..event("oom", end_ms)
        })?;
        db.record(&Attempt {
            state: "failed".into(),
            exit_code: Some(137),
            end_ms: Some(end_ms),
            ..current
        })?;
    }
    db.record(&Attempt {
        attempt: 3,
        state: "succeeded".into(),
        start_ms: 41,
        end_ms: Some(50),
        ..attempt("oom")
    })?;
    db.finish("oom", "succeeded", 1050)?;
    db.begin_with_signatures(&run("command"), &changed)?;
    db.event(&Event {
        kind: "assigned".into(),
        data: json!({"cpu": 1, "memoryMiB": 128}),
        ..event("command", 5)
    })?;
    db.record(&Attempt {
        state: "failed".into(),
        exit_code: Some(137),
        reason: Some("memory.max".into()),
        end_ms: Some(10),
        ..attempt("command")
    })?;
    db.finish("command", "failed", 1010)?;
    drop(db);
    let db = Store::open(&state)?;
    let prior = &db.history_for("web", &signature)?["build"];
    assert_eq!(prior.failures, 2);
    assert_eq!(prior.peak_kib, 48);
    assert_eq!(prior.pressure_mib, 64);
    assert_eq!(db.history_for("web", &changed)?["build"].pressure_mib, 0);
    Ok(())
}
