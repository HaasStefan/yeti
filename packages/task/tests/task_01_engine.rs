use std::fs::File;
use std::io::ErrorKind;

use anyhow::Result;
use fs2::FileExt;
use serde_json::{from_value, json};
use tempfile::tempdir_in;
use yeti_task::model::{Config, Graph, Run};
use yeti_task::task_01_engine::run;
use yeti_task::task_05_history::Store;

#[test]
fn task_01_exclusive_run_and_recovery() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let store = Store::open(&state)?;
    let config: Config = from_value(json!({"version":1,"project":"test"}))?;
    let graph: Graph = from_value(json!({"version":1,"tasks":[{
        "id":"build","name":"Build","command":["make"],"cpu":3
    }]}))?;
    store.begin(&Run {
        id: "abandoned".into(),
        project: config.project.clone(),
        revision: "abc".into(),
        state: "running".into(),
        started_ms: 123,
        finished_ms: None,
        graph: graph.clone(),
    })?;
    let lock = File::create(state.join("run.lock"))?;
    lock.try_lock_exclusive()?;
    let error = run(dir.path(), &state, &config, &graph, &[]).unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        ErrorKind::WouldBlock
    );
    assert_eq!(store.run("abandoned")?.state, "running");
    drop(lock);
    let error = run(dir.path(), &state, &config, &graph, &[])
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("build") && error.contains("3 CPU"),
        "{error}"
    );
    assert_eq!(store.run("abandoned")?.state, "interrupted");
    let latest = store.runs(&config.project, 1, None)?.remove(0);
    assert_eq!(latest.state, "failed");
    assert!(store.attempts(&latest.id)?.is_empty());
    assert!(error.contains(&latest.id));
    Ok(())
}

#[test]
fn task_01_unavailable_command_never_releases_dependents() -> Result<()> {
    let dir = tempdir_in(".")?;
    let state = dir.path().join("state");
    let config: Config = from_value(json!({"version":1,"project":"test"}))?;
    let graph: Graph = from_value(json!({"version":1,"tasks":[
        {"id":"build","name":"Build","command":["./does-not-exist"],"env":{"TOKEN":"hidden-value"}},
        {"id":"check","name":"Check","command":["./must-not-run"],"deps":["build"]}
    ]}))?;
    let error = run(dir.path(), &state, &config, &graph, &["check".into()])
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("build") && !error.contains("hidden-value"),
        "{error}"
    );
    let store = Store::open(&state)?;
    let failed = store.runs(&config.project, 1, None)?.remove(0);
    assert_eq!(failed.state, "failed");
    let attempts = store.attempts(&failed.id)?;
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].task_id, "build");
    assert_eq!(attempts[0].state, "failed");
    assert!(attempts[0].end_ms.is_some());
    Ok(())
}
