use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use anyhow::Result;
use serde_json::json;
use tempfile::{TempDir, tempdir_in};
use yeti_task::model::{Access, Task};
use yeti_task::task_05_cache::{
    Blobs, Cache, Manifest, Pending, collect_changes, observe, observe_ci, replay_changes, weak,
};

fn task() -> Task {
    serde_json::from_value(json!({
        "id":"web:compile", "name":"Run private compiler", "command":["/guest/bin/compiler"],
        "env":{"TOKEN":"secret-value","LOG":"debug"}, "ignoreEnv":["LOG"],
        "ignorePaths":["logs/*"]
    }))
    .unwrap()
}

fn workspace() -> Result<TempDir> {
    let dir = tempdir_in(".")?;
    fs::create_dir(dir.path().join("logs"))?;
    fs::write(dir.path().join("logs/note"), "details")?;
    fs::write(dir.path().join("source"), "source")?;
    fs::write(dir.path().join("old"), "remove")?;
    Ok(dir)
}

fn build(cache: &Cache, root: &Path, unobserved: bool) -> Result<Pending> {
    let task = task();
    let mut evidence = vec![
        observe(root, "source", Access::Read)?,
        observe(root, "logs/note", Access::Read)?,
        observe(root, "old", Access::Read)?,
        observe(root, "optional", Access::Absent)?,
        observe(root, ".", Access::Enumerate)?,
    ];
    fs::create_dir(root.join("dist"))?;
    fs::write(root.join("dist/a"), "compiled bytes")?;
    fs::write(root.join("dist/b"), "compiled bytes")?;
    fs::set_permissions(root.join("dist/b"), fs::Permissions::from_mode(0o755))?;
    fs::remove_file(root.join("old"))?;
    if unobserved {
        fs::write(root.join("untracked"), "unexpected listing member")?;
    }
    for path in ["dist", "dist/a", "dist/b"] {
        evidence.push(observe(root, path, Access::Write)?);
    }
    evidence.push(observe(root, "old", Access::Delete)?);
    cache.stage_task(root, &weak(&task, "guest-v1")?, &task, &evidence)
}

fn exported(unobserved: bool) -> Result<(Manifest, Blobs)> {
    let state = tempdir_in(".")?;
    let source = workspace()?;
    build(
        &Cache::open(state.path(), "web")?,
        source.path(),
        unobserved,
    )?
    .export()
}

#[test]
fn ci_01_cache_manifest_roundtrip() -> Result<()> {
    let (manifest, blobs) = exported(false)?;
    let json = serde_json::to_string(&manifest)?;
    for private in [
        "secret-value",
        "TOKEN",
        "guest-v1",
        "/guest",
        "compiled bytes",
        "Run private compiler",
    ] {
        assert!(!json.contains(private));
    }
    assert_eq!(manifest.blob_sizes()?.len(), 1);
    assert_eq!(blobs.len(), 1);
    let state = tempdir_in(".")?;
    let target = workspace()?;
    let root = target.path();
    fs::write(root.join("logs/note"), "other diagnostic bytes")?;
    let cache = Cache::open_for(state.path(), "web", root)?;
    let key = weak(&task(), "guest-v1")?;
    assert_eq!(
        cache.preflight(root, &key, &task(), &manifest)?,
        manifest.blob_sizes()?
    );
    let import = || {
        cache.import(
            root,
            &key,
            &task(),
            serde_json::from_str(&json)?,
            blobs.clone(),
        )
    };
    assert!(cache.publish(vec![import()?.into_pending()]).is_err());
    let hit = import()?;
    assert_eq!(hit.observations, manifest.observations()?);
    assert!(
        hit.observations
            .iter()
            .any(|o| o.path == "old" && o.kind == Access::Delete)
    );
    assert!(!root.join("dist").exists());
    assert!(cache.lookup(root, &key)?.is_none());
    cache.replay(root, &hit)?;
    assert!(cache.writers()?.is_empty());
    assert_eq!(cache.inventory(0, 10)?["entryCount"], 0);
    assert_eq!(fs::read(root.join("dist/b"))?, b"compiled bytes");
    assert_eq!(
        fs::metadata(root.join("dist/b"))?.permissions().mode() & 0o777,
        0o755
    );
    assert!(!root.join("old").exists());
    assert_eq!(hit.export()?, (manifest.clone(), blobs.clone()));
    cache.publish(vec![hit.into_pending()])?;
    cache.verify_writer(root, "dist/b", &key)?;
    let fresh = workspace()?;
    let local = Cache::open_for(state.path(), "web", fresh.path())?;
    let found = local.lookup(fresh.path(), &key)?.unwrap();
    assert_eq!(found.export()?, (manifest, blobs));
    Ok(())
}

#[test]
fn ci_01_cache_rejects_changed_inputs_and_policy() -> Result<()> {
    let (manifest, blobs) = exported(false)?;
    let target = workspace()?;
    let state = tempdir_in(".")?;
    let root = target.path();
    let key = weak(&task(), "guest-v1")?;
    let cache = Cache::open_for(state.path(), "web", root)?;
    let import =
        |task: &Task, key: &str| cache.import(root, key, task, manifest.clone(), blobs.clone());
    let mut changed = task();
    changed.ignore_paths.clear();
    assert!(import(&changed, &key).is_err());
    changed = task();
    changed.id = "another".into();
    assert!(import(&changed, &key).is_err());
    assert!(import(&task(), &weak(&task(), "guest-v2")?).is_err());
    assert!(
        Cache::open(state.path(), "foreign")?
            .import(root, &key, &task(), manifest.clone(), blobs.clone())
            .is_err()
    );
    let hit = import(&task(), &key)?;
    fs::write(root.join("source"), "edited")?;
    assert!(cache.preflight(root, &key, &task(), &manifest).is_err());
    assert!(import(&task(), &key).is_err());
    assert!(cache.replay(root, &hit).is_err());
    fs::write(root.join("source"), "source")?;
    fs::write(root.join("old"), "private edit")?;
    assert!(import(&task(), &key).is_err());
    fs::write(root.join("old"), "remove")?;
    fs::write(root.join("optional"), "present")?;
    assert!(import(&task(), &key).is_err());
    assert!(!root.join("dist").exists());
    assert!(cache.writers()?.is_empty());
    Ok(())
}

#[test]
fn ci_01_cache_rejects_corrupt_transfers_and_invalid_evidence() -> Result<()> {
    let (manifest, blobs) = exported(false)?;
    let target = workspace()?;
    let state = tempdir_in(".")?;
    let cache = Cache::open_for(state.path(), "web", target.path())?;
    let key = weak(&task(), "guest-v1")?;
    let import = |m, b| cache.import(target.path(), &key, &task(), m, b);
    let mut damaged = manifest.clone();
    damaged.changes[0].mode ^= 1;
    assert!(import(damaged, blobs.clone()).is_err());
    let mut changed = blobs.clone();
    changed.values_mut().next().unwrap()[0] ^= 1;
    assert!(import(manifest.clone(), changed).is_err());
    assert!(import(manifest.clone(), Blobs::new()).is_err());
    let (untracked, bytes) = exported(true)?;
    assert!(import(untracked, bytes).is_err());
    symlink("source", target.path().join("dist"))?;
    assert!(import(manifest, blobs).is_err());
    assert_eq!(fs::read(target.path().join("old"))?, b"remove");
    assert!(cache.writers()?.is_empty());
    assert!(observe_ci(target.path(), "dist", Access::Read).is_err());
    assert!(observe_ci(target.path(), ".", Access::Write).is_err());
    assert_eq!(
        observe_ci(target.path(), "source", Access::Read)?,
        observe(target.path(), "source", Access::Read)?
    );
    let link = observe(target.path(), "dist", Access::Write)?;
    assert!(
        cache
            .stage_task(target.path(), &key, &task(), &[link])?
            .export()
            .is_err()
    );
    fs::hard_link(target.path().join("source"), target.path().join("linked"))?;
    assert!(observe_ci(target.path(), "linked", Access::Metadata).is_err());
    let hard = observe(target.path(), "linked", Access::Write)?;
    assert!(
        cache
            .stage_task(target.path(), &key, &task(), &[hard])
            .is_err()
    );
    Ok(())
}

#[test]
fn ci_01_predecessor_delta_is_exact_and_reversible() -> Result<()> {
    let dir = workspace()?;
    let root = dir.path();
    fs::write(root.join("logs/keep"), "unrelated")?;
    let paths = ["dist/a", "dist", "old", "logs"].map(String::from);
    let (before, previous) = collect_changes(root, &paths)?;
    let source = workspace()?;
    fs::remove_file(source.path().join("old"))?;
    fs::create_dir(source.path().join("dist"))?;
    fs::write(source.path().join("dist/a"), "result")?;
    fs::set_permissions(
        source.path().join("logs"),
        fs::Permissions::from_mode(0o700),
    )?;
    let (after, blobs) = collect_changes(source.path(), &paths)?;
    assert!(replay_changes(root, &before, &after, &Blobs::new()).is_err());
    assert!(root.join("old").exists() && !root.join("dist").exists());
    let without_parent = |changes: &[yeti_task::task_05_cache::Change]| {
        changes
            .iter()
            .filter(|c| c.path != "dist")
            .cloned()
            .collect::<Vec<_>>()
    };
    assert!(
        replay_changes(
            root,
            &without_parent(&before),
            &without_parent(&after),
            &blobs
        )
        .is_err()
    );
    assert_eq!(fs::read(root.join("old"))?, b"remove");
    assert!(!root.join("dist").exists());
    replay_changes(root, &before, &after, &blobs)?;
    assert_eq!(collect_changes(root, &paths)?.0, after);
    assert_eq!(fs::read(root.join("logs/keep"))?, b"unrelated");
    assert!(replay_changes(root, &before, &after, &blobs).is_err());
    fs::write(root.join("dist/keep"), "mine")?;
    assert!(replay_changes(root, &after, &before, &previous).is_err());
    assert_eq!(fs::read(root.join("dist/a"))?, b"result");
    assert_eq!(fs::read(root.join("dist/keep"))?, b"mine");
    fs::remove_file(root.join("dist/keep"))?;
    replay_changes(root, &after, &before, &previous)?;
    assert_eq!(collect_changes(root, &paths)?.0, before);
    for path in [".", "../escape", ".git/config", "C:/escape", "/escape"] {
        assert!(collect_changes(root, &[path.into()]).is_err());
    }
    Ok(())
}

#[test]
fn ci_01_publishes_only_verified_final_views() -> Result<()> {
    let state = tempdir_in(".")?;
    let cache = Cache::open(state.path(), "web")?;
    let source = workspace()?;
    let rejected = build(&cache, source.path(), false)?;
    let result = workspace()?;
    let key = weak(&task(), "guest-v1")?;
    assert!(
        cache
            .publish_at(result.path(), vec![rejected], true)
            .is_err()
    );
    assert!(!cache.contains_weak(&key)?);
    build(&cache, result.path(), false)?;
    for enabled in [false, true] {
        let attempt = workspace()?;
        let accepted = build(&cache, attempt.path(), false)?;
        drop(attempt);
        cache.publish_at(result.path(), vec![accepted], enabled)?;
        assert_eq!(cache.contains_weak(&key)?, enabled);
        cache.verify_writer(result.path(), "dist/a", &key)?;
    }
    assert!(
        Cache::open_for(state.path(), "web", source.path())?
            .writers()?
            .is_empty()
    );
    Ok(())
}

#[test]
fn ci_01_ordered_warnings_keep_only_final_writer_evidence() -> Result<()> {
    let state = tempdir_in(".")?;
    let result = workspace()?;
    let root = result.path();
    let cache = Cache::open(state.path(), "web")?;
    let stage = || -> Result<Vec<Pending>> {
        let first = workspace()?;
        let source = first.path();
        let mut inputs = vec![
            observe(source, "source", Access::Read)?,
            observe(source, "old", Access::Read)?,
            observe(source, ".", Access::Enumerate)?,
        ];
        fs::write(source.join("old"), "generated")?;
        fs::write(source.join("unchanged"), "other")?;
        for path in ["old", "unchanged"] {
            inputs.push(observe(source, path, Access::Write)?);
        }
        let generated = cache.stage(source, "first", "generator", &inputs)?;
        let before = observe(source, "old", Access::Read)?;
        fs::remove_file(source.join("old"))?;
        let delete = observe(source, "old", Access::Delete)?;
        let last = cache.stage(source, "last", "cleanup", &[before, delete])?;
        Ok(vec![last, generated])
    };
    let mut owners = BTreeMap::from([
        ("old".to_owned(), "cleanup".to_owned()),
        ("unchanged".to_owned(), "generator".to_owned()),
    ]);
    fs::write(root.join("unchanged"), "other")?;
    assert!(cache.publish_ordered_at(root, stage()?, &owners).is_err());
    fs::remove_file(root.join("old"))?;
    owners.insert("old".into(), "unobserved".into());
    assert!(cache.publish_ordered_at(root, stage()?, &owners).is_err());
    let view = Cache::open_for(state.path(), "web", root)?;
    assert!(view.writers()?.is_empty());
    owners.insert("old".into(), "cleanup".into());
    cache.publish_ordered_at(root, stage()?, &owners)?;
    assert_eq!(view.writers()?, owners);
    view.verify_writer(root, "old", "last")?;
    view.verify_writer(root, "unchanged", "first")?;
    assert_eq!(view.inventory(0, 10)?["entryCount"], 0);
    fs::write(root.join("unexpected"), "new listing member")?;
    assert!(view.verify_writer(root, "unchanged", "first").is_err());
    fs::remove_file(root.join("unexpected"))?;
    fs::write(root.join("source"), "edited")?;
    assert!(view.verify_writer(root, "unchanged", "first").is_err());
    Ok(())
}
