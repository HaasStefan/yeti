use std::collections::BTreeMap;
use std::fs;

use anyhow::{Result, bail};
use serde_json::{from_value, json};
use tempfile::tempdir_in;
use yeti_task::model::{Access, Config, Graph, Observation, Policy};
use yeti_task::task_01_engine::{Evidence, GuestIdentity, Identities};
use yeti_task::task_05_cache::observe;

fn graph() -> Graph {
    from_value(json!({"version":1,"tasks":[
        {"id":"gen","name":"Generate","command":["generate"],"env":{"LOG":"quiet"},"ignoreEnv":["LOG"]},
        {"id":"build","name":"Build","command":["compile"],"deps":["gen"]},
        {"id":"test","name":"Test","command":["test"],"deps":["build"]},
        {"id":"other","name":"Other","command":["other"]}
    ]})).unwrap()
}

#[test]
fn ci_01_guest_identity_scopes_transitive_keys() -> Result<()> {
    let guest = GuestIdentity {
        image: "a".repeat(64),
        kernel: "6.12.1".into(),
        arch: "x86_64".into(),
        tools: "b".repeat(64),
        workspace: "/workspace".into(),
        fspy: "c".repeat(64),
    };
    let mut graph = graph();
    let keys = Identities::for_guest(&graph, &guest)?;
    assert!(keys.conditional.contains("test"));
    assert!(!keys.conditional.contains("other"));
    assert_ne!(keys.weak, Identities::build(&graph)?.weak);
    graph.tasks[0].tags.push("display".into());
    graph.tasks[0].env.insert("LOG".into(), "verbose".into());
    let peer: GuestIdentity = from_value(json!(guest))?;
    guest.verify(&peer)?;
    assert_eq!(keys.weak, Identities::for_guest(&graph, &peer)?.weak);
    for (field, value) in [
        ("image", "d".repeat(64)),
        ("kernel", "6.12.2".into()),
        ("arch", "aarch64".into()),
        ("tools", "e".repeat(64)),
        ("fspy", "f".repeat(64)),
    ] {
        let mut changed = json!(guest);
        changed[field] = json!(value);
        let changed = from_value(changed)?;
        assert!(guest.verify(&changed).is_err());
        assert_ne!(
            keys.weak["test"],
            Identities::for_guest(&graph, &changed)?.weak["test"]
        );
    }
    graph.tasks[0].ignore_env.clear();
    let strict = Identities::for_guest(&graph, &guest)?;
    assert_ne!(keys.weak["test"], strict.weak["test"]);
    assert_eq!(keys.weak["other"], strict.weak["other"]);
    let wrong_root = GuestIdentity {
        workspace: "/checkout".into(),
        ..guest
    };
    assert!(Identities::for_guest(&graph, &wrong_root).is_err());
    Ok(())
}

#[test]
fn ci_01_peer_evidence_rechecks_late_writers() -> Result<()> {
    let root = tempdir_in(".")?;
    let config = from_value(json!({"version":1,"project":"web"}))?;
    let graph = graph();
    let mut index = Evidence::new(&config, &graph, BTreeMap::new())?;
    let listing = observe(root.path(), ".", Access::Enumerate)?;
    index.check("other", &[listing], |_, _| unreachable!())?;
    fs::write(root.path().join("out"), "generated")?;
    let write = observe(root.path(), "out", Access::Write)?;
    let writes = std::slice::from_ref(&write);
    let error = index
        .check("gen", writes, |_, _| unreachable!())
        .unwrap_err()
        .to_string();
    for field in ["missing dependency", "out", "gen", "other", "enumerate"] {
        assert!(error.contains(field), "{error}");
    }
    let mut index = Evidence::new(&config, &graph, BTreeMap::new())?;
    let mut expired = index.clone();
    expired.check("other", writes, |_, _| unreachable!())?;
    drop(expired);
    index.check("gen", writes, |_, _| unreachable!())?;
    let read = observe(root.path(), "out", Access::Read)?;
    index.check("test", &[read], |_, _| unreachable!())?;
    let error = index
        .check("other", writes, |_, _| unreachable!())
        .unwrap_err()
        .to_string();
    assert!(error.contains("double write"), "{error}");
    Ok(())
}

#[test]
fn ci_01_peer_overwrites_require_dependency_order() -> Result<()> {
    let root = tempdir_in(".")?;
    let config = from_value(json!({"version":1,"project":"web","doubleWrite":"warn"}))?;
    let mut graph = graph();
    graph.tasks[3].deps.push("gen".into());
    let mut index = Evidence::new(&config, &graph, BTreeMap::new())?;
    let absent = observe(root.path(), "out", Access::Absent)?;
    fs::write(root.path().join("out"), "initial")?;
    let generated = observe(root.path(), "out", Access::Write)?;
    index.check("gen", &[absent, generated], |_, _| unreachable!())?;
    let mut with_sibling_reader = index.clone();
    let read = observe(root.path(), "out", Access::Read)?;
    with_sibling_reader.check("other", &[read], |_, _| unreachable!())?;
    for id in ["build", "test"] {
        let before = observe(root.path(), "out", Access::Read)?;
        fs::write(root.path().join("out"), id)?;
        let after = observe(root.path(), "out", Access::Write)?;
        let observations = [before, after];
        index.check(id, &observations, |_, _| unreachable!())?;
        if id == "build" {
            let error = with_sibling_reader
                .check(id, &observations, |_, _| unreachable!())
                .unwrap_err();
            assert!(error.to_string().contains("missing dependency"), "{error}");
        }
    }
    assert_eq!(index.warnings().len(), 3);
    assert!(
        index
            .warnings()
            .iter()
            .all(|warning| warning.contains("double write"))
    );
    let write = observe(root.path(), "out", Access::Write)?;
    let error = index
        .check("other", &[write], |_, _| unreachable!())
        .unwrap_err();
    assert!(
        error.to_string().contains("unordered double write"),
        "{error}"
    );
    Ok(())
}

#[test]
fn ci_01_peer_evidence_rejects_invalid_and_stale_claims_even_in_warning_mode() -> Result<()> {
    let mut config: Config = from_value(json!({"version":1,"project":"web"}))?;
    config.missing_dependency = Policy::Warn;
    let graph = graph();
    let prior = BTreeMap::from([("out".to_string(), "gen".to_string())]);
    let mut index = Evidence::new(&config, &graph, prior)?;
    assert!(index.check("unknown", &[], |_, _| Ok(())).is_err());
    for (path, digest) in [
        ("../out", Some("a".repeat(64))),
        ("out", None),
        ("out", Some("wrong".into())),
    ] {
        let obs = Observation {
            path: path.into(),
            kind: Access::Read,
            digest,
        };
        assert!(index.check("test", &[obs], |_, _| unreachable!()).is_err());
    }
    let probe = Observation {
        path: "out".into(),
        kind: Access::Absent,
        digest: None,
    };
    let error = index
        .check("other", &[probe], |path, writer| {
            assert_eq!((path, writer), ("out", "gen"));
            bail!("incompatible producer")
        })
        .unwrap_err();
    assert!(error.to_string().contains("stale"));
    assert!(index.warnings().is_empty());
    Ok(())
}
