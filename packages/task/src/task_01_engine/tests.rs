use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::thread;
use std::time::Duration;

use serde_json::from_value;
use tempfile::tempdir_in;

use super::*;
use crate::model::Policy;
use crate::task_04_spy::ResourceSample;
use crate::task_05_cache::observe;

fn run_with(
    root: &Path,
    state: &Path,
    config: &Config,
    graph: &Graph,
    targets: &[String],
    executor: &(dyn Fn(&Path, &Task, u32, u64) -> Result<Execution> + Sync),
) -> Result<Value> {
    run_batches(root, state, config, graph, targets, &|| {
        Ok(Box::new(|task, cpu, memory| {
            executor(root, task, cpu, memory)
        }))
    })
}

fn graph(tasks: Value) -> Graph {
    from_value(json!({"version":1,"tasks":tasks})).unwrap()
}

fn config() -> Config {
    from_value(json!({"version":1,"project":"test"})).unwrap()
}

pub(super) fn success(observations: Vec<Observation>) -> Execution {
    Execution {
        exit_code: 0,
        stdout: String::new(),
        stderr: String::new(),
        cpu_ms: 1,
        peak_kib: 256 * 1024,
        sample_origin: Instant::now(),
        samples: Vec::new(),
        observations,
        resource_failure: false,
    }
}

#[test]
fn task_01_resource_timeline_uses_cgroup_origin_and_separate_totals() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let graph = graph(json!([
        {"id":"compile","name":"Compile","command":["compile"]},
        {"id":"link","name":"Link","command":["link"],"deps":["compile"]}
    ]));
    let result = run_with(
        dir.path(),
        &state,
        &config(),
        &graph,
        &[],
        &|_, task, _, _| {
            if task.id == "link" {
                return Ok(success(vec![]));
            }
            thread::sleep(Duration::from_millis(10));
            let sample_origin = Instant::now();
            thread::sleep(Duration::from_millis(20));
            let point = |elapsed_ms, cpu_ms, memory_kib| ResourceSample {
                elapsed_ms,
                cpu_ms,
                memory_kib,
            };
            Ok(Execution {
                sample_origin,
                samples: vec![point(0, 0, 80), point(4, 2, 210), point(9, 6, 40)],
                cpu_ms: 6,
                peak_kib: 300,
                ..success(vec![])
            })
        },
    )?;
    let store = Store::open(&state)?;
    let id = result["runId"].as_str().unwrap();
    let attempt = &store.attempts(id)?[0];
    let events = store.events(id, 0, 100)?;
    let points: Vec<_> = events.iter().filter(|e| e.kind == "resource").collect();
    assert_eq!(points.len(), 3);
    assert!(
        points
            .iter()
            .all(|e| e.task_id.as_deref() == Some("compile") && e.attempt == Some(1))
    );
    assert!(points[0].elapsed_ms >= attempt.start_ms + 9);
    assert_eq!(points[1].elapsed_ms - points[0].elapsed_ms, 4);
    assert_eq!(points[2].elapsed_ms - points[0].elapsed_ms, 9);
    assert_eq!(points[1].data, json!({"cpuMs":2,"memoryKiB":210}));
    assert_eq!(points[2].data, json!({"cpuMs":6,"memoryKiB":40}));
    let summary = events.iter().find(|e| e.kind == "sample").unwrap();
    assert_eq!(summary.sequence, points[2].sequence + 1);
    assert!(summary.elapsed_ms >= points[2].elapsed_ms + 9);
    assert_eq!(Some(summary.elapsed_ms), attempt.end_ms);
    assert_eq!(summary.data, json!({"cpuMs":6,"peakKiB":300}));
    assert_eq!(attempt.peak_kib, 300);
    Ok(())
}

#[test]
fn task_01_parallel_predecessors_live_history_and_replanning() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let mut graph = graph(json!([
        {"id":"a","name":"A","command":["a"]},
        {"id":"b","name":"B","command":["b"]},
        {"id":"link","name":"Link","command":["link"],"deps":["a","b"]},
        {"id":"other","name":"Other","command":["unused"]}
    ]));
    let started = AtomicUsize::new(0);
    let finished = AtomicUsize::new(0);
    let targets = ["link".into()];
    let reply = run_with(
        dir.path(),
        &state,
        &config(),
        &graph,
        &targets,
        &|_, task, _, memory| {
            ensure!(memory == 1024, "incorrect cold reservation");
            match task.id.as_str() {
                "a" | "b" => {
                    started.fetch_add(1, SeqCst);
                    let start = Instant::now();
                    while started.load(SeqCst) < 2 {
                        ensure!(start.elapsed() < Duration::from_secs(3), "tasks serialized");
                        thread::sleep(Duration::from_millis(5));
                    }
                    let reader = Store::open(&state)?;
                    let live = reader.runs("test", 1, None)?.remove(0);
                    ensure!(live.state == "running", "run not visible");
                    ensure!(
                        reader
                            .attempts(&live.id)?
                            .iter()
                            .any(|a| a.task_id == task.id && a.state == "running"),
                        "attempt not visible"
                    );
                    finished.fetch_add(1, SeqCst);
                }
                "link" => ensure!(finished.load(SeqCst) == 2, "released too early"),
                _ => bail!("unrequested task"),
            }
            Ok(success(vec![]))
        },
    )?;
    assert_eq!(reply["attempts"].as_array().unwrap().len(), 3);
    let mut warn = config();
    warn.missing_dependency = Policy::Warn;
    run_with(
        dir.path(),
        &state,
        &warn,
        &graph,
        &targets,
        &|_, _, _, memory| {
            ensure!(memory == 320, "scheduler ignored history");
            Ok(success(vec![]))
        },
    )?;
    graph.tasks[0].command = vec!["new-tool".into()];
    run_with(
        dir.path(),
        &state,
        &warn,
        &graph,
        &targets,
        &|_, task, _, memory| {
            let expected = if task.id == "b" { 320 } else { 1024 };
            ensure!(memory == expected, "used incompatible history");
            Ok(success(vec![]))
        },
    )?;
    Ok(())
}

#[test]
fn task_01_batches_replay_and_capture_around_concurrent_file_churn() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let root = &dir.path().join("root");
    fs::create_dir(root)?;
    fs::write(root.join("source"), vec![42; 8192])?;
    let graph = graph(json!([
        {"id":"a","name":"Reader","command":["read"],"cpu":1,"memoryMiB":128},
        {"id":"b","name":"Writer","command":["write"],"cpu":1,"memoryMiB":128},
        {"id":"c","name":"Next","command":["next"],"deps":["a"],"cpu":1,"memoryMiB":128},
        {"id":"z","name":"Restore","command":["restore"],"cpu":1,"memoryMiB":128}
    ]));
    let config = Config {
        cpu: 3,
        max_parallelism: 3,
        ..config()
    };
    run_with(
        root,
        &state,
        &config,
        &graph,
        &["z".into()],
        &|root, _, _, _| {
            fs::write(root.join("stamp"), "ready")?;
            Ok(success(vec![observe(root, "stamp", Access::Write)?]))
        },
    )?;
    fs::remove_file(root.join("stamp"))?;
    let captures = AtomicUsize::new(0);
    let started = &AtomicUsize::new(0);
    let finished = &AtomicUsize::new(0);
    let result = run_batches(root, &state, &config, &graph, &[], &|| {
        let batch = captures.fetch_add(1, SeqCst);
        ensure!(
            finished.load(SeqCst) == batch * 2,
            "capture overlapped a running task"
        );
        ensure!(
            fs::read(root.join("stamp"))? == b"ready",
            "replay after capture"
        );
        let source = observe(root, "source", Access::Read)?;
        Ok(Box::new(move |task, _, _| {
            if task.id == "c" {
                ensure!(batch == 1, "next task did not get a new preimage");
                return Ok(success(vec![]));
            }
            ensure!(
                batch == 0 && matches!(task.id.as_str(), "a" | "b"),
                "wrong batch"
            );
            started.fetch_add(1, SeqCst);
            let start = Instant::now();
            while started.load(SeqCst) != 2 {
                ensure!(start.elapsed() < Duration::from_secs(3), "tasks serialized");
                thread::yield_now();
            }
            let mut observations = vec![source.clone()];
            if task.id == "a" {
                for _ in 0..128 {
                    ensure!(
                        observe(root, "source", Access::Read)? == source,
                        "input changed"
                    );
                }
            } else {
                for _ in 0..128 {
                    fs::copy(root.join("source"), root.join("scratch"))?;
                    fs::rename(root.join("scratch"), root.join("output"))?;
                }
                observations.push(observe(root, "scratch", Access::Delete)?);
                observations.push(observe(root, "output", Access::Write)?);
            }
            finished.fetch_add(1, SeqCst);
            Ok(success(observations))
        }))
    })?;
    assert_eq!(captures.load(SeqCst), 2);
    assert_eq!(result["attempts"][3]["cache"], "hit");
    assert_eq!(
        fs::read(root.join("output"))?,
        fs::read(root.join("source"))?
    );
    Ok(())
}

#[test]
fn task_01_failure_drains_running_tasks_and_discards_staged_results() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let graph = graph(json!([
        {"id":"a","name":"A","command":["a"]},
        {"id":"b","name":"B","command":["b"]},
        {"id":"finish","name":"Finish","command":["finish"],"deps":["a","b"]}
    ]));
    let result = run_with(
        dir.path(),
        &state,
        &config(),
        &graph,
        &[],
        &|_, task, _, _| {
            if task.id == "a" {
                bail!("incomplete observation");
            }
            ensure!(task.id == "b", "unexpected task");
            Ok(success(vec![]))
        },
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("incomplete observation")
    );
    let db = Store::open(&state)?;
    let failed = db.runs("test", 1, None)?.remove(0);
    let attempts = db.attempts(&failed.id)?;
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].state, "failed");
    assert_eq!(attempts[1].state, "succeeded");
    let retry = run_with(
        dir.path(),
        &state,
        &config(),
        &graph,
        &["b".into()],
        &|_, _, _, _| Ok(success(vec![])),
    )?;
    assert_eq!(retry["attempts"][0]["cache"], "miss");
    Ok(())
}

#[test]
fn task_01_cache_policy_and_transitive_exceptions() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let mut graph = graph(json!([
        {"id":"gen","name":"Gen","command":["gen"],"env":{"LOG":"sensitive-value"},"ignoreEnv":["LOG"]},
        {"id":"test","name":"Test","command":["test"],"deps":["gen"]}
    ]));
    let execute = |root: &Path, task: &Task, _, _| {
        if task.id == "gen" {
            fs::write(root.join("out"), "contents")?;
            Ok(Execution {
                stdout: "sensitive-value\nlogged".into(),
                ..success(vec![observe(root, "out", Access::Write)?])
            })
        } else {
            Ok(success(vec![observe(root, "out", Access::Read)?]))
        }
    };
    let cold = run_with(dir.path(), &state, &config(), &graph, &[], &execute)?;
    assert_eq!(cold["conditional"], json!(["gen", "test"]));
    assert!(!cold.to_string().contains("logged"));
    let saved = Store::open(&state)?.attempts(cold["runId"].as_str().unwrap())?;
    assert!(saved[0].stdout.contains("logged") && !saved[0].stdout.contains("sensitive-value"));
    graph.tasks[0].env.insert("LOG".into(), "new-value".into());
    graph.tasks[0].tags.push("display".into());
    fs::remove_file(dir.path().join("out"))?;
    let warm = run_with(dir.path(), &state, &config(), &graph, &[], &|_, _, _, _| {
        bail!("unexpected execution")
    })?;
    assert_eq!(warm["attempts"][1]["cache"], "hit");
    assert_eq!(fs::read_to_string(dir.path().join("out"))?, "contents");
    for warning in [
        Config {
            missing_dependency: Policy::Warn,
            ..config()
        },
        Config {
            double_write: Policy::Warn,
            ..config()
        },
    ] {
        let bypass = run_with(dir.path(), &state, &warning, &graph, &[], &execute)?;
        assert!(
            bypass["attempts"]
                .as_array()
                .unwrap()
                .iter()
                .all(|a| a["cache"] == "bypass")
        );
    }
    graph.tasks[0].ignore_env.clear();
    let warning = Config {
        missing_dependency: Policy::Warn,
        ..config()
    };
    run_with(dir.path(), &state, &warning, &graph, &[], &execute)?;
    let strict = run_with(dir.path(), &state, &config(), &graph, &[], &execute)?;
    assert_eq!(strict["conditional"], json!([]));
    assert!(
        strict["attempts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["cache"] == "miss")
    );
    Ok(())
}

#[test]
fn task_01_rechecks_cached_listing_and_prior_writers() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    fs::create_dir(dir.path().join("files"))?;
    let graph = graph(json!([
        {"id":"a","name":"List","command":["a"]},
        {"id":"b","name":"Generate","command":["b"]},
        {"id":"c","name":"Rewrite","command":["c"]}
    ]));
    let mut config = Config {
        max_parallelism: 1,
        ..config()
    };
    let output = dir.path().join("files/out");
    let execute = |root: &Path, task: &Task, _, _| {
        if task.id == "a" {
            Ok(success(vec![observe(root, "files", Access::Enumerate)?]))
        } else {
            fs::write(&output, "generated")?;
            Ok(success(vec![observe(root, "files/out", Access::Write)?]))
        }
    };
    let invoke = |cfg: &Config, ids: &[&str]| {
        let targets: Vec<_> = ids.iter().map(|s| s.to_string()).collect();
        run_with(dir.path(), &state, cfg, &graph, &targets, &execute)
    };
    invoke(&config, &["a"])?;
    let message = invoke(&config, &["a", "b"]).unwrap_err().to_string();
    assert!(
        message.contains("missing dependency") && message.contains("files/out"),
        "{message}"
    );
    let db = Store::open(&state)?;
    let failed = db.runs("test", 1, None)?.remove(0);
    assert_eq!(db.attempts(&failed.id)?[0].cache, "hit");
    assert_eq!(invoke(&config, &["b"])?["attempts"][0]["cache"], "miss");
    let error = invoke(&config, &["a"]).unwrap_err().to_string();
    assert!(
        error.contains("missing dependency") && error.contains("prior write"),
        "{error}"
    );
    config.missing_dependency = Policy::Warn;
    let warning = invoke(&config, &["a"])?;
    assert_eq!(warning["warnings"].as_array().unwrap().len(), 1);
    fs::write(&output, "edited")?;
    assert!(
        invoke(&config, &["a"])
            .unwrap_err()
            .to_string()
            .contains("stale")
    );
    let error = invoke(&config, &["c"]).unwrap_err().to_string();
    assert!(
        error.contains("double write") && error.contains("files/out"),
        "{error}"
    );
    Ok(())
}

#[test]
fn task_01_retires_obsolete_claims_without_overwriting_other_views() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let root = &dir.path().join("root");
    let other = &dir.path().join("other");
    for view in [root, other] {
        fs::create_dir_all(view.join("out"))?;
        fs::write(view.join("source"), "first")?;
    }
    let mut graph = graph(json!([
        {"id":"bundle","name":"Bundle","command":["build"]},
        {"id":"list","name":"List","command":["list"],"deps":["bundle"]}
    ]));
    let execute = |root: &Path, task: &Task, _, _| {
        if task.id == "list" {
            return Ok(success(vec![observe(root, "out", Access::Enumerate)?]));
        }
        let path = format!("out/{}.js", fs::read_to_string(root.join("source"))?);
        fs::write(root.join(&path), "generated")?;
        Ok(success(vec![
            observe(root, "source", Access::Read)?,
            observe(root, &path, Access::Write)?,
        ]))
    };
    run_with(root, &state, &config(), &graph, &[], &execute)?;
    fs::write(other.join("out/first.js"), "local edit")?;
    let error = run_with(other, &state, &config(), &graph, &[], &execute).unwrap_err();
    assert!(error.to_string().contains("conflict"), "{error}");
    assert_eq!(fs::read(other.join("out/first.js"))?, b"local edit");
    fs::remove_file(other.join("out/first.js"))?;
    run_with(other, &state, &config(), &graph, &[], &|_, _, _, _| {
        bail!("expected replay")
    })?;
    fs::remove_file(root.join("out/first.js"))?;
    fs::write(root.join("source"), "second")?;
    run_with(root, &state, &config(), &graph, &[], &execute)?;
    fs::remove_file(root.join("out/second.js"))?;
    graph.tasks[0].id = "replacement".into();
    graph.tasks[1].deps = vec!["replacement".into()];
    run_with(root, &state, &config(), &graph, &[], &execute)?;
    graph.tasks[1].deps.clear();
    let error = run_with(root, &state, &config(), &graph, &["list".into()], &execute).unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("missing dependency")
            && message.contains("replacement")
            && message.contains("out/second.js"),
        "{message}"
    );
    assert_eq!(fs::read(other.join("out/first.js"))?, b"generated");
    Ok(())
}

#[test]
fn task_01_only_retries_safe_resource_failures() -> Result<()> {
    let dir = tempdir_in(".")?;
    let graph = graph(json!([
        {"id":"a","name":"A","command":["a"]},
        {"id":"b","name":"B","command":["b"],"deps":["a"]}
    ]));
    for mode in ["recover", "exhaust", "partial", "command", "lost"] {
        let state = dir.path().join(mode);
        let calls = AtomicUsize::new(0);
        let result = run_with(
            dir.path(),
            &state,
            &config(),
            &graph,
            &[],
            &|root, task, cpu, memory| {
                let call = calls.fetch_add(1, SeqCst);
                if mode == "lost" {
                    bail!("lost observation");
                }
                if call > 0 && mode == "recover" {
                    if task.id == "a" {
                        ensure!((cpu, memory) == (2, 2048), "reservation did not grow");
                    }
                    return Ok(success(vec![]));
                }
                let mut writes = vec![];
                if mode == "partial" {
                    fs::write(root.join("partial-output"), "incomplete")?;
                    writes.push(observe(root, "partial-output", Access::Write)?);
                }
                Ok(Execution {
                    exit_code: 137,
                    resource_failure: mode != "command",
                    ..success(writes)
                })
            },
        );
        let db = Store::open(&state)?;
        let run = db.runs("test", 1, None)?.remove(0);
        let attempts = db.attempts(&run.id)?;
        assert_eq!(attempts[0].state, "failed");
        let pressure = db.history("test")?["a"].pressure_mib;
        assert_eq!(
            pressure,
            match mode {
                "exhaust" => 2048,
                "recover" | "partial" => 1024,
                _ => 0,
            }
        );
        if mode == "recover" {
            assert_eq!(result?["state"], "succeeded");
            assert_eq!(attempts[1].attempt, 2);
            assert_eq!(attempts[2].task_id, "b");
            let bypass = Config {
                missing_dependency: Policy::Warn,
                ..config()
            };
            run_with(
                dir.path(),
                &state,
                &bypass,
                &graph,
                &["a".into()],
                &|_, _, _, memory| {
                    ensure!(
                        memory == 2048,
                        "next run repeated a known insufficient reservation"
                    );
                    Ok(success(vec![]))
                },
            )?;
        } else {
            assert!(result.unwrap_err().to_string().contains("task a"));
            assert_eq!(run.state, "failed");
            assert_eq!(calls.load(SeqCst), if mode == "exhaust" { 2 } else { 1 });
            assert!(attempts.iter().all(|a| a.task_id == "a"));
        }
    }
    Ok(())
}
