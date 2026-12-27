use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::Path;
use std::process::Command;

use anyhow::{Result, ensure};
use tempfile::tempdir;
use yeti_daemon::d_01_registry::{Config, Phase, Record, Registry};
use yeti_daemon::d_01_retention::retain;
use yeti_protocol::State;
use yeti_worktree::git_01_private::{fingerprint, initialize};
use yeti_worktree::wt_01_source::prepare;

fn workspace(id: &str, uid: u32) -> Record {
    Record {
        id: id.to_owned(),
        uid,
        gid: 100,
        name: "task".to_owned(),
        repo: "demo".to_owned(),
        commit: "a".repeat(40),
        created_ms: None,
        phase: Phase::Ready,
        baseline: Some("b".repeat(64)),
        retain: false,
        saved: None,
        failed_step: None,
    }
}

#[test]
fn d_01_recovery_pins_survive_restart_and_failed_retention() -> Result<()> {
    let dir = tempdir()?;
    let store = Registry(dir.path().to_owned());
    let mut first = workspace("one", 1001);
    let mut second = workspace("two", 1002);
    store.save(&second)?;
    first.begin_remove(true)?;
    first.failed_step = Some("resume".to_owned());
    store.save(&first)?;
    fs::write(dir.path().join(".pending-interrupted"), "{")?;
    let restarted = Registry(dir.path().to_owned());
    let mut records = restarted.load()?;
    assert_eq!(records.len(), 2);
    let record = &mut records[0];
    let recovered = record.describe(dir.path());
    assert_eq!(recovered.state, State::Recovery);
    assert_eq!(recovered.failed_step.as_deref(), Some("resume"));
    assert_eq!(recovered.path, None);
    assert!(restarted.retire(record).is_err());
    record.phase = Phase::Ready;
    record.failed_step = None;
    assert!(record.begin_remove(false).is_err());
    record.begin_remove(true)?;
    record.phase = Phase::Released;
    assert!(restarted.save(record).is_err());
    record.saved = Some("copy".to_owned());
    restarted.save(record)?;
    assert!(!restarted.retire(record)?);
    second.phase = Phase::Released;
    restarted.save(&second)?;
    assert!(restarted.retire(&second)?);
    assert!(restarted.load()?.is_empty());
    Ok(())
}

#[test]
fn d_01_recovery_rejects_unknown_or_ambiguous_state() -> Result<()> {
    let dir = tempdir()?;
    let store = Registry(dir.path().to_owned());
    let first = workspace("one", 1001);
    store.save(&first)?;
    let mut partial = workspace("two", 1001);
    partial.phase = Phase::Creating;
    partial.baseline = None;
    store.save(&partial)?;
    assert!(store.load().is_err());
    let record = dir.path().join("two.json");
    fs::remove_file(&record)?;
    symlink(dir.path().join("one.json"), &record)?;
    assert!(store.load().is_err());
    fs::remove_file(&record)?;
    partial.id = "../outside".into();
    assert!(store.save(&partial).is_err());
    fs::write(record, "{")?;
    assert!(store.load().is_err());
    Ok(())
}

#[test]
fn d_01_repository_grants_are_explicit_and_nonroot() -> Result<()> {
    let mut config: Config = serde_json::from_str(
        r#"{"repositories":{"demo":{"path":"/var/lib/repos/demo","uids":[1001,1002]}}}"#,
    )?;
    config.validate()?;
    assert_eq!(
        config.authorized("demo", 1001),
        Some(Path::new("/var/lib/repos/demo"))
    );
    assert_eq!(config.authorized("demo", 1003), None);
    assert_eq!(config.authorized("unknown", 1002), None);
    config.repositories.get_mut("demo").unwrap().uids.insert(0);
    assert!(config.validate().is_err());
    Ok(())
}

fn git(root: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            "user.name=Agent",
            "-c",
            "user.email=agent@example.org",
        ])
        .args(args)
        .output()?;
    ensure!(
        output.status.success(),
        "git: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

#[test]
fn d_01_retention_checks_the_copy_and_preserves_the_original_on_failure() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().canonicalize()?;
    let repo = root.join("source");
    let view = root.join("view");
    let saved = root.join("saved");
    fs::create_dir(&repo)?;
    git(&repo, &["init", "-q", "--template="])?;
    fs::write(repo.join("file"), b"original")?;
    git(&repo, &["add", "file"])?;
    git(&repo, &["commit", "-qm", "initial"])?;
    let commit = git(&repo, &["rev-parse", "HEAD"])?;
    let base = root.join(&commit);
    prepare(&repo, &commit, &base)?;
    let objects = base.join("objects");
    fs::create_dir(&view)?;
    let meta = view.metadata()?;
    let (uid, gid) = (meta.uid(), meta.gid());
    initialize(&view, &objects, &commit, uid, gid)?;
    fs::write(view.join("file"), b"staged")?;
    git(&view, &["add", "file"])?;
    fs::write(view.join("file"), b"unstaged")?;
    fs::hard_link(view.join("file"), view.join("other"))?;
    symlink(&repo, view.join("outside"))?;
    let alternate = view.join(".git/objects/info/alternates");
    let original = fs::read(&alternate)?;
    fs::write(&alternate, b"/unexpected\n")?;
    let before = fingerprint(&view)?;
    assert!(retain(&view, &objects, &root, &saved, uid, gid).is_err());
    assert!(!saved.exists());
    assert_eq!(fingerprint(&view)?, before);
    fs::write(&alternate, original)?;
    retain(&view, &objects, &root, &saved, uid, gid)?;
    assert!(retain(&view, &objects, &root, &saved, uid, gid).is_err());
    assert_ne!(
        saved.join("file").metadata()?.ino(),
        view.join("file").metadata()?.ino()
    );
    assert_eq!(
        saved.join("file").metadata()?.ino(),
        saved.join("other").metadata()?.ino()
    );
    assert_eq!(saved.join("outside").read_link()?, repo);
    assert!(!saved.join(".git/objects/info/alternates").exists());
    for path in [repo, base, view] {
        fs::remove_dir_all(path)?;
    }
    assert_eq!(git(&saved, &["show", "HEAD:file"])?, "original");
    assert_eq!(git(&saved, &["show", ":file"])?, "staged");
    assert_eq!(fs::read(saved.join("file"))?, b"unstaged");
    git(&saved, &["fsck", "--full", "--strict"])?;
    Ok(())
}
