#![cfg(target_os = "linux")]

use std::ffi::CString;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt, chown, symlink};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr;
use std::sync::Mutex;

use anyhow::{Context, Result, ensure};
use yeti_worktree::wt_02_overlay::Overlay;

static MOUNT_NAMESPACE: Mutex<()> = Mutex::new(());

struct Workspace {
    layers: PathBuf,
    view: PathBuf,
    uid: u32,
    gid: u32,
}

impl Workspace {
    fn new(root: &Path, uid: u32) -> Result<Self> {
        let gate = root.join(format!("agent-{uid}"));
        let gid = uid + 100;
        fs::create_dir(&gate)?;
        chown(&gate, None, Some(gid))?;
        fs::set_permissions(&gate, Permissions::from_mode(0o710))?;
        Ok(Self {
            layers: root.join(format!("layers-{uid}")),
            view: gate.join("view"),
            uid,
            gid,
        })
    }

    fn overlay(&self, root: &Path) -> Overlay {
        Overlay::new(
            &root.join("sealed/tree"),
            &self.layers,
            &self.view,
            self.uid,
            self.gid,
        )
    }

    fn agent(&self, program: &str, args: &[&str]) -> Result<String> {
        let output = Command::new(program)
            .args(args)
            .uid(self.uid)
            .gid(self.gid)
            .current_dir(&self.view)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").context("missing PATH")?)
            .env("HOME", &self.view)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()?;
        ensure!(
            output.status.success(),
            "{program}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(String::from_utf8(output.stdout)?)
    }
}

fn fixture() -> Result<PathBuf> {
    let disk = std::env::var_os("YETI_OVERLAY_TEST_DIR").context("set YETI_OVERLAY_TEST_DIR")?;
    let root = tempfile::Builder::new()
        .prefix("wt-02-")
        .tempdir_in(disk)?
        .keep();
    fs::set_permissions(&root, Permissions::from_mode(0o711))?;
    let sealed = root.join("sealed");
    let tree = sealed.join("tree");
    fs::create_dir_all(&tree)?;
    fs::set_permissions(sealed, Permissions::from_mode(0o700))?;
    fs::set_permissions(&tree, Permissions::from_mode(0o755))?;
    for name in ["mode", "timestamp", "delete", "rename", "target"] {
        fs::write(tree.join(name), b"original")?;
        fs::set_permissions(tree.join(name), Permissions::from_mode(0o644))?;
    }
    symlink("target", tree.join("link"))?;
    fs::write(tree.join("large"), vec![1u8; 4 * 1024 * 1024])?;
    fs::set_permissions(tree.join("large"), Permissions::from_mode(0o644))?;
    Ok(root)
}

fn busy(result: Result<impl Sized>) {
    let error = result.err().expect("expected a busy error");
    assert_eq!(
        error
            .downcast_ref::<io::Error>()
            .and_then(io::Error::raw_os_error),
        Some(libc::EBUSY),
        "{error:#}"
    );
}

fn commit_mode(ws: &Workspace) -> Result<()> {
    ws.agent("chmod", &["+x", "mode"])?;
    ws.agent("touch", &["-d", "@1000000000", "timestamp"])?;
    ws.agent("git", &["add", "mode"])?;
    ws.agent(
        "git",
        &[
            "-c",
            "user.name=Agent",
            "-c",
            "user.email=agent@example.invalid",
            "commit",
            "-qm",
            "mode",
        ],
    )?;
    assert!(
        ws.agent("git", &["ls-tree", "HEAD", "mode"])?
            .starts_with("100755 ")
    );
    assert_eq!(ws.view.join("timestamp").metadata()?.mtime(), 1000000000);
    assert_eq!(ws.layers.join("upper/mode").metadata()?.uid(), ws.uid);
    ws.agent("chmod", &["-x", "mode"])?;
    assert_eq!(ws.view.join("mode").metadata()?.mode() & 0o111, 0);
    Ok(())
}

#[test]
#[ignore = "requires the NixOS VM and root"]
fn wt_02_overlay_copy_up() -> Result<()> {
    let _guard = MOUNT_NAMESPACE.lock().unwrap_or_else(|e| e.into_inner());
    let root = fixture()?;
    let tree = root.join("sealed/tree");
    let a = Workspace::new(&root, 31101)?;
    let b = Workspace::new(&root, 31102)?;
    let first = a.overlay(&root);
    let second = b.overlay(&root);
    first.mount()?;
    second.mount()?;
    for ws in [&a, &b] {
        let file = ws.view.join("mode").metadata()?;
        assert_eq!((file.uid(), file.gid()), (ws.uid, ws.gid));
        assert_eq!(ws.agent("cat", &["mode"])?, "original");
        assert!(
            ws.agent("cat", &[tree.join("mode").to_str().unwrap()])
                .is_err()
        );
        assert!(
            ws.agent("cat", &[ws.layers.join("lower/mode").to_str().unwrap()])
                .is_err()
        );
        let denied = OpenOptions::new()
            .write(true)
            .open(ws.layers.join("lower/mode"))
            .unwrap_err();
        assert_eq!(denied.raw_os_error(), Some(libc::EROFS));
        ws.agent("git", &["init", "-q", "-b", "work"])?;
        ws.agent("git", &["add", "mode"])?;
        assert_eq!(ws.view.join(".git").metadata()?.uid(), ws.uid);
        assert!(!ws.layers.join("upper/mode").try_exists()?);
    }
    assert!(
        a.agent("cat", &[b.view.join("mode").to_str().unwrap()])
            .is_err()
    );
    commit_mode(&a)?;
    assert!(b.agent("git", &["rev-parse", "--verify", "HEAD"]).is_err());
    a.agent(
        "dd",
        &[
            "if=/dev/zero",
            "of=large",
            "bs=1",
            "count=1",
            "conv=notrunc",
        ],
    )?;
    a.agent("touch", &["new"])?;
    a.agent("rm", &["delete"])?;
    a.agent("mv", &["rename", "moved"])?;
    a.agent("truncate", &["-s", "2", "link"])?;
    assert_eq!(fs::read(a.view.join("target"))?, b"or");
    assert_eq!(fs::read(a.view.join("moved"))?, b"original");
    assert!(!a.view.join("rename").try_exists()? && !a.view.join("delete").try_exists()?);
    let upper = a.layers.join("upper");
    assert!(upper.join("new").is_file() && upper.join("delete").try_exists()?);
    let large = fs::read(upper.join("large"))?;
    assert_eq!(large.len(), 4 * 1024 * 1024);
    assert_eq!(&large[..2], &[0, 1]);
    for path in [&tree, &b.view] {
        assert_eq!(path.join("mode").metadata()?.mode() & 0o777, 0o644);
        assert_ne!(path.join("timestamp").metadata()?.mtime(), 1000000000);
        assert_eq!(fs::read(path.join("target"))?, b"original");
        assert_eq!(fs::read(path.join("large"))?, vec![1u8; large.len()]);
        assert!(path.join("delete").exists() && path.join("rename").exists());
        assert!(!path.join("new").exists() && !path.join("moved").exists());
    }
    first.unmount()?;
    assert!(!first.is_mounted()?);
    assert_eq!(b.agent("cat", &["mode"])?, "original");
    commit_mode(&b)?;
    second.unmount()?;
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
#[ignore = "requires the NixOS VM and root"]
fn wt_02_overlay_busy_restart() -> Result<()> {
    let _guard = MOUNT_NAMESPACE.lock().unwrap_or_else(|e| e.into_inner());
    let root = fixture()?;
    let ws = Workspace::new(&root, 31101)?;
    let view = ws.overlay(&root);
    view.mount()?;
    let held = File::open(ws.view.join("mode"))?;
    busy(view.quiesce());
    busy(view.unmount());
    assert!(ws.overlay(&root).is_mounted()?);
    drop(held);
    ws.overlay(&root).quiesce()?;
    assert!(ws.agent("touch", &["forbidden"]).is_err());
    ws.overlay(&root).resume()?;
    ws.agent("touch", &["saved"])?;
    view.unmount()?;
    ws.overlay(&root).mount()?;
    assert!(ws.view.join("saved").is_file());
    view.unmount()?;
    fs::remove_dir_all(root)?;
    Ok(())
}

fn private_copy(view: &Path, alias: &Path, read_only: bool) -> Result<Child> {
    let path = CString::new(view.as_os_str().as_bytes())?;
    let alias = CString::new(alias.as_os_str().as_bytes())?;
    let mut child = Command::new("cat");
    child.stdin(Stdio::piped()).stdout(Stdio::null());
    unsafe {
        child.pre_exec(move || {
            if libc::unshare(libc::CLONE_NEWNS) != 0
                || libc::mount(
                    ptr::null(),
                    c"/".as_ptr(),
                    ptr::null(),
                    libc::MS_REC | libc::MS_PRIVATE,
                    ptr::null(),
                ) != 0
                || libc::mount(
                    path.as_ptr(),
                    alias.as_ptr(),
                    ptr::null(),
                    libc::MS_BIND,
                    ptr::null(),
                ) != 0
                || libc::umount2(path.as_ptr(), libc::UMOUNT_NOFOLLOW) != 0
                || (read_only
                    && libc::mount(
                        ptr::null(),
                        alias.as_ptr(),
                        ptr::null(),
                        libc::MS_BIND
                            | libc::MS_REMOUNT
                            | libc::MS_RDONLY
                            | libc::MS_NOSUID
                            | libc::MS_NODEV,
                        ptr::null(),
                    ) != 0)
            {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(child.spawn()?)
}

#[test]
#[ignore = "requires the NixOS VM and root"]
fn wt_02_overlay_private_namespace() -> Result<()> {
    let _guard = MOUNT_NAMESPACE.lock().unwrap_or_else(|e| e.into_inner());
    let root = fixture()?;
    let ws = Workspace::new(&root, 31101)?;
    let view = ws.overlay(&root);
    let alias = root.join("private");
    fs::create_dir(&alias)?;
    for read_only in [false, true] {
        view.mount()?;
        let mut child = private_copy(&ws.view, &alias, read_only)?;
        busy(view.quiesce());
        busy(ws.overlay(&root).is_mounted());
        busy(ws.overlay(&root).mount());
        busy(ws.overlay(&root).unmount());
        let private =
            PathBuf::from(format!("/proc/{}/root", child.id())).join(alias.strip_prefix("/")?);
        assert_eq!(fs::read(private.join("mode"))?, b"original");
        let write = fs::write(private.join("late"), "last write");
        if read_only {
            assert_eq!(write.unwrap_err().raw_os_error(), Some(libc::EROFS));
        } else {
            write?;
        }
        drop(child.stdin.take());
        assert!(child.wait()?.success());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while let Err(error) = ws.overlay(&root).mount() {
            if std::time::Instant::now() >= deadline {
                return Err(error);
            }
            busy(Err::<(), _>(error));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        view.quiesce()?;
        assert_eq!(fs::read(ws.view.join("late"))?, b"last write");
        view.unmount()?;
    }
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
#[ignore = "requires the NixOS VM and root"]
fn wt_02_overlay_reject_unknown_mount() -> Result<()> {
    let _guard = MOUNT_NAMESPACE.lock().unwrap_or_else(|e| e.into_inner());
    let root = fixture()?;
    let ws = Workspace::new(&root, 31101)?;
    let view = ws.overlay(&root);
    view.mount()?;
    let tree = root.join("sealed/tree");
    let duplicate = Overlay::new(&tree, &ws.layers, &root.join("other/view"), ws.uid, ws.gid);
    assert!(duplicate.mount().is_err());
    assert!(duplicate.unmount().is_err());
    assert!(view.is_mounted()?);
    view.unmount()?;
    assert!(
        Command::new("mount")
            .args(["-n", "-o", "bind,nodev,nosuid,ro"])
            .arg(&tree)
            .arg(&ws.view)
            .status()?
            .success()
    );
    assert!(view.is_mounted().is_err());
    assert!(view.mount().is_err());
    assert!(view.unmount().is_err());
    assert_eq!(fs::read(ws.view.join("mode"))?, b"original");
    assert!(
        Command::new("umount")
            .arg("-n")
            .arg(&ws.view)
            .status()?
            .success()
    );
    let original = root.join("original");
    fs::rename(ws.layers.join("upper"), &original)?;
    symlink(&original, ws.layers.join("upper"))?;
    assert!(view.mount().is_err());
    assert!(!ws.layers.join("lower/mode").try_exists()?);
    fs::remove_dir_all(root)?;
    Ok(())
}
