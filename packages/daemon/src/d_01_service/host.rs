use std::fs::{self, DirBuilder, File, Metadata, Permissions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, chown};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, ensure};
use yeti_protocol::valid_name;
use yeti_worktree::wt_02_overlay::Overlay;

use super::ROOT;
use crate::d_01_registry::Config;

const DIRECTORIES: [(&str, u32); 6] = [
    ("registry", 0o700),
    ("bases", 0o700),
    ("layers", 0o700),
    ("staging", 0o700),
    ("views", 0o711),
    ("saved", 0o711),
];

pub fn id() -> Result<String> {
    let value = fs::read_to_string("/proc/sys/kernel/random/uuid")?
        .trim()
        .to_owned();
    ensure!(
        valid_name(&value) && value.len() == 36,
        "invalid kernel UUID"
    );
    Ok(value)
}

pub fn present(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn trusted(path: &Path) -> Result<Metadata> {
    let meta = path
        .symlink_metadata()
        .with_context(|| path.display().to_string())?;
    ensure!(
        meta.uid() == 0
            && !meta.is_symlink()
            && (meta.mode() & 0o022 == 0
                || (path == Path::new("/nix/store") && meta.mode() & 0o1002 == 0o1000)),
        "unsafe service path: {}",
        path.display()
    );
    Ok(meta)
}

pub fn controlled(path: &Path) -> Result<()> {
    ensure!(path.is_absolute(), "expected absolute path");
    for ancestor in path.ancestors() {
        ensure!(trusted(ancestor)?.is_dir(), "expected a service directory");
    }
    Ok(())
}

pub fn config(path: &Path) -> Result<Config> {
    let file = path.canonicalize()?;
    controlled(file.parent().context("missing config directory")?)?;
    ensure!(trusted(&file)?.is_file(), "invalid config file");
    let config: Config = serde_json::from_reader(File::open(file)?)?;
    config.validate()?;
    for repo in config.repositories.values() {
        let path = &repo.path;
        ensure!(
            path.canonicalize()? == *path
                && !Path::new(ROOT).starts_with(path)
                && DIRECTORIES
                    .iter()
                    .all(|(name, _)| !path.starts_with(Path::new(ROOT).join(name))),
            "invalid repository location"
        );
        controlled(path)?;
        let dot_git = path.join(".git");
        let admin = if present(&dot_git)? { &dot_git } else { path };
        controlled(admin)?;
        controlled(&admin.join("objects"))?;
        ensure!(
            trusted(&admin.join("config"))?.is_file(),
            "invalid repository config"
        );
    }
    Ok(config)
}

pub fn chmod(path: &Path, mode: u32) -> Result<()> {
    fs::set_permissions(path, Permissions::from_mode(mode))?;
    Ok(())
}

pub fn directory(path: &Path, mode: u32) -> Result<()> {
    if !present(path)? {
        DirBuilder::new().mode(0o700).create(path)?;
        File::open(path.parent().context("missing parent")?)?.sync_all()?;
    }
    controlled(path)?;
    chmod(path, mode)?;
    Ok(())
}

pub fn grant(path: &Path, uid: u32, list: bool) -> Result<()> {
    controlled(path)?;
    let access = if list { "r-x" } else { "--x" };
    let acl = format!("u::rwx,u:{uid}:{access},g::---,m::{access},o::---");
    let status = Command::new("setfacl")
        .args(["--set", &acl, "--"])
        .arg(path)
        .status()
        .context("run setfacl")?;
    ensure!(status.success(), "cannot set owner gate");
    Ok(())
}

pub fn no_mounts(path: &Path) -> Result<()> {
    let prefix = path.to_str().context("invalid service path")?;
    for line in fs::read_to_string("/proc/self/mountinfo")?.lines() {
        let mount = line.split(' ').nth(4).context("missing mount path")?;
        ensure!(
            !Path::new(mount).starts_with(prefix),
            io::Error::from_raw_os_error(libc::EBUSY)
        );
    }
    Ok(())
}

pub fn discard(path: &Path) -> Result<()> {
    if present(path)? {
        controlled(path)?;
        no_mounts(path)?;
        fs::remove_dir_all(path)?;
        File::open(path.parent().context("missing parent")?)?.sync_all()?;
    }
    Ok(())
}

pub fn collect(base: &Path, staging: &Path) -> Result<()> {
    controlled(base)?;
    no_mounts(base)?;
    let retired = staging.join(format!("retired-{}", id()?));
    fs::rename(base, &retired)?;
    File::open(base.parent().context("missing base parent")?)?.sync_all()?;
    File::open(staging)?.sync_all()?;
    discard(&retired)
}

pub fn lock(root: &Path) -> Result<File> {
    controlled(root)?;
    let file = File::open(root)?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(io::Error::last_os_error()).context("lock data mount");
    }
    let table = fs::read_to_string("/proc/self/mountinfo")?;
    let mut entries = table
        .lines()
        .filter(|line| line.split(' ').nth(4) == Some(ROOT));
    let line = entries.next().context("missing dedicated data mount")?;
    let (mount, fs) = line.split_once(" - ").context("invalid mount table")?;
    let options = mount.split(' ').nth(5).context("missing mount flags")?;
    ensure!(
        entries.next().is_none()
            && fs.starts_with("ext4 ")
            && !mount.contains(" shared:")
            && !mount.contains(" master:")
            && ["rw", "nodev", "nosuid"]
                .iter()
                .all(|flag| options.split(',').any(|o| o == *flag)),
        "requires a private ext4 data mount with rw,nodev,nosuid"
    );
    chmod(root, 0o711)?;
    for (name, mode) in DIRECTORIES {
        directory(&root.join(name), mode)?;
    }
    file.sync_all()?;
    Ok(file)
}

pub fn sync(path: &Path) -> Result<()> {
    let file = File::open(path)?;
    if unsafe { libc::syncfs(file.as_raw_fd()) } != 0 {
        return Err(io::Error::last_os_error()).context("sync workspace");
    }
    Ok(())
}

pub fn objects(base: &Path, alias: &Path, create: bool) -> Result<()> {
    let source = base.join("objects/pack");
    controlled(&source)?;
    let pack = alias.join("pack");
    if create {
        fs::create_dir(alias)?;
        fs::create_dir(&pack)?;
    }
    controlled(&pack)?;
    let mut count = 0;
    for entry in source.read_dir()? {
        let entry = entry?;
        let meta = trusted(&entry.path())?;
        ensure!(
            meta.is_file() && meta.mode() & 0o222 == 0,
            "unsealed object file"
        );
        let target = pack.join(entry.file_name());
        if create {
            fs::hard_link(entry.path(), &target)?;
        }
        let linked = trusted(&target)?;
        ensure!(
            linked.dev() == meta.dev() && linked.ino() == meta.ino(),
            "wrong object alias"
        );
        count += 1;
    }
    ensure!(count >= 2, "missing pack files");
    if create {
        chmod(&pack, 0o555)?;
        chmod(alias, 0o555)?;
    }
    Ok(())
}

fn probe_view(tree: &Path, view: &Path, uid: u32) -> Result<()> {
    let run = |program: &str, args: &[&str], file: &str| -> Result<Vec<u8>> {
        let output = Command::new(program)
            .uid(uid)
            .gid(uid)
            .args(args)
            .arg(view.join(file))
            .output()?;
        ensure!(
            output.status.success(),
            "owner probe {program}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(output.stdout)
    };
    ensure!(
        run("cat", &[], "tracked")? == b"base",
        "incorrect probe contents"
    );
    run("chmod", &["+x"], "tracked")?;
    run("touch", &["-d", "@1000000000"], "tracked")?;
    run("truncate", &["-s", "1"], "tracked")?;
    ensure!(run("cat", &[], "tracked")? == b"b", "copy-up failed");
    run("rm", &[], "tracked")?;
    run("touch", &[], "new")?;
    ensure!(fs::read(tree.join("tracked"))? == b"base", "lower changed");
    Ok(())
}

pub fn probe(root: &Path, uid: u32) -> Result<()> {
    let path = tempfile::Builder::new()
        .prefix("probe-")
        .tempdir_in(root)?
        .keep();
    let tree = path.join("base/tree");
    let gate = path.join("gate");
    let view = gate.join("view");
    let layers = path.join("layers");
    directory(&path.join("base"), 0o700)?;
    directory(&tree, 0o755)?;
    chown(&tree, None, Some(0))?;
    let tracked = tree.join("tracked");
    fs::write(&tracked, b"base")?;
    chmod(&tracked, 0o644)?;
    chown(&tracked, None, Some(0))?;
    let overlay = Overlay::new(&tree, &layers, &view, uid, uid);
    overlay.mount()?;
    chmod(&path, 0o711)?;
    let result = grant(&gate, uid, false).and_then(|()| probe_view(&tree, &view, uid));
    chmod(&gate, 0o700)?;
    overlay.quiesce()?;
    overlay.unmount()?;
    discard(&path)?;
    result
}
