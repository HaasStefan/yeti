use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use rusqlite::Connection;
use serde_json::json;
use tempfile::{TempDir, tempdir_in};
use yeti_task::model::{Access, Task};
use yeti_task::task_05_cache::{Cache, observe, weak};

fn workspace() -> Result<TempDir> {
    let dir = tempdir_in(".")?;
    fs::create_dir(dir.path().join("src"))?;
    fs::write(dir.path().join("src/a"), "input")?;
    Ok(dir)
}

fn artifact(state: &Path) -> Result<PathBuf> {
    for item in fs::read_dir(state)? {
        let dir = item?.path();
        if dir.is_dir() {
            for entry in fs::read_dir(dir)? {
                let path = entry?.path();
                if path.is_file() {
                    return Ok(path);
                }
            }
        }
    }
    anyhow::bail!("expected a stored artifact")
}

#[test]
fn task_05_cache_two_phase_rechecks_inputs_across_worktrees() -> Result<()> {
    let state = tempdir_in(".")?;
    let cache = Cache::open(state.path(), "example")?;
    let source = workspace()?;
    let root = source.path();
    fs::create_dir(root.join("out"))?;
    fs::write(root.join("out/tool"), "generated")?;
    fs::set_permissions(root.join("out/tool"), fs::Permissions::from_mode(0o755))?;
    symlink("tool", root.join("out/link"))?;
    let observations = [
        observe(root, "src/a", Access::Read)?,
        observe(root, "src", Access::Enumerate)?,
        observe(root, "local.json", Access::Absent)?,
        observe(root, "out", Access::Write)?,
        observe(root, "out/tool", Access::Write)?,
        observe(root, "out/link", Access::Write)?,
    ];
    let pending = cache.stage(root, "weak", "build", &observations)?;
    let strong = pending.strong.clone();
    fs::write(root.join("out/tool"), "later change")?;
    assert!(cache.lookup(root, "weak")?.is_none());
    cache.publish(vec![pending])?;

    let target = workspace()?;
    let root = target.path();
    let hit = cache.lookup(root, "weak")?.unwrap();
    assert_eq!(hit.strong, strong);
    cache.replay(root, &hit)?;
    cache.publish(vec![hit.into_pending()])?;
    let hit = cache.lookup(root, "weak")?.unwrap();
    assert_eq!(fs::read(root.join("out/link"))?, b"generated");
    assert_eq!(
        fs::metadata(root.join("out/tool"))?.permissions().mode() & 0o777,
        0o755
    );
    assert!(cache.lookup(root, "other")?.is_none());
    assert!(
        Cache::open(state.path(), "other")?
            .lookup(root, "weak")?
            .is_none()
    );
    cache.verify_writer(root, "out/tool", "weak")?;
    assert!(cache.verify_writer(root, "out/tool", "other").is_err());
    for path in ["local.json", "src/new"] {
        fs::write(root.join(path), "new")?;
        assert!(cache.lookup(root, "weak")?.is_none());
        fs::remove_file(root.join(path))?;
    }
    fs::write(root.join("src/a"), "other")?;
    assert!(cache.lookup(root, "weak")?.is_none());
    assert!(cache.replay(root, &hit).is_err());
    assert!(cache.verify_writer(root, "out/tool", "weak").is_err());
    assert!(cache.stage(root, "weak", "build", &observations).is_err());
    Ok(())
}

#[test]
fn task_05_cache_policy_excludes_only_selected_values_and_contents() -> Result<()> {
    let state = tempdir_in(".")?;
    let cache = Cache::open(state.path(), "example")?;
    let dir = workspace()?;
    let root = dir.path();
    let mut task: Task = serde_json::from_value(json!({
        "id":"build", "name":"sample", "command":["compile"],
        "env":{"MODE":"release","LOG":"debug"}, "ignoreEnv":["LOG"], "ignorePaths":["src/*"]
    }))?;
    let key = weak(&task, "guest")?;
    task.name = "new title".into();
    task.tags.push("test".into());
    task.env.insert("LOG".into(), "info".into());
    assert_eq!(key, weak(&task, "guest")?);
    assert_ne!(key, weak(&task, "other guest")?);
    task.env.insert("MODE".into(), "debug".into());
    assert_ne!(key, weak(&task, "guest")?);
    task.env.insert("MODE".into(), "release".into());
    let read = observe(root, "src/a", Access::Read)?;
    cache.publish(vec![cache.stage_task(root, &key, &task, &[read])?])?;
    fs::write(root.join("src/a"), "other bytes")?;
    assert!(cache.lookup(root, &key)?.is_some());
    task.ignore_paths.clear();
    assert!(cache.lookup(root, &weak(&task, "guest")?)?.is_none());
    fs::set_permissions(root.join("src/a"), fs::Permissions::from_mode(0o700))?;
    assert!(cache.lookup(root, &key)?.is_none());
    Ok(())
}

#[test]
fn task_05_cache_conflicts_and_symlinks_do_not_overwrite_edits() -> Result<()> {
    let state = tempdir_in(".")?;
    let cache = Cache::open(state.path(), "example")?;
    let dir = workspace()?;
    let root = dir.path();
    fs::write(root.join("first"), "one")?;
    let outputs = [
        observe(root, "first", Access::Write)?,
        observe(root, "src/a", Access::Write)?,
    ];
    cache.publish(vec![cache.stage(root, "weak", "build", &outputs)?])?;
    let target = workspace()?;
    let other = target.path();
    let hit = cache.lookup(other, "weak")?.unwrap();
    fs::write(other.join("src/a"), "unrelated")?;
    assert!(cache.replay(other, &hit).is_err());
    assert!(!other.join("first").exists());
    assert_eq!(fs::read(other.join("src/a"))?, b"unrelated");
    fs::rename(other.join("src"), other.join("save"))?;
    symlink(root.join("src"), other.join("src"))?;
    fs::write(root.join("src/a"), "outside")?;
    assert!(cache.replay(other, &hit).is_err());
    assert_eq!(fs::read(root.join("src/a"))?, b"outside");
    for path in [".", "../escape", "/absolute", "src/./a", ".git/config"] {
        let mut change = outputs[0].clone();
        change.path = path.into();
        assert!(cache.stage(root, "weak", "build", &[change]).is_err());
    }
    Ok(())
}

#[test]
fn task_05_cache_deletes_use_preimages_and_rollback() -> Result<()> {
    let state = tempdir_in(".")?;
    let cache = Cache::open(state.path(), "example")?;
    let dir = workspace()?;
    let root = dir.path();
    fs::write(root.join("z"), "old")?;
    fs::create_dir(root.join("empty"))?;
    let old = observe(root, "z", Access::Read)?;
    let empty = observe(root, "empty", Access::Read)?;
    fs::remove_file(root.join("z"))?;
    fs::remove_dir(root.join("empty"))?;
    let changes = [
        old,
        empty,
        observe(root, "z", Access::Delete)?,
        observe(root, "empty", Access::Delete)?,
    ];
    cache.publish(vec![cache.stage(root, "weak", "clean", &changes)?])?;
    fs::write(root.join("z"), "edit")?;
    fs::create_dir(root.join("empty"))?;
    assert!(cache.lookup(root, "weak")?.is_none());
    fs::write(root.join("z"), "old")?;
    let hit = cache.lookup(root, "weak")?.unwrap();
    fs::write(root.join("empty/keep"), "mine")?;
    assert!(cache.replay(root, &hit).is_err());
    assert_eq!(fs::read(root.join("z"))?, b"old");
    assert_eq!(fs::read(root.join("empty/keep"))?, b"mine");
    fs::remove_file(root.join("empty/keep"))?;
    cache.replay(root, &hit)?;
    assert!(!root.join("z").exists() && !root.join("empty").exists());
    Ok(())
}

#[test]
fn task_05_cache_damaged_entries_miss_and_clear_preserves_evidence() -> Result<()> {
    let state = tempdir_in(".")?;
    let dir = workspace()?;
    let root = dir.path();
    let cache = Cache::open_for(state.path(), "example", root)?;
    let changes = [observe(root, "src/a", Access::Write)?];
    let publish = || cache.publish(vec![cache.stage(root, "weak", "build", &changes)?]);
    publish()?;
    let blob = artifact(state.path())?;
    fs::write(&blob, "damaged")?;
    assert!(cache.lookup(root, "weak")?.is_none());
    fs::remove_file(&blob)?;
    assert!(cache.lookup(root, "weak")?.is_none());
    publish()?;
    let db = Connection::open(state.path().join("yeti.sqlite3"))?;
    db.execute_batch(
        "CREATE TABLE history_test(id INTEGER); INSERT INTO history_test VALUES(1);
        UPDATE cache_entries SET record=x'00';",
    )?;
    assert!(cache.lookup(root, "weak")?.is_none());
    publish()?;
    let hit = cache.lookup(root, "weak")?.unwrap();
    assert_eq!(cache.clear()?["skipped"], 1);
    cache.replay(root, &hit)?;
    drop(hit);
    assert_eq!(
        cache.clear()?,
        json!({"entries":1,"skipped":0,"reclaimedBytes":5,"failures":[]})
    );
    assert!(!blob.exists());
    assert!(cache.lookup(root, "weak")?.is_none());
    assert_eq!(cache.writers()?["src/a"], "build");
    cache.verify_writer(root, "src/a", "weak")?;
    assert_eq!(
        db.query_row("SELECT id FROM history_test", [], |r| r.get::<_, i32>(0))?,
        1
    );
    fs::create_dir(&blob)?;
    ensure!(!cache.clear()?["failures"].as_array().unwrap().is_empty());
    fs::remove_dir(&blob)?;
    assert_eq!(cache.clear()?["failures"], json!([]));
    Ok(())
}

#[test]
fn task_05_cache_batch_rolls_back_and_warnings_record_only_ownership() -> Result<()> {
    let state = tempdir_in(".")?;
    let dir = workspace()?;
    let root = dir.path();
    let cache = Cache::open_for(state.path(), "example", root)?;
    let changes = [observe(root, "src/a", Access::Write)?];
    let first = || cache.stage(root, "first", "build", &changes);
    let second = || cache.stage(root, "second", "other", &changes);
    assert!(cache.publish(vec![first()?, second()?]).is_err());
    assert!(cache.lookup(root, "first")?.is_none());
    assert!(cache.writers()?.is_empty());
    cache.remember(vec![first()?])?;
    assert!(cache.lookup(root, "first")?.is_none());
    cache.verify_writer(root, "src/a", "first")?;
    cache.remember(vec![second()?])?;
    assert!(cache.verify_writer(root, "src/a", "first").is_err());
    Ok(())
}

#[test]
fn task_05_cache_candidates_preserve_link_inputs_and_prewrite_listings() -> Result<()> {
    let state = tempdir_in(".")?;
    let cache = Cache::open(state.path(), "example")?;
    let dir = workspace()?;
    let root = dir.path();
    symlink("src/a", root.join("link"))?;
    let mut keys = Vec::new();
    for content in ["one", "two"] {
        fs::write(root.join("src/a"), content)?;
        let listing = observe(root, ".", Access::Enumerate)?;
        let read = observe(root, "link", Access::Read)?;
        fs::write(root.join("out"), content)?;
        let write = observe(root, "out", Access::Write)?;
        let entry = cache.stage(root, "weak", "build", &[write, listing, read])?;
        keys.push(entry.strong.clone());
        cache.publish(vec![entry])?;
        fs::remove_file(root.join("out"))?;
    }
    assert_ne!(keys[0], keys[1]);
    fs::write(root.join("src/a"), "new")?;
    assert!(cache.lookup(root, "weak")?.is_none());
    fs::write(root.join("src/a"), "one")?;
    let hit = cache.lookup(root, "weak")?.unwrap();
    assert_eq!(hit.strong, keys[0]);
    cache.replay(root, &hit)?;
    cache.publish(vec![hit.into_pending()])?;
    cache.verify_writer(root, "out", "weak")?;
    assert_eq!(fs::read(root.join("out"))?, b"one");
    fs::write(root.join("sibling"), "new")?;
    assert!(cache.verify_writer(root, "out", "weak").is_err());
    Ok(())
}

#[test]
fn task_05_cache_workspace_claims_survive_clear_until_obsolete_and_absent() -> Result<()> {
    let state = tempdir_in(".")?;
    let first = workspace()?;
    let second = workspace()?;
    let root = first.path();
    let a = Cache::open_for(state.path(), "example", root)?;
    let b = Cache::open_for(state.path(), "example", second.path())?;
    let keys = BTreeMap::from([("gen".to_owned(), "v1".to_owned())]);
    fs::write(root.join("bundle.old"), "old")?;
    let inputs = [
        observe(root, "src/a", Access::Read)?,
        observe(root, "bundle.old", Access::Write)?,
    ];
    a.publish(vec![a.stage(root, "v1", "gen", &inputs)?])?;
    assert!(b.writers_for(&keys)?.is_empty());
    assert!(b.lookup(second.path(), "v1")?.is_some());
    fs::write(second.path().join("bundle.old"), "local")?;
    let write = observe(second.path(), "bundle.old", Access::Write)?;
    b.publish(vec![b.stage(
        second.path(),
        "local",
        "independent",
        &[write],
    )?])?;
    b.clear()?;
    drop(a);
    let reopened = Cache::open_for(state.path(), "example", &root.join("."))?;
    assert_eq!(reopened.writers_for(&keys)?["bundle.old"], "gen");
    assert_eq!(b.writers()?["bundle.old"], "independent");
    reopened.verify_writer(root, "bundle.old", "v1")?;
    assert_eq!(reopened.writers_for(&BTreeMap::new())?["bundle.old"], "gen");
    assert!(!reopened.retire_absent("gen", "bundle.old")?);
    fs::remove_file(root.join("bundle.old"))?;
    assert_eq!(reopened.writers_for(&keys)?["bundle.old"], "gen");
    fs::write(root.join("src/a"), "new source")?;
    assert!(reopened.writers_for(&keys)?.is_empty());
    fs::write(root.join("bundle.new"), "new")?;
    let change = observe(root, "bundle.new", Access::Write)?;
    reopened.publish(vec![reopened.stage(root, "v1", "gen", &[change])?])?;
    fs::remove_file(root.join("bundle.new"))?;
    assert!(reopened.writers_for(&BTreeMap::new())?.is_empty());
    fs::write(root.join("bundle.new"), "renamed")?;
    let write = observe(root, "bundle.new", Access::Write)?;
    reopened.publish(vec![reopened.stage(root, "v2", "renamed", &[write])?])?;
    assert_eq!(reopened.writers()?["bundle.new"], "renamed");
    Ok(())
}

#[test]
fn task_05_cache_replays_over_only_the_latest_owned_output_in_this_view() -> Result<()> {
    let state = tempdir_in(".")?;
    let first = workspace()?;
    let second = workspace()?;
    let root = first.path();
    let a = Cache::open_for(state.path(), "example", root)?;
    let b = Cache::open_for(state.path(), "example", second.path())?;
    for value in ["A", "B"] {
        fs::write(root.join("src/a"), value)?;
        let mut changes = vec![observe(root, "src/a", Access::Read)?];
        if root.join("out").exists() {
            changes.push(observe(root, "out", Access::Read)?);
        }
        fs::write(root.join("out"), value)?;
        changes.push(observe(root, "out", Access::Write)?);
        a.publish(vec![a.stage(root, "build", "gen", &changes)?])?;
    }
    fs::write(root.join("src/a"), "A")?;
    let hit = a.lookup(root, "build")?.unwrap();
    fs::write(root.join("out"), "edit")?;
    assert!(a.replay(root, &hit).is_err());
    assert_eq!(fs::read(root.join("out"))?, b"edit");
    fs::write(root.join("out"), "B")?;
    fs::write(second.path().join("src/a"), "A")?;
    fs::write(second.path().join("out"), "B")?;
    let other = b.lookup(second.path(), "build")?.unwrap();
    assert!(b.replay(second.path(), &other).is_err());
    let write = observe(second.path(), "out", Access::Write)?;
    b.publish(vec![b.stage(
        second.path(),
        "unrelated",
        "other",
        &[write],
    )?])?;
    assert!(b.replay(second.path(), &other).is_err());
    assert_eq!(fs::read(second.path().join("out"))?, b"B");
    a.replay(root, &hit)?;
    assert_eq!(fs::read(root.join("out"))?, b"A");
    a.publish(vec![hit.into_pending()])?;
    fs::write(root.join("out"), "B")?;
    let previous = a.lookup(root, "build")?.unwrap();
    assert!(a.replay(root, &previous).is_err());
    assert_eq!(fs::read(root.join("out"))?, b"B");
    Ok(())
}
