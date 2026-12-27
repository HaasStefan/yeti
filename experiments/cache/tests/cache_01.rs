use anyhow::Result;
use cache_01::{Inputs, Manifest, digest};
use serde_json::json;
use std::env;
use std::fs;
use std::process::Command;
use yeti_bench::{Fixture, Method, Profile, Stage, output};

#[test]
fn cache_01_requires_complete_manifest_and_cold_digest() -> Result<()> {
    let root = env::current_dir()?.join(format!("cache-01-test-{}", std::process::id()));
    fs::create_dir(&root)?;
    let repo = root.join("repo");
    fs::create_dir(&repo)?;
    let fixture = Fixture {
        root: root.clone(),
        profile: Profile::Smoke,
        method: Method::Git,
        count: 2,
    };
    let seed = fixture.run(Stage::Initial, &[], || Ok(()))?;
    let files = root.join("set/files");
    fs::create_dir_all(&files)?;
    let bench = files.join("bench");
    let version = output(Command::new("rustc").arg("-vV"))?;
    let target = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .unwrap();
    output(
        Command::new("rustc")
            .current_dir(&repo)
            .args(["main.rs", "-Copt-level=0", "-o"])
            .arg(&bench),
    )?;
    assert_eq!(output(&mut Command::new(&bench))?, "PERF-01:0\n");
    let inputs = Inputs {
        commit: seed.commit,
        tree: output(Command::new("git").current_dir(repo).args(["write-tree"]))?
            .trim()
            .into(),
        nixpkgs: "local-test".into(),
        target: target.into(),
        compiler: "rustc".into(),
        compiler_version: version,
        linker: "cc".into(),
        opt_level: 0,
        dependencies: [],
        entry: "main.rs".into(),
    };
    let trusted = Manifest {
        inputs: inputs.clone(),
        bench_sha256: digest(&bench)?,
    };
    let set = root.join("set");
    let record = set.join("manifest.json");
    assert!(!trusted.accepts(&inputs, &set)?);
    let canonical = serde_json::to_vec(&trusted)?;
    fs::write(&record, &canonical)?;
    assert!(trusted.accepts(&inputs, &set)?);
    let mut changed = inputs.clone();
    changed.opt_level = 2;
    assert!(!trusted.accepts(&changed, &set)?);
    for field in json!(inputs).as_object().unwrap().keys() {
        let mut incomplete = json!(trusted);
        incomplete["inputs"].as_object_mut().unwrap().remove(field);
        fs::write(&record, serde_json::to_vec(&incomplete)?)?;
        assert!(!trusted.accepts(&inputs, &set)?, "missing {field}");
    }
    fs::write(&record, canonical)?;
    fs::write(&bench, b"not a program")?;
    assert!(!trusted.accepts(&inputs, &set)?);
    let forged = Manifest {
        inputs: inputs.clone(),
        bench_sha256: digest(&bench)?,
    };
    fs::write(&record, serde_json::to_vec(&forged)?)?;
    assert!(!trusted.accepts(&inputs, &set)?);
    fs::remove_dir_all(root)?;
    Ok(())
}
