use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::Command;

use anyhow::{Result, ensure};
use tempfile::tempdir_in;
use yeti_ci::ci_01_contract::{
    Assignment, AttemptKey, BlobRef, Change, ChangeKind, Manifest, Reservation, RunKey, Scope,
    Stage,
};
use yeti_ci::ci_01_worker::{
    combine, confirmed_stopped, execute, failure_category, pin, publish_from, safe_category,
    verify_stage,
};
use yeti_task::model::Access;
use yeti_task::task_05_cache::{Blobs, collect_changes, observe};

fn git(root: &Path, args: &[&str]) -> Result<String> {
    let result = Command::new("git")
        .current_dir(root)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            "user.name=CI",
            "-c",
            "user.email=ci@example.test",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()?;
    ensure!(
        result.status.success(),
        "Git fixture failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(String::from_utf8(result.stdout)?.trim().into())
}

fn fixture(root: &Path, format: &str) -> Result<RunKey> {
    git(
        root,
        &["init", "--template=", &format!("--object-format={format}")],
    )?;
    assert!(pin(root).is_err());
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/file"), "before")?;
    fs::write(root.join("src.rs"), "source")?;
    fs::write(root.join(".gitignore"), "ignored\n")?;
    for name in ["src", "src.rs", "src/file", ".gitignore"] {
        let mode = if name == "src" { 0o755 } else { 0o644 };
        fs::set_permissions(root.join(name), Permissions::from_mode(mode))?;
    }
    git(root, &["add", "."])?;
    git(root, &["commit", "-m", "source"])?;
    let snapshot = pin(root)?;
    assert_eq!(snapshot.commit, git(root, &["rev-parse", "HEAD"])?);
    assert_eq!(snapshot.tree, git(root, &["rev-parse", "HEAD^{tree}"])?);
    Ok(RunKey {
        scope: Scope {
            repo: "demo".into(),
            project: "build".into(),
        },
        snapshot,
        run_id: "run-1".into(),
        graph_digest: "a".repeat(64),
    })
}

#[test]
fn ci_01_transfer_pins_raw_bytes_index_modes_and_ignored_inputs() -> Result<()> {
    for format in ["sha1", "sha256"] {
        let temp = tempdir_in(".")?;
        let root = temp.path();
        assert!(pin(root).is_err());
        let run = fixture(root, format)?;
        for name in ["extra", "ignored"] {
            fs::write(root.join(name), b"x")?;
            assert!(pin(root).is_err());
            fs::remove_file(root.join(name))?;
        }
        fs::create_dir(root.join("empty"))?;
        assert!(pin(root).is_err());
        fs::remove_dir(root.join("empty"))?;
        let input = root.join("src/file");
        fs::set_permissions(&input, Permissions::from_mode(0o600))?;
        assert!(pin(root).is_err());
        fs::set_permissions(&input, Permissions::from_mode(0o644))?;
        git(root, &["update-index", "--assume-unchanged", "src/file"])?;
        fs::write(&input, "change")?;
        assert!(pin(root).is_err());
        git(root, &["update-index", "--no-assume-unchanged", "src/file"])?;
        git(root, &["add", "src/file"])?;
        fs::write(&input, "before")?;
        assert!(pin(root).is_err());
        git(root, &["add", "src/file"])?;
        assert_eq!(pin(root)?, run.snapshot);
    }
    Ok(())
}

fn outputs() -> Result<(Stage, Blobs)> {
    let temp = tempdir_in(".")?;
    let root = temp.path();
    fs::create_dir(root.join("src"))?;
    fs::set_permissions(root.join("src"), Permissions::from_mode(0o755))?;
    fs::write(root.join("src/file"), "before")?;
    fs::set_permissions(root.join("src/file"), Permissions::from_mode(0o644))?;
    let mut observations = vec![
        observe(root, "src/file", Access::Read)?,
        observe(root, "dist", Access::Absent)?,
        observe(root, "src", Access::Enumerate)?,
    ];
    fs::remove_file(root.join("src/file"))?;
    fs::create_dir(root.join("dist"))?;
    fs::set_permissions(root.join("dist"), Permissions::from_mode(0o750))?;
    fs::write(root.join("dist/run"), b"artifact")?;
    fs::set_permissions(root.join("dist/run"), Permissions::from_mode(0o751))?;
    let paths = ["dist", "dist/run", "src/file"].map(String::from);
    for path in &paths {
        let kind = if path == "src/file" {
            Access::Delete
        } else {
            Access::Write
        };
        observations.push(observe(root, path, kind)?);
    }
    let (changes, blobs) = collect_changes(root, &paths)?;
    Ok((
        Stage {
            observations,
            outputs: Manifest {
                changes: changes.into_iter().map(Change::from).collect(),
            },
        },
        blobs,
    ))
}

#[test]
fn ci_01_transfer_rechecks_preimages_outputs_and_rolls_back() -> Result<()> {
    let temp = tempdir_in(".")?;
    let root = temp.path();
    let run = fixture(root, "sha1")?;
    let (stage, blobs) = outputs()?;
    for index in [0, 2, 3, 4] {
        let mut invalid = stage.clone();
        invalid.observations[index].digest = Some("0".repeat(64));
        assert!(verify_stage(root, &invalid, &blobs).is_err());
        assert_eq!(pin(root)?, run.snapshot);
    }
    let mut missing = stage.clone();
    missing.observations.remove(0);
    assert!(verify_stage(root, &missing, &blobs).is_err());
    assert_eq!(pin(root)?, run.snapshot);
    verify_stage(root, &stage, &blobs)?;
    assert_eq!(fs::read(root.join("dist/run"))?, b"artifact");
    assert!(!root.join("src/file").exists());
    Ok(())
}

#[test]
fn ci_01_transfer_publishes_complete_results_once() -> Result<()> {
    let temp = tempdir_in(".")?;
    let results = tempdir_in(".")?;
    let source = temp.path();
    let run = fixture(source, "sha256")?;
    let parent = results.path().canonicalize()?;
    let destination = parent.join(&run.run_id);
    let (stage, blobs) = outputs()?;
    let publish =
        |outputs: &Manifest, data: &Blobs| publish_from(source, &destination, &run, outputs, data);
    let mut corrupt = blobs.clone();
    corrupt.values_mut().next().unwrap()[0] ^= 1;
    let mut partial = blobs.clone();
    partial.values_mut().next().unwrap().pop();
    for broken in [Blobs::new(), corrupt, partial] {
        assert!(publish(&stage.outputs, &broken).is_err());
        assert_eq!(parent.read_dir()?.count(), 0);
    }
    let mut invalid = stage.outputs.clone();
    invalid.changes[1].blob.as_mut().unwrap().size += 1;
    assert!(publish(&invalid, &blobs).is_err());
    let mut invalid = stage.outputs.clone();
    invalid.changes[1].mode |= 0o4000;
    assert!(publish(&invalid, &blobs).is_err());
    let mut invalid = stage.outputs.clone();
    invalid.changes[1].path = "missing/child".into();
    assert!(publish(&invalid, &blobs).is_err());
    let mut wrong = run.clone();
    wrong.snapshot.tree = "0".repeat(64);
    assert!(publish_from(source, &destination, &wrong, &stage.outputs, &blobs).is_err());
    let links = tempdir_in(".")?;
    let alias = links.path().join("alias");
    symlink(&parent, &alias)?;
    assert!(
        publish_from(
            source,
            &alias.join(&run.run_id),
            &run,
            &stage.outputs,
            &blobs
        )
        .is_err()
    );
    fs::remove_file(alias)?;
    assert_eq!(parent.read_dir()?.count(), 0);
    publish(&stage.outputs, &blobs)?;
    assert_eq!(fs::read(destination.join("src.rs"))?, b"source");
    assert_eq!(fs::read(destination.join("dist/run"))?, b"artifact");
    for (path, mode) in [("dist", 0o750), ("dist/run", 0o751)] {
        assert_eq!(
            destination.join(path).metadata()?.permissions().mode() & 0o777,
            mode
        );
    }
    assert!(!destination.join("src/file").exists());
    assert!(!destination.join(".git").exists());
    assert!(publish(&Manifest::default(), &Blobs::new()).is_err());
    assert_eq!(fs::read(destination.join("dist/run"))?, b"artifact");
    assert_eq!(parent.read_dir()?.count(), 1);
    assert_eq!(pin(source)?, run.snapshot);
    Ok(())
}

#[test]
fn ci_01_transfer_rejects_links_escapes_and_overlapping_writers() -> Result<()> {
    let temp = tempdir_in(".")?;
    let outside = tempdir_in(".")?;
    let root = temp.path();
    let run = fixture(root, "sha1")?;
    let other = outside.path().canonicalize()?.join("file");
    fs::write(&other, b"before")?;
    let (stage, blobs) = outputs()?;
    let input = |name| -> Result<_> {
        Ok(Stage {
            observations: vec![observe(root, name, Access::Read)?],
            outputs: Manifest::default(),
        })
    };
    symlink("src.rs", root.join("alias"))?;
    assert!(verify_stage(root, &input("alias")?, &Blobs::new()).is_err());
    fs::remove_file(root.join("alias"))?;
    fs::remove_file(root.join("src/file"))?;
    symlink(&other, root.join("src/file"))?;
    assert!(pin(root).is_err());
    assert!(verify_stage(root, &stage, &blobs).is_err());
    fs::remove_file(root.join("src/file"))?;
    fs::hard_link(&other, root.join("src/file"))?;
    assert!(pin(root).is_err());
    assert!(verify_stage(root, &input("src/file")?, &Blobs::new()).is_err());
    assert!(verify_stage(root, &stage, &blobs).is_err());
    fs::remove_file(root.join("src/file"))?;
    fs::remove_dir(root.join("src"))?;
    symlink(other.parent().unwrap(), root.join("src"))?;
    assert!(verify_stage(root, &stage, &blobs).is_err());
    assert_eq!(fs::read(other)?, b"before");
    let file = |path: &str| Manifest {
        changes: vec![Change {
            path: path.into(),
            kind: ChangeKind::File,
            mode: 0o644,
            blob: Some(BlobRef::new(b"value")),
        }],
    };
    assert!(combine(&[&file("a"), &file("a")]).is_err());
    assert!(combine(&[&file("a/b"), &file("a")]).is_err());
    assert!(combine(&[&file("../other")]).is_err());
    assert!(combine(&[&file(".Git/HEAD")]).is_err());
    assert_eq!(combine(&[&file("a"), &file("b")])?.changes.len(), 2);
    let assignment = Assignment {
        key: AttemptKey {
            run,
            task_id: "build".into(),
            attempt: 1,
            worker_id: "local".into(),
            lease_id: "lease".into(),
        },
        task: serde_json::from_str(r#"{"id":"build","name":"Build","command":["not-executed"]}"#)?,
        reservation: Reservation {
            cpu: 1,
            memory_mib: 512,
        },
        inputs: file("input"),
        lease_ms: 30_000,
    };
    assert!(execute(&assignment, &Blobs::new(), &|| true)?.is_none());
    let error = execute(&assignment, &Blobs::new(), &|| false).unwrap_err();
    assert_eq!(failure_category(&error), "ci_input_transfer");
    assert!(confirmed_stopped(&error));
    assert!(safe_category(&failure_category(&error)));
    assert!(!safe_category("ci_input_transfer /workspace/data"));
    assert!(!safe_category("fspy_private_data"));
    let unknown = anyhow::anyhow!("private log or unrelated transport error");
    assert_eq!(failure_category(&unknown), "ci_unknown");
    assert!(!confirmed_stopped(&unknown));
    Ok(())
}
