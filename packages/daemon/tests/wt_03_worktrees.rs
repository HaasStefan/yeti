use std::fs;

use anyhow::Result;
use serde_json::json;
use tempfile::tempdir;
use yeti_daemon::d_01_registry::{Config, Record, Registry};
use yeti_daemon::wt_03_worktrees::Scope;
use yeti_protocol::ErrorCode;

fn config() -> Config {
    serde_json::from_value(json!({"repositories": {
        "demo": {"path": "/repo", "uids": [1001,1002]},
        "other": {"path": "/other", "uids": [1001]}
    }}))
    .unwrap()
}

fn ready(id: &str, name: &str) -> Record {
    serde_json::from_value(json!({
        "id": id, "uid": 1001, "gid": 100, "name": name, "repo": "demo",
        "commit": "a".repeat(40), "phase": "ready", "baseline": "b".repeat(64),
        "retain": false
    }))
    .unwrap()
}

#[test]
fn wt_03_creation_survives_recovery_and_legacy_stays_unknown() -> Result<()> {
    let dir = tempdir()?;
    let store = Registry(dir.path().to_owned());
    let mut record = ready("id", "old");
    store.save(&record)?;
    assert!(!fs::read_to_string(dir.path().join("id.json"))?.contains("created_ms"));
    assert_eq!(store.load()?[0].created_ms, None);
    record.created_ms = Some(1_716_000_012_345);
    store.save(&record)?;
    let mut restored = store.load()?.remove(0);
    restored.begin_remove(true)?;
    restored.failed_step = Some("restore".into());
    store.save(&restored)?;
    restored.mark_ready()?;
    store.save(&restored)?;
    assert_eq!(store.load()?[0].created_ms, record.created_ms);
    Ok(())
}

#[test]
fn wt_03_scope_refuses_replacement_recovery_and_other_owners() {
    let mut config = config();
    let mut records = [
        ready("a", "active"),
        ready("new", "edit"),
        ready("r", "repair"),
        ready("f", "foreign"),
        ready("b", "bob"),
    ];
    records[2].failed_step = Some("restart".into());
    records[3].repo = "other".into();
    records[4].uid = 1002;
    let scope = Scope::resolve(&config, &records, 1001, "a").unwrap();
    assert_eq!(
        scope.members().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["a", "new", "r"]
    );
    assert_eq!(scope.removal("edit", "new"), Ok(&records[1]));
    for (name, id) in [("active", "a"), ("edit", "old"), ("repair", "r")] {
        assert_eq!(scope.removal(name, id), Err(ErrorCode::Conflict));
    }
    for (name, id) in [("missing", "new"), ("foreign", "f"), ("bob", "b")] {
        assert_eq!(scope.removal(name, id), Err(ErrorCode::NotFound));
    }
    for id in ["old", "r", "b"] {
        assert!(Scope::resolve(&config, &records, 1001, id).is_none());
    }
    config.repositories.remove("demo");
    assert!(Scope::resolve(&config, &records, 1001, "a").is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn wt_03_physical_storage_skips_views_and_counts_links_once() -> Result<()> {
    use std::os::unix::fs::{MetadataExt, symlink};

    let dir = tempdir()?;
    let root = dir.path();
    let records = [ready("a", "active"), ready("b", "edit")];
    let scope = Scope::resolve(&config(), &records, 1001, "a").unwrap();
    let base = records[0].base(root);
    let tree = base.join("tree");
    let objects = base.join("objects");
    fs::create_dir_all(&tree)?;
    fs::create_dir(&objects)?;
    let pack = objects.join("pack");
    fs::write(&pack, [42; 8192])?;
    fs::hard_link(&pack, tree.join("copy"))?;
    let layers = records[0].layers(root);
    let upper = layers.join("upper");
    let git = upper.join(".git");
    let index = git.join("index");
    let link = upper.join("outside");
    let work = layers.join("work");
    fs::create_dir_all(&git)?;
    fs::create_dir(&work)?;
    fs::write(&index, [1; 4096])?;
    fs::File::options()
        .write(true)
        .open(&index)?
        .set_len(1 << 30)?;
    fs::hard_link(&index, work.join("alias"))?;
    symlink(&objects, &link)?;
    symlink(&tree, layers.join("lower"))?;
    let other = records[1].layers(root);
    fs::create_dir_all(other.join("work"))?;
    symlink(&objects, other.join("upper"))?;
    let inventory = scope.inventory(root);
    let stats = rustix::fs::statvfs(root)?;
    assert_eq!(inventory.total_bytes, Some(stats.f_blocks * stats.f_frsize));
    assert!(
        inventory
            .available_bytes
            .is_some_and(|bytes| bytes <= stats.f_blocks * stats.f_frsize)
    );
    let missing = scope.inventory(&root.join("missing"));
    assert_eq!((missing.total_bytes, missing.available_bytes), (None, None));
    let allocated = |paths: &[&std::path::Path]| {
        paths
            .iter()
            .map(|path| path.symlink_metadata().unwrap().blocks() * 512)
            .sum::<u64>()
    };
    assert_eq!(
        inventory.shared_bytes,
        Some(allocated(&[&tree, &objects, &pack]))
    );
    assert_eq!(
        inventory.worktrees[0].private_bytes,
        Some(allocated(&[&upper, &git, &index, &link, &work]))
    );
    assert_eq!(inventory.worktrees[1].private_bytes, None);
    let mut deep = upper.clone();
    for _ in 0..129 {
        deep.push("d");
    }
    fs::create_dir_all(&deep)?;
    let limited = scope.inventory(root);
    assert_eq!(limited.worktrees[0].private_bytes, None);
    assert_eq!(limited.shared_bytes, inventory.shared_bytes);
    fs::remove_dir_all(upper.join("d"))?;
    fs::remove_file(&pack)?;
    fs::remove_dir(&objects)?;
    let inventory = scope.inventory(root);
    assert_eq!(inventory.shared_bytes, None);
    assert!(inventory.worktrees[0].private_bytes.is_some());
    Ok(())
}
