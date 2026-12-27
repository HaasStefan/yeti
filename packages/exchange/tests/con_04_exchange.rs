use serde_json::json;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use tempfile::TempDir;
use yeti_exchange::{Action, run};

fn command(repo: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ]);
    cmd
}

fn git(repo: &Path, args: &[&str]) -> String {
    let output = command(repo).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn checkout() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(
        root,
        &[
            "init",
            "-q",
            "-b",
            "main",
            "--template=",
            "--object-format=sha1",
        ],
    );
    fs::write(root.join("tracked"), "committed\n").unwrap();
    fs::write(root.join("deleted"), "source\n").unwrap();
    fs::write(root.join(".gitignore"), "ignored\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    fs::write(root.join("tracked"), "staged\n").unwrap();
    git(root, &["add", "tracked"]);
    fs::write(root.join("tracked"), "edited\n").unwrap();
    fs::remove_file(root.join("deleted")).unwrap();
    fs::write(root.join("new file"), "untracked\n").unwrap();
    fs::write(root.join("ignored"), "secret\n").unwrap();
    dir
}

fn sync(dirty: bool) -> Action {
    Action::Sync {
        revision: "HEAD".into(),
        include_dirty: dirty,
    }
}

fn export(branch: &str) -> Action {
    Action::Export {
        workspace: "fix".into(),
        branch: branch.into(),
    }
}

fn blob(root: &Path, bytes: &[u8]) -> Command {
    let mut child = command(root)
        .args(["hash-object", "-w", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let mut peer = command(root);
    peer.args([
        "cat-file",
        "blob",
        String::from_utf8(output.stdout).unwrap().trim(),
    ]);
    peer
}

#[test]
fn con_04_export_verifies_complete_pack_and_creates_only_one_ref() {
    let host = checkout();
    let root = host.path();
    let guest = checkout();
    git(guest.path(), &["commit", "-qm", "guest"]);
    let id = git(guest.path(), &["rev-parse", "HEAD"]);
    let index = fs::read(root.join(".git/index")).unwrap();
    let head = git(root, &["rev-parse", "HEAD"]);
    let mut response = format!("{}\n", json!({"ok":true,"data":{"commit":id}})).into_bytes();
    let output = command(guest.path())
        .args(["pack-objects", "--stdout", "--all"])
        .output()
        .unwrap();
    assert!(output.status.success());
    response.extend(output.stdout);
    let mut corrupt = response.clone();
    corrupt.pop();
    let bad = run(root, blob(root, &corrupt), export("review")).unwrap();
    assert_eq!(bad["error"], "invalid", "{bad}");
    assert!(!root.join(".git/refs/heads/review").exists());
    let imported = run(root, blob(root, &response), export("review")).unwrap();
    assert_eq!(
        imported,
        json!({"ok":true,"data":{"commit":id, "branch":"review"}})
    );
    assert_eq!(git(root, &["show", "review:tracked"]), "staged");
    assert_eq!(git(root, &["rev-parse", "HEAD"]), head);
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(root.join("tracked")).unwrap(), b"edited\n");
    assert_eq!(fs::read(root.join("new file")).unwrap(), b"untracked\n");
    assert!(!root.join("deleted").exists());
    for name in ["main", "review"] {
        let reply = run(root, Command::new("not-run"), export(name)).unwrap();
        assert_eq!(reply["error"], "conflict", "{reply}");
    }
    for name in ["HEAD", "refs/tags/x", "../new", "-x", "a\nb"] {
        let reply = run(root, Command::new("not-run"), export(name)).unwrap();
        assert_eq!(reply["error"], "invalid", "{reply}");
    }
}

#[test]
fn con_04_vm_errors_exec_status_and_bounded_replies() {
    let host = checkout();
    let root = host.path();
    let vm = || Action::Vm {
        args: vec!["inspect".into(), "missing".into()],
    };
    let denied = json!({"ok":false,"error":"denied","message":"Check access."});
    let reply = run(root, blob(root, format!("{denied}\n").as_bytes()), vm()).unwrap();
    assert_eq!(reply, denied);
    let result = json!({"ok":true,"data":{"stdout":"a\n","stderr":"b\n","exit_code":42}});
    let exec = Action::Exec {
        workspace: "fix".into(),
        args: vec!["false".into()],
    };
    assert_eq!(
        run(root, blob(root, format!("{result}\n").as_bytes()), exec).unwrap(),
        result
    );
    for malformed in [
        format!("{denied}"),
        format!("{denied}\n{denied}\n"),
        " ".repeat(1024 * 1024),
    ] {
        let reply = run(root, blob(root, malformed.as_bytes()), vm()).unwrap();
        assert_eq!(reply["error"], "unavailable");
    }
}

#[test]
fn con_04_rejects_unsupported_object_format_and_ambiguous_revisions() {
    let host = checkout();
    let root = host.path();
    git(root, &["tag", "main"]);
    for rev in ["main", "--all", "HEAD~1", "refs/remotes/origin/main"] {
        let action = Action::Sync {
            revision: rev.into(),
            include_dirty: false,
        };
        let reply = run(root, Command::new("not-run"), action).unwrap();
        assert_eq!(reply["error"], "invalid", "{reply}");
    }
    let other = tempfile::tempdir().unwrap();
    git(other.path(), &["init", "-q", "--object-format=sha256"]);
    let reply = run(other.path(), Command::new("not-run"), sync(false)).unwrap();
    assert_eq!(reply["error"], "invalid");
    assert!(reply["message"].as_str().unwrap().contains("SHA-1"));
}

#[test]
fn con_04_sync_pins_committed_or_explicit_dirty_input() {
    let host = checkout();
    let root = host.path();
    fs::create_dir_all(root.join(".git/info")).unwrap();
    fs::write(root.join(".git/info/attributes"), "tracked filter=test\n").unwrap();
    git(root, &["config", "filter.test.clean", "false"]);
    git(root, &["config", "filter.test.required", "true"]);
    let index = fs::read(root.join(".git/index")).unwrap();
    let refs = git(root, &["show-ref"]);
    let head = git(root, &["rev-parse", "HEAD"]);
    let mut snapshot = None;
    for dirty in [false, true, true] {
        let peer = tempfile::tempdir().unwrap();
        git(peer.path(), &["init", "-q"]);
        let mut recorder = command(peer.path());
        recorder.args(["hash-object", "-w", "--stdin"]);
        let lost = run(root, recorder, sync(dirty)).unwrap();
        assert_eq!(lost["error"], "unavailable", "{lost}");
        let recorded = git(
            peer.path(),
            &[
                "cat-file",
                "--batch-all-objects",
                "--batch-check=%(objectname)",
            ],
        );
        let data = command(peer.path())
            .args(["cat-file", "blob", &recorded])
            .output()
            .unwrap();
        assert!(data.status.success());
        let mut split = data.stdout.splitn(2, |b| *b == b'\n');
        let header: serde_json::Value = serde_json::from_slice(split.next().unwrap()).unwrap();
        let id = header["commit"].as_str().unwrap();
        let receipt = json!({"ok":true,"data":{"commit":id}});
        let reply = blob(peer.path(), format!("{receipt}\n").as_bytes());
        assert_eq!(run(root, reply, sync(dirty)).unwrap(), receipt);
        let pack = peer.path().join("pack");
        fs::write(&pack, split.next().unwrap()).unwrap();
        let stage = tempfile::tempdir().unwrap();
        let dir = stage.path();
        git(dir, &["init", "-q"]);
        let status = command(dir)
            .args(["index-pack", "--stdin", "--strict"])
            .stdin(fs::File::open(pack).unwrap())
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        let paths = git(dir, &["ls-tree", "-r", "--name-only", id]);
        let tracked = git(dir, &["show", &format!("{id}:tracked")]);
        if dirty {
            assert_eq!(git(dir, &["rev-parse", &format!("{id}^")]), head);
            assert_eq!(paths, ".gitignore\nnew file\ntracked");
            assert_eq!(tracked, "edited");
            assert_eq!(snapshot.get_or_insert(id.to_owned()), id);
        } else {
            assert_eq!(id, head);
            assert_eq!(paths, ".gitignore\ndeleted\ntracked");
            assert_eq!(tracked, "committed");
        }
        assert_eq!(git(root, &["show-ref"]), refs);
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
        assert_eq!(fs::read(root.join("tracked")).unwrap(), b"edited\n");
    }
}
