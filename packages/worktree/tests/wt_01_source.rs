mod wt_01_helpers;

use std::fs::{self, Permissions};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::sync::Barrier;
use std::thread;
use tempfile::tempdir;
use wt_01_helpers::{commit, fixture, git};
use yeti_worktree::git_01_private::initialize;
use yeti_worktree::wt_01_source::{prepare, resolve};

#[test]
fn wt_01_resolves_exact_names_and_full_commit_ids() {
    let root = tempdir().unwrap();
    let repo = root.path().join("source");
    let id = fixture(&repo, "sha1");
    git(&repo, &["tag", "-a", "release", "-m", "tag"]);
    git(&repo, &["branch", "topic/name"]);
    let blob = git(&repo, &["rev-parse", "HEAD:file"]);
    git(&repo, &["tag", "not-commit", &blob]);
    git(&repo, &["tag", "main"]);
    for good in [
        "release",
        "topic/name",
        "refs/heads/main",
        "refs/tags/main",
        &id,
    ] {
        assert_eq!(resolve(&repo, good).unwrap(), id);
    }
    for bad in [
        "",
        "main",
        "topic",
        "missing",
        "--help",
        "main^",
        "main:file",
        "main@{0}",
        "not-commit",
        &blob,
        &id[..10],
    ] {
        assert!(resolve(&repo, bad).is_err(), "accepted {bad}");
    }
}

#[test]
fn wt_01_imports_from_a_read_only_object_store() {
    let root = tempdir().unwrap();
    let repo = root.path().join("source");
    fixture(&repo, "sha1");
    fs::write(repo.join("file"), "new content").unwrap();
    let id = commit(&repo, "second");
    git(&repo, &["repack", "-ad"]);
    let objects = repo.join(".git/objects");
    let dirs = [objects.clone(), objects.join("pack"), objects.join("info")];
    for dir in &dirs {
        fs::set_permissions(dir, Permissions::from_mode(0o555)).unwrap();
    }
    let before = dirs
        .each_ref()
        .map(|dir| dir.metadata().unwrap().modified().unwrap());
    let base = root.path().join(&id);
    let result = prepare(&repo, &id, &base);
    for (dir, modified) in dirs.iter().zip(before) {
        fs::set_permissions(dir, Permissions::from_mode(0o755)).unwrap();
        assert_eq!(dir.metadata().unwrap().modified().unwrap(), modified);
    }
    result.unwrap();
    fs::remove_dir_all(repo).unwrap();
    assert!(!base.join("objects/info/alternates").exists());
    assert_eq!(fs::read(base.join("tree/file")).unwrap(), b"new content");
    let view = root.path().join("view");
    fs::create_dir(&view).unwrap();
    let meta = view.metadata().unwrap();
    initialize(&view, &base.join("objects"), &id, meta.uid(), meta.gid()).unwrap();
    assert_eq!(git(&view, &["show", "HEAD~1:file"]), "original");
}

#[test]
fn wt_01_racing_imports_only_publish_committed_content() {
    let root = tempdir().unwrap();
    let repo = root.path().join("source");
    fixture(&repo, "sha1");
    fs::create_dir(repo.join("dir")).unwrap();
    fs::write(repo.join("dir/bin"), b"\x00\xff\n").unwrap();
    fs::set_permissions(repo.join("dir/bin"), Permissions::from_mode(0o755)).unwrap();
    fs::write(repo.join(".gitattributes"), "file filter=forbidden\n").unwrap();
    symlink("../file", repo.join("dir/link")).unwrap();
    symlink("dir/link", repo.join("link")).unwrap();
    commit(&repo, "tree");
    let id = resolve(&repo, "main").unwrap();
    let base = root.path().join(&id);
    fs::write(repo.join("file"), "new commit").unwrap();
    let next = commit(&repo, "move branch");
    fs::write(repo.join("file"), "staged").unwrap();
    git(&repo, &["add", "file"]);
    fs::write(repo.join("file"), "unstaged").unwrap();
    fs::write(repo.join("ignored"), "ignored").unwrap();
    fs::write(repo.join("untracked"), "untracked").unwrap();
    git(
        &repo,
        &["config", "filter.forbidden.smudge", "not-a-real-filter"],
    );
    git(&repo, &["config", "filter.forbidden.required", "true"]);
    git(&repo, &["replace", &id, &next]);
    let barrier = Barrier::new(2);
    thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                barrier.wait();
                prepare(&repo, &id, &base).unwrap();
            });
        }
    });
    assert_eq!(resolve(&repo, "main").unwrap(), next);
    let tree = base.join("tree");
    assert_eq!(fs::read(tree.join("file")).unwrap(), b"original\n");
    assert_eq!(fs::read(tree.join("dir/bin")).unwrap(), b"\x00\xff\n");
    assert_eq!(
        tree.join("link").read_link().unwrap().to_str(),
        Some("dir/link")
    );
    assert_eq!(fs::read(tree.join("link")).unwrap(), b"original\n");
    assert_eq!(
        tree.join("dir/bin").metadata().unwrap().mode() & 0o777,
        0o755
    );
    assert_eq!(tree.join("file").metadata().unwrap().mode() & 0o777, 0o644);
    for name in [".git", "untracked", "ignored"] {
        assert!(!tree.join(name).exists());
    }
    let inode = base.metadata().unwrap().ino();
    fs::remove_dir_all(&repo).unwrap();
    prepare(&repo, &id, &base).unwrap();
    assert_eq!(base.metadata().unwrap().ino(), inode);
    fs::remove_dir_all(base.join("objects/pack")).unwrap();
    assert!(prepare(&repo, &id, &base).is_err());
}

#[test]
fn wt_01_rejects_escape_chains_loops_and_gitlinks_before_publication() {
    let root = tempdir().unwrap();
    let repo = root.path().join("source");
    let first = fixture(&repo, "sha1");
    symlink(".", repo.join("here")).unwrap();
    for target in [
        "here/../outside",
        "/absolute",
        "loop",
        ".git/index",
        "../outside",
    ] {
        symlink(target, repo.join("loop")).unwrap();
        let id = commit(&repo, "unsafe link");
        let base = root.path().join(&id);
        assert!(prepare(&repo, &id, &base).is_err(), "accepted {target}");
        assert!(!base.exists());
        fs::remove_file(repo.join("loop")).unwrap();
    }
    git(&repo, &["add", "-A"]);
    git(
        &repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000",
            &first,
            "nested",
        ],
    );
    git(&repo, &["commit", "-qm", "gitlink"]);
    let id = resolve(&repo, "main").unwrap();
    let base = root.path().join(&id);
    assert!(prepare(&repo, &id, &base).is_err());
    assert!(!base.exists());
    assert!(!fs::read_dir(root.path()).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".import-")
    }));
}

#[test]
fn wt_01_rejects_incomplete_history_and_stale_publication() {
    let root = tempdir().unwrap();
    let repo = root.path().join("source");
    let first = fixture(&repo, "sha1");
    fs::write(repo.join("file"), "next").unwrap();
    let id = commit(&repo, "next");
    let base = root.path().join(&id);
    fs::create_dir(&base).unwrap();
    assert!(prepare(&repo, &id, &base).is_err());
    fs::remove_dir(&base).unwrap();
    fs::write(repo.join(".git/shallow"), format!("{id}\n")).unwrap();
    fs::remove_file(
        repo.join(".git/objects")
            .join(&first[..2])
            .join(&first[2..]),
    )
    .unwrap();
    assert!(prepare(&repo, &id, &base).is_err());
    assert!(!base.exists());
}

#[test]
fn wt_01_rejects_unsafe_raw_entries_without_a_checkout() {
    let root = tempdir().unwrap();
    let repo = root.path().join("source");
    let first = fixture(&repo, "sha1");
    let blob = git(&repo, &["rev-parse", "HEAD:file"]);
    let mut bad = Vec::new();
    for header in [
        "100644 .git",
        "100644 ..",
        "100644 a/b",
        "100664 invalid-mode",
    ] {
        let mut tree = header.as_bytes().to_vec();
        tree.push(0);
        for n in (0..blob.len()).step_by(2) {
            tree.push(u8::from_str_radix(&blob[n..n + 2], 16).unwrap());
        }
        fs::write(repo.join("raw"), tree).unwrap();
        let tree = git(
            &repo,
            &["hash-object", "--literally", "-w", "-t", "tree", "raw"],
        );
        bad.push((
            header,
            git(&repo, &["commit-tree", &tree, "-m", "invalid tree"]),
        ));
    }
    git(&repo, &["config", "core.bare", "true"]);
    let bare = root.path().join("bare.git");
    fs::rename(repo.join(".git"), &bare).unwrap();
    assert_eq!(resolve(&bare, "main").unwrap(), first);
    prepare(&bare, &first, &root.path().join(&first)).unwrap();
    for (header, id) in bad {
        let base = root.path().join(&id);
        assert!(prepare(&bare, &id, &base).is_err(), "accepted {header}");
        assert!(!base.exists());
    }
}
