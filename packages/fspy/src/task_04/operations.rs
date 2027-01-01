#![allow(non_upper_case_globals)]

use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use libc::*;

use super::JAIL;

pub(super) const WATCH: &[i64] = &[
    SYS_execve,
    SYS_ioctl,
    SYS_openat,
    SYS_newfstatat,
    SYS_statx,
    SYS_faccessat,
    SYS_faccessat2,
    SYS_readlinkat,
    SYS_fstat,
    SYS_chdir,
    SYS_fchdir,
    SYS_getdents64,
    SYS_mkdirat,
    SYS_unlinkat,
    SYS_renameat,
    SYS_renameat2,
    SYS_fchmodat,
    SYS_fchmodat2,
    SYS_fchmod,
    SYS_ftruncate,
    SYS_truncate,
    SYS_utimensat,
    SYS_read,
    SYS_readv,
    SYS_pread64,
    SYS_preadv,
    SYS_write,
    SYS_writev,
    SYS_pwrite64,
    SYS_pwritev,
    SYS_sendfile,
    SYS_copy_file_range,
    #[cfg(target_arch = "x86_64")]
    SYS_open,
    #[cfg(target_arch = "x86_64")]
    SYS_creat,
    #[cfg(target_arch = "x86_64")]
    SYS_stat,
    #[cfg(target_arch = "x86_64")]
    SYS_lstat,
    #[cfg(target_arch = "x86_64")]
    SYS_access,
    #[cfg(target_arch = "x86_64")]
    SYS_readlink,
    #[cfg(target_arch = "x86_64")]
    SYS_mkdir,
    #[cfg(target_arch = "x86_64")]
    SYS_rmdir,
    #[cfg(target_arch = "x86_64")]
    SYS_unlink,
    #[cfg(target_arch = "x86_64")]
    SYS_rename,
    #[cfg(target_arch = "x86_64")]
    SYS_chmod,
];

pub(super) fn check_tgkill(caller: i32, args: [u64; 6]) -> Result<()> {
    let group = i32::try_from(args[0])?;
    let target = i32::try_from(args[1])?;
    ensure!(
        caller > 0 && group > 0 && target > 0,
        "invalid thread identity"
    );
    let status = fs::read(format!("/proc/{caller}/status"))?;
    let tgid = status
        .split(|&b| b == b'\n')
        .find_map(|line| line.strip_prefix(b"Tgid:"))
        .context("missing caller thread group")?;
    ensure!(
        std::str::from_utf8(tgid)?.trim().parse::<i32>()? == group
            && Path::new(&format!("/proc/{group}/task/{target}")).is_dir(),
        "unsupported cross-process signal"
    );
    Ok(())
}

pub(super) fn permit(nr: i64, a: [u64; 6]) -> Result<()> {
    match nr {
        SYS_socketpair => {
            ensure!(a[0] as i32 == AF_UNIX, "unsupported network access")
        }
        SYS_clone => ensure!(
            a[0] & (CLONE_UNTRACED
                | CLONE_NEWUSER
                | CLONE_PARENT
                | CLONE_NEWNS
                | CLONE_NEWNET
                | CLONE_NEWPID
                | CLONE_NEWIPC
                | CLONE_NEWCGROUP) as u64
                == 0,
            "unsupported clone flags"
        ),
        SYS_mmap => ensure!(
            a[3] as i32 & MAP_ANONYMOUS != 0 || a[3] as i32 & MAP_SHARED == 0,
            "unsupported shared file mapping"
        ),
        SYS_brk
        | SYS_mprotect
        | SYS_munmap
        | SYS_mremap
        | SYS_madvise
        | SYS_mincore
        | SYS_mlock
        | SYS_munlock
        | SYS_futex
        | SYS_set_tid_address
        | SYS_set_robust_list
        | SYS_rseq
        | SYS_exit
        | SYS_exit_group
        | SYS_wait4
        | SYS_waitid
        | SYS_getpid
        | SYS_getppid
        | SYS_gettid
        | SYS_getuid
        | SYS_geteuid
        | SYS_getresuid
        | SYS_getgid
        | SYS_getegid
        | SYS_getresgid
        | SYS_getgroups
        | SYS_getpgid
        | SYS_setpgid
        | SYS_getsid
        | SYS_rt_sigaction
        | SYS_rt_sigprocmask
        | SYS_rt_sigreturn
        | SYS_rt_sigsuspend
        | SYS_rt_sigtimedwait
        | SYS_rt_sigpending
        | SYS_sigaltstack
        | SYS_restart_syscall
        | SYS_getcwd
        | SYS_umask
        | SYS_close
        | SYS_close_range
        | SYS_fcntl
        | SYS_lseek
        | SYS_dup
        | SYS_dup3
        | SYS_pipe2
        | SYS_getpeername
        | SYS_getsockname
        | SYS_getsockopt
        | SYS_setsockopt
        | SYS_shutdown
        | SYS_recvmsg
        | SYS_sendmsg
        | SYS_recvfrom
        | SYS_sendto
        | SYS_fsync
        | SYS_fdatasync
        | SYS_sched_getaffinity
        | SYS_sched_yield
        | SYS_getcpu
        | SYS_getrandom
        | SYS_uname
        | SYS_getrusage
        | SYS_sysinfo
        | SYS_times
        | SYS_clock_gettime
        | SYS_clock_getres
        | SYS_gettimeofday
        | SYS_clock_nanosleep
        | SYS_nanosleep
        | SYS_setitimer
        | SYS_getitimer
        | SYS_prctl
        | SYS_getrlimit
        | SYS_setrlimit
        | SYS_ppoll
        | SYS_pselect6
        | SYS_epoll_create1
        | SYS_epoll_ctl
        | SYS_epoll_pwait
        | SYS_epoll_pwait2
        | SYS_eventfd2
        | SYS_timerfd_create
        | SYS_timerfd_settime
        | SYS_timerfd_gettime
        | SYS_fadvise64
        | SYS_membarrier
        | SYS_sched_getparam
        | SYS_sched_getscheduler
        | SYS_sched_get_priority_min
        | SYS_sched_get_priority_max
        | SYS_capget => (),
        SYS_prlimit64 => ensure!(a[0] == 0, "unsupported process limit target"),
        #[cfg(target_arch = "x86_64")]
        SYS_vfork | SYS_fork | SYS_arch_prctl | SYS_dup2 | SYS_pipe | SYS_poll | SYS_select
        | SYS_epoll_wait | SYS_epoll_create | SYS_time | SYS_alarm | SYS_getpgrp => (),
        _ => bail!("unsupported task syscall {nr}"),
    }
    Ok(())
}

fn pathname(pid: i32, address: u64) -> Result<String> {
    let mut bytes = [0u8; 4096];
    let local = iovec {
        iov_base: bytes.as_mut_ptr().cast(),
        iov_len: bytes.len(),
    };
    let remote = iovec {
        iov_base: address as *mut c_void,
        iov_len: bytes.len(),
    };
    let n = unsafe { process_vm_readv(pid, &local, 1, &remote, 1, 0) };
    ensure!(n > 0, "unreadable task pathname");
    let end = bytes[..n as usize]
        .iter()
        .position(|&b| b == 0)
        .context("truncated task pathname")?;
    Ok(std::str::from_utf8(&bytes[..end])?.to_owned())
}

fn descriptor(pid: i32, fd: i32) -> Result<PathBuf> {
    let item = if fd == AT_FDCWD {
        "cwd".into()
    } else {
        format!("fd/{fd}")
    };
    let path = fs::read_link(format!("/proc/{pid}/{item}")).context("unknown task descriptor")?;
    let text = path.to_str().context("non-UTF-8 descriptor")?;
    if text.starts_with("pipe:[") || text.starts_with("anon_inode:") || text.starts_with("socket:[")
    {
        return Ok("/dev/null".into());
    }
    ensure!(!text.ends_with(" (deleted)"), "unlinked descriptor");
    if let Ok(inside) = path.strip_prefix(JAIL) {
        Ok(Path::new("/").join(inside))
    } else {
        Ok(path)
    }
}

fn normalize(path: &Path) -> Result<Option<String>> {
    ensure!(path.is_absolute(), "unresolved task path");
    let mut absolute = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                absolute.pop();
            }
            Component::CurDir => (),
            part => absolute.push(part),
        }
    }
    ensure!(
        !absolute.starts_with("/var/lib/yeti")
            && !absolute.starts_with("/run/yeti")
            && !absolute.starts_with("/home")
            && !absolute.starts_with("/root"),
        "guest state is not a task input"
    );
    if let Ok(local) = absolute.strip_prefix("/workspace") {
        let name = local.to_str().context("non-UTF-8 workspace path")?;
        ensure!(
            !name.contains('\\') && !name.split('/').any(|p| p == ".git"),
            "unsupported workspace path"
        );
        return Ok(Some(if name.is_empty() {
            ".".into()
        } else {
            name.into()
        }));
    }
    Ok(None)
}

pub(super) struct Operation {
    pub nr: i64,
    paths: Vec<(String, &'static str)>,
    opened: Option<(String, i32)>,
    terminal_query: bool,
}

impl Operation {
    fn open(nr: i64, name: Option<String>, flags: i32) -> Result<Self> {
        let flags = if flags & O_PATH != 0 { O_PATH } else { flags };
        ensure!(flags & O_TMPFILE != O_TMPFILE, "unsupported anonymous file");
        let mut paths = Vec::new();
        if let Some(path) = &name {
            if flags & (O_CREAT | O_TRUNC) != 0 {
                paths.push((path.clone(), "write"));
            }
            if flags & O_PATH != 0 {
                paths.push((path.clone(), "metadata"));
            } else if flags & O_ACCMODE != O_WRONLY {
                paths.push((path.clone(), "read"));
            } else if flags & (O_CREAT | O_TRUNC) == 0 {
                paths.push((path.clone(), "metadata"));
            }
        }
        Ok(Self {
            nr,
            paths,
            opened: name.map(|path| (path, flags)),
            terminal_query: false,
        })
    }

    fn ioctl(request: u64, path: Option<String>) -> Result<Self> {
        let request = c_ulong::from(request as u32);
        let mut paths = Vec::new();
        let terminal_query = match request {
            TCGETS | TCGETS2 | TCGETA | TIOCGWINSZ | TIOCGPGRP | TIOCGSID | TIOCGETD | TIOCGPTN => {
                true
            }
            FIONBIO | FIOCLEX | FIONCLEX => false,
            FIONREAD => {
                if let Some(path) = path {
                    paths.push((path, "metadata"));
                }
                false
            }
            _ => bail!("unsupported device operation {request:#x}"),
        };
        Ok(Self {
            nr: SYS_ioctl,
            paths,
            opened: None,
            terminal_query,
        })
    }

    pub fn begin(pid: i32, nr: i64, a: [u64; 6]) -> Result<Self> {
        let at = |fd: i32, addr: u64| -> Result<Option<String>> {
            let name = if addr == 0 {
                String::new()
            } else {
                pathname(pid, addr)?
            };
            if name.starts_with('/') {
                normalize(Path::new(&name))
            } else {
                normalize(&descriptor(pid, fd)?.join(name))
            }
        };
        let fd = |index: usize| normalize(&descriptor(pid, a[index] as i32)?);
        let path = || at(AT_FDCWD, a[0]);
        let relative = || at(a[0] as i32, a[1]);
        let mut paths = Vec::new();
        let mut add = |path: Option<String>, kind| {
            if let Some(path) = path {
                paths.push((path, kind));
            }
        };
        match nr {
            SYS_ioctl => return Self::ioctl(a[1], fd(0)?),
            SYS_execve => add(path()?, "read"),
            SYS_openat => return Self::open(nr, relative()?, a[2] as i32),
            SYS_newfstatat | SYS_statx | SYS_faccessat | SYS_faccessat2 | SYS_readlinkat => {
                add(relative()?, "metadata")
            }
            SYS_chdir => add(path()?, "metadata"),
            SYS_fchdir | SYS_fstat => add(fd(0)?, "metadata"),
            SYS_getdents64 => add(fd(0)?, "enumerate"),
            SYS_read | SYS_pread64 | SYS_readv | SYS_preadv => add(fd(0)?, "read"),
            SYS_write | SYS_pwrite64 | SYS_writev | SYS_pwritev | SYS_fchmod | SYS_ftruncate => {
                add(fd(0)?, "write")
            }
            SYS_truncate => add(path()?, "write"),
            SYS_mkdirat | SYS_fchmodat | SYS_fchmodat2 | SYS_utimensat => add(relative()?, "write"),
            SYS_unlinkat => add(relative()?, "delete"),
            SYS_renameat | SYS_renameat2 => {
                ensure!(nr != SYS_renameat2 || a[4] <= 1, "unsupported rename flags");
                add(relative()?, "delete");
                add(at(a[2] as i32, a[3])?, "write");
            }
            SYS_sendfile => {
                add(fd(1)?, "read");
                add(fd(0)?, "write");
            }
            SYS_copy_file_range => {
                add(fd(0)?, "read");
                add(fd(2)?, "write");
            }
            #[cfg(target_arch = "x86_64")]
            SYS_open => return Self::open(nr, path()?, a[1] as i32),
            #[cfg(target_arch = "x86_64")]
            SYS_creat => return Self::open(nr, path()?, O_CREAT | O_TRUNC | O_WRONLY),
            #[cfg(target_arch = "x86_64")]
            SYS_stat | SYS_lstat | SYS_access | SYS_readlink => add(path()?, "metadata"),
            #[cfg(target_arch = "x86_64")]
            SYS_mkdir | SYS_chmod => add(path()?, "write"),
            #[cfg(target_arch = "x86_64")]
            SYS_rmdir | SYS_unlink => add(path()?, "delete"),
            #[cfg(target_arch = "x86_64")]
            SYS_rename => {
                add(path()?, "delete");
                add(at(AT_FDCWD, a[1])?, "write");
            }
            _ => bail!("unclassified file operation"),
        }
        Ok(Self {
            nr,
            paths,
            opened: None,
            terminal_query: false,
        })
    }

    fn missing(&self, events: &mut Vec<(String, &'static str)>) -> Result<()> {
        let (path, creates) = if let Some((path, flags)) = &self.opened {
            (path, flags & O_CREAT != 0)
        } else {
            let [(path, _)] = self.paths.as_slice() else {
                bail!("ambiguous missing operand for syscall {}", self.nr)
            };
            let creates = match self.nr {
                nr if is_mkdir(nr) => true,
                SYS_execve | SYS_chdir | SYS_newfstatat | SYS_statx | SYS_faccessat
                | SYS_faccessat2 | SYS_readlinkat | SYS_truncate | SYS_fchmodat | SYS_fchmodat2
                | SYS_utimensat | SYS_unlinkat => false,
                #[cfg(target_arch = "x86_64")]
                SYS_stat | SYS_lstat | SYS_access | SYS_readlink | SYS_chmod | SYS_rmdir
                | SYS_unlink => false,
                _ => bail!("unresolved missing operand for syscall {}", self.nr),
            };
            (path, creates)
        };
        ensure!(path != ".", "workspace root disappeared");
        if creates {
            let (parent, _) = path
                .rsplit_once('/')
                .context("missing create parent at workspace root")?;
            events.push((parent.to_owned(), "absent"));
        }
        events.push((path.clone(), "absent"));
        Ok(())
    }

    pub fn finish(
        self,
        pid: i32,
        ret: i64,
        events: &mut Vec<(String, &'static str)>,
    ) -> Result<()> {
        if self.terminal_query {
            ensure!(
                ret == -i64::from(ENOTTY),
                "unexpected terminal query outcome {ret}"
            );
        } else if ret >= 0 {
            if let Some((path, _)) = self.opened {
                ensure!(
                    normalize(&descriptor(pid, ret as i32)?)? == Some(path),
                    "opened path does not match requested path"
                );
            }
            events.extend(self.paths);
        } else if !self.paths.is_empty() {
            if self.nr == SYS_copy_file_range {
                ensure!(
                    [EBADF, EINVAL, ENOSYS, EOPNOTSUPP, EXDEV]
                        .iter()
                        .any(|&errno| ret == -i64::from(errno)),
                    "unsupported workspace copy_file_range outcome {ret}"
                );
            } else if ret == -i64::from(ENOENT) {
                self.missing(events)?;
            } else if self.paths.len() == 1
                && (ret == -i64::from(EEXIST) && (self.opened.is_some() || is_mkdir(self.nr))
                    || ret == -i64::from(EINVAL) && is_readlink(self.nr))
            {
                events.push((self.paths[0].0.clone(), "metadata"));
            } else {
                bail!("unsupported workspace syscall {} outcome {ret}", self.nr);
            }
        }
        ensure!(
            events.len() <= 100_000,
            "TASK-04 observation limit exceeded"
        );
        Ok(())
    }
}

fn is_mkdir(nr: i64) -> bool {
    #[cfg(target_arch = "x86_64")]
    if nr == SYS_mkdir {
        return true;
    }
    nr == SYS_mkdirat
}

fn is_readlink(nr: i64) -> bool {
    #[cfg(target_arch = "x86_64")]
    if nr == SYS_readlink {
        return true;
    }
    nr == SYS_readlinkat
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_04_missing_create_tracks_parent_and_leaf_without_writes() -> Result<()> {
        let path = "dist/cart.js";
        for flags in [O_WRONLY | O_CREAT | O_TRUNC, O_RDWR | O_CREAT] {
            let mut events = Vec::new();
            Operation::open(SYS_openat, Some(path.into()), flags)?.finish(
                0,
                -i64::from(ENOENT),
                &mut events,
            )?;
            assert_eq!(events, [("dist".into(), "absent"), (path.into(), "absent")]);
        }
        let mut events = Vec::new();
        Operation::open(SYS_openat, Some(path.into()), O_RDWR | O_TRUNC)?.finish(
            0,
            -i64::from(ENOENT),
            &mut events,
        )?;
        assert_eq!(events, [(path.into(), "absent")]);
        assert!(
            Operation::open(SYS_openat, Some("file".into()), O_CREAT | O_WRONLY)?
                .finish(0, -i64::from(ENOENT), &mut events)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn task_04_missing_rename_never_guesses_the_absent_operand() {
        for paths in [
            vec![("before".into(), "delete"), ("after".into(), "write")],
            vec![("before".into(), "delete")],
            vec![("after".into(), "write")],
        ] {
            let op = Operation {
                nr: SYS_renameat2,
                paths,
                opened: None,
                terminal_query: false,
            };
            let mut events = Vec::new();
            assert!(op.finish(0, -i64::from(ENOENT), &mut events).is_err());
            assert!(events.is_empty());
        }
    }

    #[test]
    fn task_04_signals_stay_in_the_callers_thread_group() -> Result<()> {
        let caller = unsafe { syscall(SYS_gettid) } as i32;
        let group = u64::from(std::process::id());
        let args = |tgid, tid| [tgid, tid, SIGUSR1 as u64, 0, 0, 0];
        check_tgkill(caller, args(group, caller as u64))?;
        check_tgkill(caller, args(group, group))?;
        assert!(check_tgkill(caller, args(group + 1, caller as u64)).is_err());
        assert!(check_tgkill(caller, args(group, i32::MAX as u64)).is_err());
        assert!(check_tgkill(caller, args(group, 0)).is_err());
        for nr in [SYS_kill, SYS_tkill, SYS_tgkill, SYS_pidfd_send_signal] {
            assert!(permit(nr, args(group, caller as u64)).is_err());
        }
        Ok(())
    }

    #[test]
    fn task_04_shell_identity_queries_cannot_change_credentials() -> Result<()> {
        for query in [
            SYS_getuid,
            SYS_geteuid,
            SYS_getresuid,
            SYS_getgid,
            SYS_getegid,
            SYS_getresgid,
            SYS_getgroups,
        ] {
            permit(query, [0; 6])?;
        }
        for change in [
            SYS_setuid,
            SYS_setreuid,
            SYS_setresuid,
            SYS_setfsuid,
            SYS_setgid,
            SYS_setregid,
            SYS_setresgid,
            SYS_setfsgid,
            SYS_setgroups,
            SYS_capset,
        ] {
            assert!(permit(change, [0; 6]).is_err());
        }
        Ok(())
    }

    #[test]
    fn task_04_mincore_does_not_authorize_cross_process_or_shared_file_access() -> Result<()> {
        permit(SYS_mincore, [0x1000, 4096, 0x2000, 0, 0, 0])?;
        for nr in [
            SYS_process_vm_readv,
            SYS_process_vm_writev,
            SYS_process_madvise,
        ] {
            assert!(permit(nr, [0; 6]).is_err());
        }
        assert!(
            permit(
                SYS_mmap,
                [0, 4096, PROT_READ as u64, MAP_SHARED as u64, 3, 0]
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn task_04_runtime_primitives_keep_guest_boundaries() -> Result<()> {
        for nr in [
            SYS_futex,
            SYS_rseq,
            SYS_sched_getaffinity,
            SYS_epoll_pwait,
            SYS_getrandom,
        ] {
            permit(nr, [0; 6])?;
        }
        permit(SYS_prlimit64, [0; 6])?;
        assert!(permit(SYS_prlimit64, [1; 6]).is_err());
        assert!(permit(SYS_socket, [AF_INET as u64; 6]).is_err());
        for nr in [
            SYS_connect,
            SYS_setns,
            SYS_unshare,
            SYS_mount,
            SYS_ptrace,
            SYS_bpf,
        ] {
            assert!(permit(nr, [0; 6]).is_err());
        }
        Ok(())
    }

    #[test]
    fn task_04_shell_terminal_queries_on_non_terminals() -> Result<()> {
        let mut events = Vec::new();
        for request in [
            TCGETS,
            TCGETS2,
            TIOCGWINSZ,
            TIOCGPGRP,
            TCGETS2 | 0xffff_ffff_0000_0000,
        ] {
            for path in [None, Some("redirected".into())] {
                Operation::ioctl(request, path)?.finish(0, -i64::from(ENOTTY), &mut events)?;
            }
        }
        assert!(events.is_empty());
        assert!(
            Operation::ioctl(TCGETS2, None)?
                .finish(0, 0, &mut events)
                .is_err()
        );
        assert!(Operation::ioctl(TCSETS, None).is_err());
        assert!(Operation::ioctl(FICLONE, Some("artifact".into())).is_err());
        Ok(())
    }

    #[test]
    fn task_04_node_stream_controls_are_not_workspace_writes() -> Result<()> {
        let mut events = Vec::new();
        for request in [FIONBIO, FIOCLEX, FIONCLEX, FIONREAD] {
            Operation::ioctl(request, None)?.finish(0, 0, &mut events)?;
        }
        assert!(events.is_empty());
        Operation::ioctl(FIONREAD, Some("input".into()))?.finish(0, 0, &mut events)?;
        assert_eq!(events, [("input".into(), "metadata")]);
        Ok(())
    }

    #[test]
    fn task_04_two_path_copy_ebadf_preserves_append_fallback() -> Result<()> {
        let source = ("stamp".to_owned(), "read");
        let destination = ("artifact".to_owned(), "write");
        let call = |nr, paths| Operation {
            nr,
            paths,
            opened: None,
            terminal_query: false,
        };
        let copy = || {
            call(
                SYS_copy_file_range,
                vec![source.clone(), destination.clone()],
            )
        };
        let mut events = vec![source.clone()];
        copy().finish(0, -i64::from(EBADF), &mut events)?;
        assert_eq!(events, std::slice::from_ref(&source));
        call(SYS_read, vec![source.clone()]).finish(0, 8, &mut events)?;
        call(SYS_write, vec![destination.clone()]).finish(0, 8, &mut events)?;
        assert_eq!(
            events,
            [source.clone(), source.clone(), destination.clone()]
        );
        assert!(copy().finish(0, -i64::from(EIO), &mut events).is_err());
        assert!(
            call(SYS_write, vec![destination.clone()])
                .finish(0, -i64::from(EBADF), &mut events)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn task_04_denied_is_not_absent() -> Result<()> {
        let check = || Operation {
            nr: SYS_newfstatat,
            paths: vec![("input".into(), "metadata")],
            opened: None,
            terminal_query: false,
        };
        let mut events = Vec::new();
        assert!(check().finish(0, -i64::from(EACCES), &mut events).is_err());
        assert!(events.is_empty());
        check().finish(0, -i64::from(ENOENT), &mut events)?;
        assert_eq!(events, [("input".into(), "absent")]);
        Ok(())
    }

    #[test]
    fn task_04_paths_and_unsupported_accesses() -> Result<()> {
        assert_eq!(
            normalize(Path::new("/workspace/a/../x"))?.as_deref(),
            Some("x")
        );
        assert_eq!(normalize(Path::new("/workspace"))?.as_deref(), Some("."));
        assert_eq!(normalize(Path::new("/nix/store/tool"))?, None);
        assert!(normalize(Path::new("/workspace/.git/config")).is_err());
        assert!(permit(SYS_clone, [CLONE_UNTRACED as u64; 6]).is_err());
        assert!(permit(SYS_io_uring_setup, [0; 6]).is_err());
        Ok(())
    }
}
