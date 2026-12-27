#![cfg(target_os = "linux")]

use std::ffi::CString;
use std::fs::{self, DirBuilder, File, Metadata};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, chown};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use tempfile::NamedTempFile;

mod kernel;

pub struct Overlay {
    tree: PathBuf,
    layers: PathBuf,
    view: PathBuf,
    uid: u32,
    gid: u32,
}

const CLEAR: u64 = 0;
const PENDING: u64 = u64::MAX;

struct State<'a> {
    overlay: &'a Overlay,
    layers_lock: File,
    _view_lock: File,
    identity: String,
    boot: String,
    lower: u64,
    merged: u64,
    live: Option<kernel::Mount>,
}

impl Overlay {
    pub fn new(tree: &Path, layers: &Path, view: &Path, uid: u32, gid: u32) -> Self {
        Self {
            tree: tree.into(),
            layers: layers.into(),
            view: view.into(),
            uid,
            gid,
        }
    }

    pub fn mount(&self) -> Result<()> {
        let mut state = self.open(true)?;
        if state.live.is_some() {
            return state.resume();
        }
        if state.lower == CLEAR {
            state.bind_lower()?;
        }
        state.attach(false)
    }

    pub fn is_mounted(&self) -> Result<bool> {
        let state = self.open(false)?;
        if state.live.is_some() {
            return Ok(true);
        }
        ensure!(state.merged == CLEAR && state.lower == CLEAR, busy());
        Ok(false)
    }

    pub fn quiesce(&self) -> Result<()> {
        let mut state = self.open(false)?;
        if state.live.is_some() {
            state.release()?;
        }
        ensure!(state.lower != CLEAR, "missing lower mount");
        state.attach(true)
    }

    pub fn resume(&self) -> Result<()> {
        self.open(false)?.resume()
    }

    pub fn unmount(&self) -> Result<()> {
        let mut state = self.open(false)?;
        if state.live.is_some() {
            state.release()?;
        }
        ensure!(state.merged == CLEAR, busy());
        if state.lower != CLEAR {
            kernel::unmount(&self.layers.join("lower"))?;
            state.lower = CLEAR;
            state.save()?;
        }
        Ok(())
    }

    fn open(&self, create: bool) -> Result<State<'_>> {
        ensure!(unsafe { libc::geteuid() } == 0, "requires host root");
        ensure!(
            (1..u32::MAX).contains(&self.uid) && (1..u32::MAX).contains(&self.gid),
            "invalid workspace owner"
        );
        let paths = [&self.tree, &self.layers, &self.view];
        for path in paths {
            let text = path.to_str().context("invalid service path")?;
            ensure!(
                path.is_absolute()
                    && !text
                        .split('/')
                        .skip(1)
                        .any(|s| matches!(s, "" | "." | ".."))
                    && text
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"/-._".contains(&c)),
                "invalid service path: {text}"
            );
            ensure!(
                paths.iter().filter(|other| other.starts_with(path)).count() == 1,
                "overlapping service paths"
            );
        }
        let tree = service_dir(&self.tree, false)?;
        ensure!(tree.gid() == 0, "expected a root-owned base");
        let parent = self.view.parent().context("no view parent")?;
        service_dir(parent, create)?;
        let view_lock = lock(parent)?;
        let layers = service_dir(&self.layers, create)?;
        ensure!(layers.mode() & 0o077 == 0, "layers must be private");
        let layers_lock = lock(&self.layers)?;
        kernel::require_ext4(&self.layers)?;
        ensure!(tree.dev() == layers.dev(), "base must be on the data disk");

        let upper = self.layers.join("upper");
        let work = self.layers.join("work");
        let lower = self.layers.join("lower");
        let record = self.layers.join("mount-state");
        let fresh = missing(&record)?;
        if fresh {
            ensure!(create && empty(&self.layers)?, "missing overlay identity");
            if missing(&self.view)? {
                DirBuilder::new().mode(0o700).create(&self.view)?;
            }
            ensure!(
                kernel::mounted(&self.view)?.is_none(),
                "view already mounted"
            );
            check_unmounted(&self.view)?;
            for dir in [&upper, &work, &lower] {
                DirBuilder::new().mode(0o700).create(dir)?;
            }
            chown(&upper, Some(self.uid), Some(self.gid))?;
        }
        for path in [&upper, &work] {
            ensure!(kernel::mounted(path)?.is_none(), "unexpected layer mount");
        }
        let upper_meta = directory(&upper)?;
        let work_meta = directory(&work)?;
        ensure!(
            upper_meta.uid() == self.uid && work_meta.uid() == 0,
            "wrong layer owner"
        );
        let identity = format!(
            "v1 {} {} {} {} {} {} {} {} {}",
            self.uid,
            self.gid,
            self.tree.display(),
            self.layers.display(),
            self.view.display(),
            tree.ino(),
            layers.ino(),
            upper_meta.ino(),
            work_meta.ino()
        );
        let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")?
            .trim()
            .to_owned();
        ensure!(boot.len() == 36, "missing kernel boot ID");
        let mut state = State {
            overlay: self,
            layers_lock,
            _view_lock: view_lock,
            identity,
            boot,
            lower: CLEAR,
            merged: CLEAR,
            live: None,
        };
        if fresh {
            state.save()?;
        } else {
            state.load(&record)?;
        }
        if let Some(mount) = kernel::mounted(&lower)? {
            ensure!(mount.id == state.lower, "unknown lower mount");
            self.check_lower(&mount)?;
        } else {
            ensure!(
                state.lower == CLEAR || state.merged == CLEAR,
                "missing lower"
            );
            check_unmounted(&lower)?;
            state.lower = CLEAR;
        }
        if let Some(mount) = kernel::mounted(&self.view)? {
            ensure!(
                state.lower != CLEAR && mount.id == state.merged,
                "unknown view mount"
            );
            self.check_view(&mount)?;
            state.live = Some(mount);
        } else {
            check_unmounted(&self.view)?;
        }
        Ok(state)
    }

    fn check_lower(&self, mount: &kernel::Mount) -> Result<()> {
        let base = directory(&self.tree)?;
        let mapped = directory(&self.layers.join("lower"))?;
        ensure!(
            mount.kind == "ext4"
                && mount.read_only
                && mapped.dev() == base.dev()
                && mapped.ino() == base.ino()
                && mapped.uid() == self.uid
                && mapped.gid() == self.gid,
            "invalid read-only ID mapping"
        );
        Ok(())
    }

    fn check_view(&self, mount: &kernel::Mount) -> Result<()> {
        ensure!(
            mount.kind == "overlay" && mount.indexed()?,
            "requires indexed OverlayFS"
        );
        for (key, name) in [
            ("lowerdir", "lower"),
            ("upperdir", "upper"),
            ("workdir", "work"),
        ] {
            ensure!(
                mount.option(&format!("{key}={}", self.layers.join(name).display())),
                "unexpected {key}"
            );
        }
        ensure!(directory(&self.view)?.uid() == self.uid, "wrong view owner");
        Ok(())
    }
}

impl State<'_> {
    fn load(&mut self, record: &Path) -> Result<()> {
        let meta = record.symlink_metadata()?;
        ensure!(meta.is_file() && meta.uid() == 0, "invalid mount record");
        let data = fs::read_to_string(record)?;
        let lines: Vec<_> = data.lines().collect();
        ensure!(
            lines.len() == 4 && lines[0] == self.identity && lines[1].len() == 36,
            "invalid overlay identity"
        );
        let lower = lines[2].parse()?;
        let merged = lines[3].parse()?;
        ensure!(lower != CLEAR || merged == CLEAR, "missing lower identity");
        if lines[1] == self.boot {
            self.lower = lower;
            self.merged = merged;
        }
        Ok(())
    }

    fn save(&self) -> Result<()> {
        let layers = &self.overlay.layers;
        let mut file = NamedTempFile::new_in(layers)?;
        writeln!(
            file,
            "{}\n{}\n{}\n{}",
            self.identity, self.boot, self.lower, self.merged
        )?;
        file.as_file().sync_all()?;
        file.persist(layers.join("mount-state"))?;
        self.layers_lock.sync_all()?;
        Ok(())
    }

    fn bind_lower(&mut self) -> Result<()> {
        let overlay = self.overlay;
        let lower = overlay.layers.join("lower");
        let opts = format!(
            "bind,ro,nodev,nosuid,X-mount.idmap=u:0:{}:1 g:0:{}:1",
            overlay.uid, overlay.gid
        );
        let output = Command::new("mount")
            .args(["-n", "-i", "-o", &opts, "--"])
            .arg(&overlay.tree)
            .arg(&lower)
            .output()
            .context("run util-linux mount")?;
        ensure!(
            output.status.success(),
            "bind lower: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mount = kernel::mounted(&lower)?.context("missing ID-mapped mount")?;
        overlay.check_lower(&mount)?;
        self.lower = mount.id;
        self.save()
    }

    fn attach(&mut self, read_only: bool) -> Result<()> {
        let overlay = self.overlay;
        let layers = overlay.layers.display();
        let opts = CString::new(format!(
            "lowerdir={layers}/lower,upperdir={layers}/upper,workdir={layers}/work,index=on,metacopy=off"
        ))?;
        let was_clear = self.merged == CLEAR;
        self.merged = PENDING;
        self.save()?;
        if let Err(error) = kernel::mount(&overlay.view, Some(&opts), read_only) {
            if was_clear && error.raw_os_error() != Some(libc::EBUSY) {
                self.merged = CLEAR;
                self.save()?;
            }
            return Err(error).context("mount indexed overlay");
        }
        let mount = kernel::mounted(&overlay.view)?.context("missing overlay")?;
        overlay.check_view(&mount)?;
        ensure!(mount.read_only == read_only, "unexpected overlay access");
        self.merged = mount.id;
        self.save()
    }

    fn resume(&self) -> Result<()> {
        let live = self.live.as_ref().context("view not mounted")?;
        if live.read_only {
            kernel::mount(&self.overlay.view, None, false).context("resume overlay")?;
            let mount = kernel::mounted(&self.overlay.view)?.context("missing overlay")?;
            ensure!(
                mount.id == live.id && !mount.read_only,
                "failed to resume view"
            );
            self.overlay.check_view(&mount)?;
        }
        Ok(())
    }

    fn release(&mut self) -> Result<()> {
        kernel::release_overlay(&self.overlay.view)?;
        self.merged = CLEAR;
        self.save()
    }
}

fn directory(path: &Path) -> Result<Metadata> {
    let meta = path
        .symlink_metadata()
        .with_context(|| path.display().to_string())?;
    ensure!(meta.is_dir(), "not a directory: {}", path.display());
    Ok(meta)
}

fn missing(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error.into()),
    }
}

fn controlled(path: &Path) -> Result<Metadata> {
    let meta = directory(path)?;
    ensure!(
        meta.uid() == 0 && meta.mode() & 0o022 == 0,
        "unsafe service path: {}",
        path.display()
    );
    Ok(meta)
}

fn service_dir(path: &Path, create: bool) -> Result<Metadata> {
    if let Some(parent) = path.parent() {
        service_dir(parent, create)?;
    }
    if create && missing(path)? {
        DirBuilder::new().mode(0o700).create(path)?;
    }
    controlled(path)
}

fn check_unmounted(path: &Path) -> Result<()> {
    controlled(path)?;
    ensure!(empty(path)?, "nonempty mount point: {}", path.display());
    Ok(())
}

fn empty(path: &Path) -> Result<bool> {
    Ok(path.read_dir()?.next().transpose()?.is_none())
}

fn lock(path: &Path) -> Result<File> {
    let file = File::open(path)?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } < 0 {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::WouldBlock {
            return Err(busy().into());
        }
        return Err(error.into());
    }
    Ok(file)
}

fn busy() -> io::Error {
    io::Error::from_raw_os_error(libc::EBUSY)
}
