mod wt_01_helpers;

use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::Path;
use tempfile::tempdir;
use wt_01_helpers::{commit, fixture, git};
use yeti_worktree::git_01_private::{fingerprint, initialize, materialize};
use yeti_worktree::wt_01_source::prepare;

fn copy(source: &Path, target: &Path) {
    fs::create_dir(target).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let path = target.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &path);
        } else {
            fs::copy(entry.path(), path).unwrap();
        }
    }
}

fn start(root: &Path, id: &str, name: &str) -> std::path::PathBuf {
    let base = root.join(id);
    let view = root.join(name);
    copy(&base.join("tree"), &view);
    let before = view.join("file").metadata().unwrap();
    initialize(&view, &base.join("objects"), id, before.uid(), before.gid()).unwrap();
    assert_eq!(view.join("file").metadata().unwrap().ino(), before.ino());
    assert_eq!(git(&view, &["branch", "--show-current"]), "work");
    assert_eq!(git(&view, &["rev-parse", "HEAD"]), id);
    view
}

#[test]
fn git_01_independent_indexes_refs_objects_and_saved_history() {
    let root = tempdir().unwrap();
    let root = root.path();
    let repo = root.join("source");
    let old = fixture(&repo, "sha1");
    fs::write(repo.join("file"), "shared").unwrap();
    let id = commit(&repo, "shared");
    let base = root.join(&id);
    prepare(&repo, &id, &base).unwrap();
    let before = fingerprint(&base).unwrap();
    let a = start(root, &id, "a");
    let b = start(root, &id, "b");
    assert_eq!(git(&a, &["status", "--porcelain"]), "");
    assert_eq!(git(&b, &["status", "--porcelain"]), "");
    fs::write(a.join("file"), "A").unwrap();
    git(&a, &["add", "file"]);
    assert_eq!(git(&b, &["show", ":file"]), "shared");
    fs::write(b.join("file"), "B").unwrap();
    git(&b, &["add", "file"]);
    assert_eq!(git(&a, &["show", ":file"]), "A");
    let tip_a = commit(&a, "A");
    let tip_b = commit(&b, "B");
    assert_ne!(tip_a, tip_b);
    assert_eq!(git(&a, &["rev-parse", "work"]), tip_a);
    assert_eq!(git(&b, &["rev-parse", "work"]), tip_b);
    assert_eq!(fingerprint(&base).unwrap(), before);
    fs::remove_dir_all(&a).unwrap();
    git(&repo, &["reset", "--hard", &old]);
    git(&repo, &["reflog", "expire", "--expire=now", "--all"]);
    git(&repo, &["gc", "--prune=now"]);
    fs::remove_dir_all(&repo).unwrap();
    assert_eq!(git(&b, &["show", "HEAD~2:file"]), "original");
    fs::write(b.join("file"), "staged").unwrap();
    git(&b, &["add", "file"]);
    fs::write(b.join("file"), "unstaged").unwrap();
    let saved = root.join("saved");
    copy(&b, &saved);
    let meta = saved.metadata().unwrap();
    materialize(&saved, &base.join("objects"), meta.uid(), meta.gid()).unwrap();
    assert!(!saved.join(".git/objects/info/alternates").exists());
    fs::remove_dir_all(&base).unwrap();
    fs::remove_dir_all(&b).unwrap();
    assert_eq!(git(&saved, &["rev-parse", "work"]), tip_b);
    assert_eq!(git(&saved, &["show", "HEAD~2:file"]), "original");
    assert_eq!(git(&saved, &["show", ":file"]), "staged");
    assert_eq!(fs::read(saved.join("file")).unwrap(), b"unstaged");
    git(&saved, &["fsck", "--full", "--strict"]);
    commit(&saved, "independent");
}

#[test]
fn git_01_fingerprint_detects_unpublished_work_including_reset_objects() {
    for format in ["sha1", "sha256"] {
        let root = tempdir().unwrap();
        let root = root.path();
        let repo = root.join("source");
        let id = fixture(&repo, format);
        prepare(&repo, &id, &root.join(&id)).unwrap();
        let view = start(root, &id, "view");
        let clean = fingerprint(&view).unwrap();
        assert_eq!(git(&view, &["status", "--porcelain"]), "");
        assert_eq!(fingerprint(&view).unwrap(), clean);
        for path in ["ignored", "untracked"] {
            fs::write(view.join(path), "data").unwrap();
            assert_ne!(fingerprint(&view).unwrap(), clean);
            fs::remove_file(view.join(path)).unwrap();
        }
        fs::create_dir(view.join("empty")).unwrap();
        assert_ne!(fingerprint(&view).unwrap(), clean);
        fs::remove_dir(view.join("empty")).unwrap();
        let outside = root.join("outside");
        symlink(&outside, view.join("link")).unwrap();
        let link = fingerprint(&view).unwrap();
        fs::write(outside, "private").unwrap();
        assert_eq!(fingerprint(&view).unwrap(), link);
        fs::remove_file(view.join("link")).unwrap();
        assert_eq!(fingerprint(&view).unwrap(), clean);
        fs::write(view.join("file"), "local").unwrap();
        assert_ne!(fingerprint(&view).unwrap(), clean);
        git(&view, &["add", "file"]);
        fs::write(view.join("file"), "original\n").unwrap();
        assert_ne!(fingerprint(&view).unwrap(), clean);
        git(&view, &["commit", "-qm", "unpublished"]);
        git(&view, &["reset", "--hard", &id]);
        git(&view, &["reflog", "expire", "--expire=now", "--all"]);
        assert_eq!(git(&view, &["status", "--porcelain"]), "");
        assert_ne!(fingerprint(&view).unwrap(), clean);
    }
}

#[test]
fn git_01_rejects_foreign_git_state_and_retention_links() {
    let root = tempdir().unwrap();
    let root = root.path();
    let repo = root.join("source");
    let id = fixture(&repo, "sha1");
    let base = root.join(&id);
    prepare(&repo, &id, &base).unwrap();
    let objects = base.join("objects");
    let meta = root.metadata().unwrap();
    let (uid, gid) = (meta.uid(), meta.gid());
    let victim = root.join("victim");
    fs::create_dir(&victim).unwrap();
    fs::write(victim.join("data"), "private").unwrap();
    let before = fingerprint(&victim).unwrap();
    let view = start(root, &id, "view");
    assert!(initialize(&view, &objects, &id, uid, gid).is_err());
    for (i, path) in [
        ".git",
        ".git/objects",
        ".git/objects/pack",
        ".git/objects/info",
        ".git/objects/info/alternates",
    ]
    .iter()
    .enumerate()
    {
        let saved = root.join(format!("copy-{i}"));
        copy(&view, &saved);
        let target = saved.join(path);
        fs::rename(&target, saved.join("moved")).unwrap();
        symlink(&victim, target).unwrap();
        assert!(materialize(&saved, &objects, uid, gid).is_err());
        assert_eq!(fingerprint(&victim).unwrap(), before);
    }
    fs::write(view.join(".git/objects/info/alternates"), "/unexpected\n").unwrap();
    assert!(materialize(&view, &objects, uid, gid).is_err());
}
