use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::{self, Read};
use std::mem::MaybeUninit;
use std::os::fd::FromRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use anyhow::{Context, Result, ensure};

use super::{busy, directory};

pub(super) struct Mount {
    pub id: u64,
    pub kind: String,
    pub read_only: bool,
    options: String,
}

impl Mount {
    pub fn option(&self, key: &str) -> bool {
        self.options.split(',').any(|option| option == key)
    }

    pub fn indexed(&self) -> Result<bool> {
        if self.option("index=off") {
            return Ok(false);
        }
        Ok(self.option("index=on")
            || fs::read_to_string("/sys/module/overlay/parameters/index")?.trim() == "Y")
    }
}

fn path_cstr(path: &Path) -> io::Result<CString> {
    Ok(CString::new(path.as_os_str().as_bytes())?)
}

fn syscall(result: libc::c_int) -> io::Result<libc::c_int> {
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(result)
}

pub(super) fn require_ext4(path: &Path) -> Result<()> {
    let mut info = MaybeUninit::uninit();
    syscall(unsafe { libc::statfs(path_cstr(path)?.as_ptr(), info.as_mut_ptr()) })?;
    ensure!(
        unsafe { info.assume_init() }.f_type == libc::EXT4_SUPER_MAGIC,
        "requires ext4"
    );
    Ok(())
}

fn mount_id(path: &Path) -> Result<u64> {
    const STATX_MNT_ID_UNIQUE: u32 = 0x4000;
    let mut stat = MaybeUninit::uninit();
    syscall(unsafe {
        libc::statx(
            libc::AT_FDCWD,
            path_cstr(path)?.as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
            STATX_MNT_ID_UNIQUE,
            stat.as_mut_ptr(),
        )
    })?;
    let stat = unsafe { stat.assume_init() };
    ensure!(
        stat.stx_mask & STATX_MNT_ID_UNIQUE != 0,
        "requires unique mount IDs"
    );
    Ok(stat.stx_mnt_id)
}

pub(super) fn mounted(path: &Path) -> Result<Option<Mount>> {
    directory(path)?;
    let id = mount_id(path)?;
    if id == mount_id(path.parent().context("missing mount parent")?)? {
        return Ok(None);
    }
    let data = fs::read("/proc/self/mountinfo")?;
    let table = String::from_utf8_lossy(&data);
    let mut entries = table
        .lines()
        .filter(|line| line.split(' ').nth(4) == path.to_str());
    let line = entries
        .next()
        .context("mount not visible in this namespace")?;
    ensure!(entries.next().is_none(), "stacked mounts");
    let (mount, fs) = line.split_once(" - ").context("invalid mountinfo")?;
    let flags = mount.split(' ').nth(5).context("missing mount flags")?;
    let has = |key| flags.split(',').any(|flag| flag == key);
    ensure!(has("nodev") && has("nosuid"), "missing nodev or nosuid");
    let mut fields = fs.split(' ');
    let kind = fields.next().context("missing filesystem type")?.to_owned();
    let options = fields
        .nth(1)
        .context("missing superblock options")?
        .to_owned();
    let read_only = has("ro");
    if kind == "overlay" {
        ensure!(
            options
                .split(',')
                .any(|o| o == if read_only { "ro" } else { "rw" }),
            "inconsistent overlay access"
        );
    }
    Ok(Some(Mount {
        id,
        kind,
        read_only,
        options,
    }))
}

pub(super) fn mount(path: &Path, options: Option<&CStr>, read_only: bool) -> io::Result<()> {
    let mut flags = libc::MS_NODEV | libc::MS_NOSUID;
    if read_only {
        flags |= libc::MS_RDONLY;
    }
    if options.is_none() {
        flags |= libc::MS_REMOUNT;
    }
    syscall(unsafe {
        libc::mount(
            c"overlay".as_ptr(),
            path_cstr(path)?.as_ptr(),
            c"overlay".as_ptr(),
            flags,
            options.map_or(ptr::null(), |s| s.as_ptr().cast()),
        )
    })?;
    Ok(())
}

pub(super) fn unmount(path: &Path) -> Result<()> {
    syscall(unsafe { libc::umount2(path_cstr(path)?.as_ptr(), libc::UMOUNT_NOFOLLOW) })
        .with_context(|| format!("unmount {}", path.display()))?;
    Ok(())
}

pub(super) fn release_overlay(path: &Path) -> Result<()> {
    let fd = syscall(unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) })?;
    let mut watcher = unsafe { File::from_raw_fd(fd) };
    let watch = syscall(unsafe {
        libc::inotify_add_watch(
            fd,
            path_cstr(path)?.as_ptr(),
            libc::IN_ONLYDIR | libc::IN_DONT_FOLLOW | libc::IN_DELETE_SELF,
        )
    })?;
    unmount(path)?;
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    ensure!(unsafe { libc::poll(&mut poll, 1, 250) } == 1, busy());
    let mut events = [0u8; 4096];
    ensure!(
        watcher.read(&mut events).unwrap_or_default() >= size_of::<libc::inotify_event>(),
        busy()
    );
    let first = unsafe {
        events
            .as_ptr()
            .cast::<libc::inotify_event>()
            .read_unaligned()
    };
    ensure!(
        first.wd == watch && first.mask & libc::IN_UNMOUNT != 0,
        busy()
    );
    Ok(())
}
