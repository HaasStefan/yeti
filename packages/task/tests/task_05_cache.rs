use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use rusqlite::Connection;
use serde_json::json;
use sha2::{Digest, Sha256};
use tempfile::{TempDir, tempdir_in};
use yeti_task::model::{Access, Task};
use yeti_task::task_05_cache::{Cache, EvictionError, observe, weak};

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

#[test]
fn task_08_cache_inventory_and_shared_eviction() -> Result<()> {
    let state = tempdir_in(".")?;
    let first = Cache::read_inventory(state.path(), "test", 0, 50)?;
    assert_eq!(first["entryCount"], 0);
    assert!(fs::read_dir(state.path())?.next().is_none());
    let dir = workspace()?;
    let root = dir.path();
    let cache = Cache::open_for(state.path(), "test", root)?;
    let mut pending = Vec::new();
    for (task, files) in [
        (
            "a",
            vec![("left", "common"), ("repeat", "common"), ("private", "abc")],
        ),
        ("b", vec![("right", "common")]),
    ] {
        let mut changes = Vec::new();
        for (name, content) in files {
            fs::write(root.join(name), content)?;
            changes.push(observe(root, name, Access::Write)?);
        }
        pending.push(cache.stage(root, task, task, &changes)?);
    }
    cache.publish(pending)?;
    let db = Connection::open(state.path().join("yeti.sqlite3"))?;
    db.execute_batch(
        "CREATE TABLE test_log(message TEXT); INSERT INTO test_log VALUES('preserve');",
    )?;
    let page = Cache::read_inventory(state.path(), "test", 0, 1)?;
    assert_eq!(page["entryCount"], 2);
    assert_eq!(page["artifactCount"], 2);
    assert_eq!(page["artifactBytes"], 9);
    assert_eq!(page["logicalBytes"], 21);
    assert_eq!(page["nextOffset"], 1);
    let next = cache.inventory(1, 1)?;
    assert!(next["nextOffset"].is_null());
    let ids = [&page, &next].map(|page| {
        let row = &page["entries"][0];
        (
            row["taskId"].as_str().unwrap(),
            row["id"].as_str().unwrap().to_owned(),
        )
    });
    let ids = BTreeMap::from(ids);
    assert_eq!(
        cache.preview(Some(&[ids["a"].clone(), ids["b"].clone()]))?["sharedBytes"],
        0
    );
    for (task, reclaimed, shared) in [("a", 3, 6), ("b", 6, 0)] {
        let selection = Some(std::slice::from_ref(&ids[task]));
        let preview = cache.preview(selection)?;
        assert_eq!(preview["reclaimableBytes"], reclaimed);
        assert_eq!(preview["sharedBytes"], shared);
        assert_eq!(preview["artifactCount"], 1);
        assert!(cache.lookup(root, task)?.is_some());
        let result = cache.evict(selection, preview["token"].as_str().unwrap())?;
        assert_eq!(
            result,
            json!({"entries":1, "reclaimedBytes":reclaimed, "skipped":0, "failures":[]})
        );
        assert!(cache.lookup(root, task)?.is_none());
    }
    assert_eq!(cache.inventory(0, 50)?["artifactBytes"], 0);
    cache.verify_writer(root, "private", "a")?;
    assert_eq!(fs::read(root.join("private"))?, b"abc");
    assert_eq!(
        db.query_row("SELECT message FROM test_log", [], |r| r
            .get::<_, String>(0))?,
        "preserve"
    );
    Ok(())
}

#[test]
fn task_08_cache_stale_previews_and_leases() -> Result<()> {
    let state = tempdir_in(".")?;
    let dir = workspace()?;
    let root = dir.path();
    let cache = Cache::open(state.path(), "project")?;
    let different = Cache::open(state.path(), "other")?;
    let publish = |cache: &Cache| {
        let write = observe(root, "src/a", Access::Write)?;
        cache.publish(vec![cache.stage(root, "key", "task", &[write])?])
    };
    publish(&cache)?;
    publish(&different)?;
    let entry = cache.inventory(0, 10)?["entries"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let selection = Some(std::slice::from_ref(&entry));
    let preview = cache.preview(selection)?;
    let token = preview["token"].as_str().unwrap();
    let error = |result: Result<serde_json::Value>, expected| {
        assert_eq!(
            result.unwrap_err().downcast_ref::<EvictionError>(),
            Some(&expected)
        );
    };
    error(
        cache.preview(Some(&["../source".into()])),
        EvictionError::Invalid,
    );
    error(
        cache.preview(Some(&[entry.clone(), entry.clone()])),
        EvictionError::Invalid,
    );
    error(different.preview(selection), EvictionError::Stale);
    error(cache.evict(None, token), EvictionError::Stale);
    let lease = cache.lookup(root, "key")?.unwrap();
    error(cache.preview(selection), EvictionError::Busy);
    error(cache.evict(selection, token), EvictionError::Busy);
    drop(lease);
    publish(&cache)?;
    error(cache.evict(selection, token), EvictionError::Stale);
    let preview = cache.preview(selection)?;
    let db = Connection::open(state.path().join("yeti.sqlite3"))?;
    db.execute_batch("CREATE TRIGGER stop_delete BEFORE DELETE ON cache_entries BEGIN SELECT RAISE(ABORT,'in use'); END;")?;
    assert!(
        cache
            .evict(selection, preview["token"].as_str().unwrap())
            .is_err()
    );
    assert!(cache.lookup(root, "key")?.is_some());
    assert!(different.lookup(root, "key")?.is_some());
    Ok(())
}

#[test]
fn task_08_cache_protects_damaged_records_and_unsafe_artifacts() -> Result<()> {
    let state = tempdir_in(".")?;
    let dir = workspace()?;
    let root = dir.path();
    let cache = Cache::open(state.path(), "project")?;
    for task in ["a", "b"] {
        fs::write(root.join(task), "shared")?;
        let write = observe(root, task, Access::Write)?;
        cache.publish(vec![cache.stage(root, task, task, &[write])?])?;
    }
    let blob = artifact(state.path())?;
    let orphan = blob.with_file_name(format!("{:x}", Sha256::digest(b"extra")));
    fs::write(&orphan, "extra")?;
    let db = Connection::open(state.path().join("yeti.sqlite3"))?;
    db.execute("UPDATE cache_entries SET record=x'00' WHERE weak='b'", [])?;
    let page = cache.inventory(0, 50)?;
    assert_eq!(page["corruptCount"], 1);
    for row in page["entries"].as_array().unwrap() {
        let id = row["id"].as_str().unwrap().to_owned();
        let selection = Some(std::slice::from_ref(&id));
        if row["taskId"] == "a" {
            let preview = cache.preview(selection)?;
            assert_eq!(preview["skipped"], 1);
            assert_eq!(preview["entries"], 0);
        }
    }
    let damaged = page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["taskId"].is_null())
        .unwrap();
    let ids = [damaged["id"].as_str().unwrap().to_owned()];
    let preview = cache.preview(Some(&ids))?;
    cache.evict(Some(&ids), preview["token"].as_str().unwrap())?;
    assert!(cache.lookup(root, "a")?.is_some());
    assert_eq!(cache.inventory(0, 50)?["orphanBytes"], 5);
    let stale = cache.preview(None)?;
    fs::remove_file(&blob)?;
    assert_eq!(cache.inventory(0, 50)?["missingCount"], 1);
    fs::write(&blob, "broken")?;
    assert_eq!(cache.inventory(0, 50)?["corruptCount"], 1);
    assert!(cache.evict(None, stale["token"].as_str().unwrap()).is_err());
    fs::remove_file(&blob)?;
    symlink(root.canonicalize()?.join("a"), &blob)?;
    let linked = blob.with_file_name("a".repeat(64));
    fs::hard_link(root.join("a"), &linked)?;
    let preview = cache.preview(None)?;
    assert_eq!(preview["reclaimableBytes"], 5);
    let outcome = cache.evict(None, preview["token"].as_str().unwrap())?;
    assert_eq!(outcome["reclaimedBytes"], 5);
    assert_eq!(outcome["failures"].as_array().unwrap().len(), 2);
    assert!(blob.is_symlink() && linked.exists() && !orphan.exists());
    assert_eq!(fs::read(root.join("a"))?, b"shared");
    Ok(())
}
