use std::collections::BTreeMap;

use anyhow::Result;
use serde_json::{from_value, json};
use yeti_ci::ci_01_contract::{BlobRef, Change, ChangeKind, CiConfig, Manifest};
use yeti_ci::ci_01_orchestrator::Plan;
use yeti_task::model::{Attempt, Graph, Policy};

fn graph() -> Graph {
    from_value(json!({"version":1,"tasks":[
        {"id":"build","name":"Build","command":["build"],"deps":["y","x"]},
        {"id":"y","name":"Y","command":["y"],"deps":["z"]},
        {"id":"other","name":"Other","command":["other"]},
        {"id":"x","name":"X","command":["x"],"deps":["z"]},
        {"id":"z","name":"Z","command":["z"]}
    ]}))
    .unwrap()
}

fn settings() -> CiConfig {
    CiConfig::parse(br#"{"version":1,"reserveCpu":1,"reserveMemoryMiB":256,"shareable":["other"]}"#)
        .unwrap()
}

#[test]
fn ci_01_orchestrator_resolves_full_graph_before_selection() -> Result<()> {
    let config = settings();
    let target = ["build".into()];
    let selected = Plan::resolve(graph(), &config, &target)?;
    let ids: Vec<_> = selected
        .selected()
        .tasks
        .iter()
        .map(|task| task.id.as_str())
        .collect();
    assert_eq!(ids, ["build", "x", "y", "z"]);
    let mut reordered = graph();
    reordered.tasks[0].deps.reverse();
    reordered.tasks.reverse();
    let all = Plan::resolve(reordered, &config, &[])?;
    assert_eq!(all.selected().tasks.len(), 5);
    assert_eq!(all.graph_digest(), selected.graph_digest());
    let mut changed = graph();
    changed.tasks[2].command.push("updated".into());
    assert_ne!(
        Plan::resolve(changed.clone(), &config, &target)?.graph_digest(),
        selected.graph_digest()
    );
    changed.tasks[2].deps.push("missing".into());
    assert!(Plan::resolve(changed, &config, &target).is_err());
    let mut bad = settings();
    bad.repeatable.push("missing".into());
    assert!(Plan::resolve(graph(), &bad, &target).is_err());
    assert!(Plan::resolve(graph(), &config, &["missing".into()]).is_err());
    Ok(())
}

fn directory(path: &str) -> Manifest {
    Manifest {
        changes: vec![Change {
            path: path.into(),
            kind: ChangeKind::Directory,
            mode: 0o755,
            blob: None,
        }],
    }
}

#[test]
fn ci_01_orchestrator_transfers_only_complete_predecessors() -> Result<()> {
    let plan = Plan::resolve(graph(), &settings(), &[])?;
    let mut outputs = BTreeMap::from([
        ("x".into(), directory("dist/x")),
        ("y".into(), directory("dist/y")),
        ("other".into(), directory("unrelated")),
    ]);
    assert!(plan.inputs("build", &outputs).is_err());
    outputs.insert("z".into(), directory("dist"));
    let inputs = plan.inputs("build", &outputs)?;
    let paths: Vec<_> = inputs
        .changes
        .iter()
        .map(|change| change.path.as_str())
        .collect();
    assert_eq!(paths, ["dist", "dist/x", "dist/y"]);
    outputs.insert("x".into(), directory("dist/y"));
    assert!(plan.inputs("build", &outputs).is_err());
    outputs.insert("x".into(), directory("../outside"));
    assert!(plan.inputs("build", &outputs).is_err());
    Ok(())
}

#[test]
fn ci_01_orchestrator_orders_warning_writers() -> Result<()> {
    let graph: Graph = from_value(json!({"version":1,"tasks":[
        {"id":"gen","name":"Generate","command":["gen"]},
        {"id":"mid","name":"Check","command":["check"],"deps":["gen"]},
        {"id":"fmt","name":"Format","command":["fmt"],"deps":["mid"]},
        {"id":"other","name":"Verify","command":["verify"],"deps":["gen","fmt"]}
    ]}))?;
    let file = |bytes: &[u8]| Manifest {
        changes: vec![Change {
            path: "out".into(),
            kind: ChangeKind::File,
            mode: 0o644,
            blob: Some(BlobRef::new(bytes)),
        }],
    };
    let mut outputs = BTreeMap::from([
        ("fmt".into(), file(b"formatted")),
        ("mid".into(), Manifest::default()),
        ("gen".into(), file(b"generated")),
    ]);
    let strict = Plan::resolve(graph.clone(), &settings(), &[])?;
    assert!(
        strict
            .inputs("other", &outputs)
            .unwrap_err()
            .to_string()
            .contains("double write at out")
    );
    let warn = strict.with_double_write(Policy::Warn);
    assert_eq!(warn.inputs("fmt", &outputs)?, file(b"generated"));
    assert_eq!(warn.inputs("other", &outputs)?, file(b"formatted"));
    let mut competing = graph;
    competing.tasks[2].deps.clear();
    let unordered = Plan::resolve(competing, &settings(), &[])?.with_double_write(Policy::Warn);
    assert!(
        unordered
            .inputs("other", &outputs)
            .unwrap_err()
            .to_string()
            .contains("declare a dependency")
    );
    outputs.insert("mid".into(), directory("out/child"));
    assert!(
        warn.inputs("other", &outputs)
            .unwrap_err()
            .to_string()
            .contains("compatible parent")
    );
    Ok(())
}

fn attempt(id: &str, number: u32, start: u64, end: u64, success: bool) -> Attempt {
    from_value(json!({
        "runId":"run","taskId":id,"attempt":number,
        "state":if success {"succeeded"} else {"failed"},
        "startMs":start,"endMs":end,"cpuMs":0,"peakKiB":0,"cache":"miss","stdout":"","stderr":""
    }))
    .unwrap()
}

#[test]
fn ci_01_orchestrator_times_retry_chains() -> Result<()> {
    let plan = Plan::resolve(graph(), &settings(), &["build".into()])?;
    let attempts = [
        attempt("build", 1, 80, 85, true),
        attempt("x", 1, 10, 50, true),
        attempt("y", 1, 10, 40, false),
        attempt("y", 2, 50, 70, true),
        attempt("z", 1, 0, 10, true),
        attempt("other", 1, 0, 200, true),
    ];
    assert_eq!(plan.critical_chain_ms(&attempts), 65);
    Ok(())
}
