use std::path::Path;

use serde_json::{from_value, json};
use tempfile::tempdir_in;

use super::*;
use crate::model::{Config, Graph};
use crate::task_01_engine::{run_monitored, tests::success};

#[test]
fn task_02_guest_resource_counters() -> Result<()> {
    assert_eq!(busy_ticks("cpu  10 5 20 500 50 1 2 90 8 4")?, 38);
    assert_eq!(busy_ticks("cpu  10 5 20 600 45 1 2 99 9 5")?, 38);
    for line in ["cpu0 1 1 1 1 1 1 1 1", "cpu 1 2", "cpu 1 2 3 -1 5 6 7 8"] {
        assert!(busy_ticks(line).is_err());
    }
    let info = "MemTotal: 8192 kB\nMemFree: 500 kB\nMemAvailable: 3000 kB\n";
    assert_eq!(used_memory(info.as_bytes())?, 5192);
    for invalid in [
        "MemTotal: 2 kB\nMemAvailable: 3 kB",
        "MemTotal: 2 kB\nMemFree: 1 kB",
        "MemTotal: 2 kB\nMemAvailable: 1 MB",
    ] {
        assert!(used_memory(invalid.as_bytes()).is_err());
    }
    Ok(())
}

fn source() -> Result<Option<Source>> {
    Ok(Some(Source {
        initial: Reading {
            busy: 1_000,
            memory_kib: 4_000,
        },
        hz: 250,
        read: || {
            Ok(Reading {
                busy: 1_005,
                memory_kib: 4_100,
            })
        },
    }))
}

fn endpoints(state: &Path, id: &str) -> Result<()> {
    let reader = Store::open(state)?;
    let run = reader.run(id)?;
    let events = reader.events(id, 0, 1000)?;
    assert!(
        events
            .iter()
            .enumerate()
            .all(|(n, event)| event.sequence == n as u64 + 1)
    );
    let points: Vec<_> = events
        .iter()
        .filter(|event| event.kind == "guestResource")
        .collect();
    assert!(points.len() >= 2);
    assert!(
        points
            .iter()
            .all(|point| point.attempt.is_none() && point.task_id.is_none())
    );
    assert_eq!(points[0].elapsed_ms, 0);
    assert_eq!(points[0].data, json!({"cpuMs":0,"memoryKiB":4000}));
    let last = points.last().unwrap();
    assert_eq!(last.data, json!({"cpuMs":20,"memoryKiB":4100}));
    assert_eq!(last.elapsed_ms, run.finished_ms.unwrap() - run.started_ms);
    assert_eq!(events.last().unwrap().kind, "finished");
    assert_eq!(last.sequence + 1, events.last().unwrap().sequence);
    Ok(())
}

#[test]
fn task_02_guest_resource_spans_idle_cache_and_failure() -> Result<()> {
    let dir = tempdir_in(".")?;
    let root = dir.path();
    let state = root.join("state");
    let config: Config = from_value(json!({"version":1,"project":"web"}))?;
    let mut graph: Graph = from_value(json!({"version":1,"tasks":[
        {"id":"build","name":"Build","command":["build"],"env":{"TOKEN":"private"}}
    ]}))?;
    let cold = run_monitored(
        root,
        &state,
        &config,
        &graph,
        &[],
        &|| {
            let reader = Store::open(&state)?;
            let run = reader.runs("web", 1, None)?.remove(0);
            let start = Instant::now();
            loop {
                let events = reader.events(&run.id, 0, 100)?;
                if events
                    .iter()
                    .filter(|event| event.kind == "guestResource")
                    .count()
                    >= 2
                {
                    break;
                }
                ensure!(
                    start.elapsed() < Duration::from_secs(3),
                    "missing live guest reading"
                );
                thread::sleep(Duration::from_millis(10));
            }
            ensure!(
                reader.run(&run.id)?.state == "running",
                "not a live reading"
            );
            Ok(Box::new(|_, _, _| Ok(success(vec![]))))
        },
        source,
    )?;
    endpoints(&state, cold["runId"].as_str().unwrap())?;
    let warm = run_monitored(
        root,
        &state,
        &config,
        &graph,
        &[],
        &|| anyhow::bail!("unexpected execution"),
        source,
    )?;
    assert_eq!(warm["attempts"][0]["cache"], "hit");
    endpoints(&state, warm["runId"].as_str().unwrap())?;
    graph.tasks[0].command.push("fail".into());
    let failed = run_monitored(
        root,
        &state,
        &config,
        &graph,
        &[],
        &|| anyhow::bail!("observer unavailable"),
        source,
    );
    assert!(
        failed
            .unwrap_err()
            .to_string()
            .contains("observer unavailable")
    );
    let failed = Store::open(&state)?.runs("web", 1, None)?.remove(0);
    assert_eq!(failed.state, "failed");
    endpoints(&state, &failed.id)
}

#[test]
fn task_02_guest_resource_loss_has_no_fabricated_tail() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let config = from_value(json!({"version":1,"project":"web"}))?;
    let graph = Graph {
        version: 1,
        tasks: vec![],
    };
    let result = run_monitored(
        dir.path(),
        &state,
        &config,
        &graph,
        &[],
        &|| unreachable!(),
        || {
            Ok(Some(Source {
                initial: Reading {
                    busy: 100,
                    memory_kib: 4100,
                },
                hz: 100,
                read: || {
                    Ok(Reading {
                        busy: 99,
                        memory_kib: 4000,
                    })
                },
            }))
        },
    )?;
    assert!(
        result["warnings"][0]
            .as_str()
            .unwrap()
            .contains("counter decreased")
    );
    let events = Store::open(&state)?.events(result["runId"].as_str().unwrap(), 0, 100)?;
    assert_eq!(
        events.iter().filter(|e| e.kind == "guestResource").count(),
        1
    );
    assert!(events.iter().any(|e| e.kind == "guestResourceUnavailable"));
    assert_eq!(events.last().unwrap().kind, "finished");
    Ok(())
}
