use std::ffi::CString;
use std::fs::{self, File, Permissions};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::ptr;

use anyhow::{Result, ensure};

use super::{AGENT, JAIL, Request, check};

mod mounts;

const TOOLS: &str = "/run/current-system/sw/bin";

fn mount(source: &str, target: &str, flags: libc::c_ulong) -> Result<()> {
    let src = CString::new(source)?;
    let dest = CString::new(target)?;
    let kind = if source == "tmpfs" {
        c"tmpfs".as_ptr()
    } else {
        ptr::null()
    };
    check(unsafe { libc::mount(src.as_ptr(), dest.as_ptr(), kind, flags, ptr::null()) })?;
    Ok(())
}

pub(super) fn isolate(root: &Path) -> Result<File> {
    let pin = mounts::isolate(root)?;
    let safe = libc::MS_NODEV | libc::MS_NOSUID;
    mount("tmpfs", JAIL, safe)?;
    fs::set_permissions(JAIL, Permissions::from_mode(0o755))?;
    for dir in [
        "workspace",
        "nix/store",
        "run/current-system/sw",
        "tmp",
        "dev",
        "bin",
    ] {
        fs::create_dir_all(Path::new(JAIL).join(dir))?;
    }
    fs::set_permissions(format!("{JAIL}/tmp"), Permissions::from_mode(0o1777))?;
    symlink(format!("{TOOLS}/bash"), format!("{JAIL}/bin/sh"))?;
    File::create(format!("{JAIL}/dev/null"))?;
    for source in ["/nix/store", "/run/current-system/sw", "/dev/null"] {
        let target = format!("{JAIL}{source}");
        mount(source, &target, libc::MS_BIND)?;
        let flags = libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | libc::MS_NOSUID;
        mount(
            "none",
            &target,
            if source == "/dev/null" {
                flags
            } else {
                flags | safe
            },
        )?;
    }
    let workspace = format!("{JAIL}/workspace");
    mount(root.to_str().unwrap(), &workspace, libc::MS_BIND)?;
    mount("none", &workspace, libc::MS_BIND | libc::MS_REMOUNT | safe)?;
    let selected = pin.metadata()?;
    let bound = fs::metadata(&workspace)?;
    ensure!(
        (bound.dev(), bound.ino()) == (selected.dev(), selected.ino()),
        "workspace does not match the pinned view"
    );
    Ok(pin)
}

pub(super) struct Child {
    pub pid: i32,
    pub stdout: File,
    pub stderr: File,
}

fn pipe() -> Result<(File, File)> {
    let mut pair = [-1; 2];
    check(unsafe { libc::pipe2(pair.as_mut_ptr(), libc::O_CLOEXEC) })?;
    Ok(unsafe { (File::from_raw_fd(pair[0]), File::from_raw_fd(pair[1])) })
}

const UNAVAILABLE: &[(i64, i32)] = &[
    (libc::SYS_clone3, libc::ENOSYS),
    (libc::SYS_io_uring_setup, libc::ENOSYS),
    (libc::SYS_io_uring_enter, libc::ENOSYS),
    (libc::SYS_io_uring_register, libc::ENOSYS),
    (libc::SYS_socket, libc::EAFNOSUPPORT),
    (libc::SYS_connect, libc::ENETUNREACH),
];

pub(super) fn denied_errno(nr: i64) -> Option<i32> {
    UNAVAILABLE
        .iter()
        .find_map(|&(call, errno)| (nr == call).then_some(errno))
}

fn restrict_calls() -> Result<()> {
    let instruction = |code: u32, jf, k| libc::sock_filter {
        code: code as u16,
        jt: 0,
        jf,
        k,
    };
    let mut rules = vec![instruction(
        libc::BPF_LD | libc::BPF_W | libc::BPF_ABS,
        0,
        0,
    )];
    for &(call, errno) in UNAVAILABLE {
        rules.push(instruction(
            libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K,
            1,
            call as u32,
        ));
        rules.push(instruction(
            libc::BPF_RET | libc::BPF_K,
            0,
            libc::SECCOMP_RET_ERRNO | errno as u32,
        ));
    }
    rules.push(instruction(
        libc::BPF_RET | libc::BPF_K,
        0,
        libc::SECCOMP_RET_ALLOW,
    ));
    let filter = libc::sock_fprog {
        len: rules.len() as u16,
        filter: rules.as_mut_ptr(),
    };
    check(unsafe { libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &filter) })?;
    Ok(())
}

fn enter(request: &Request, stdout: &File, stderr: &File) -> Result<()> {
    let stdin = File::open("/dev/null")?;
    unsafe {
        check(libc::dup2(stdin.as_raw_fd(), 0))?;
        check(libc::dup2(stdout.as_raw_fd(), 1))?;
        check(libc::dup2(stderr.as_raw_fd(), 2))?;
        check(libc::chroot(c"/run/yeti/fspy-root".as_ptr()))?;
        check(libc::chdir(c"/workspace".as_ptr()))?;
        check(libc::setgroups(0, ptr::null()))?;
        check(libc::setresgid(AGENT, AGENT, AGENT))?;
        check(libc::setresuid(AGENT, AGENT, AGENT))?;
        check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0))?;
        check(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0))?;
        check(libc::syscall(
            libc::SYS_close_range,
            3_u32,
            u32::MAX,
            libc::CLOSE_RANGE_CLOEXEC,
        ) as i32)?;
        libc::umask(0o022);
    }
    let mut cwd = Path::new("/workspace").to_owned();
    if request.cwd != "." {
        for component in request.cwd.split('/') {
            cwd.push(component);
            ensure!(cwd.symlink_metadata()?.is_dir(), "unsafe working directory");
        }
    }
    std::env::set_current_dir(&cwd)?;
    ensure!(std::env::current_dir()? == cwd, "working directory changed");
    restrict_calls()?;
    let mut command = Command::new(&request.command[0]);
    command
        .args(&request.command[1..])
        .env_clear()
        .env("PATH", TOOLS)
        .env("PWD", &cwd)
        .env("HOME", "/tmp")
        .env("TMPDIR", "/tmp")
        .env("LC_ALL", "C")
        .envs(&request.env);
    unsafe {
        check(libc::ptrace(libc::PTRACE_TRACEME, 0, 0, 0) as i32)?;
        check(libc::raise(libc::SIGSTOP))?;
    }
    Err(command.exec().into())
}

pub(super) fn start(request: &Request) -> Result<Child> {
    let (stdout, out) = pipe()?;
    let (stderr, err) = pipe()?;
    let pid = check(unsafe { libc::fork() })?;
    if pid == 0 {
        let _ = enter(request, &out, &err);
        unsafe { libc::_exit(127) }
    }
    Ok(Child {
        pid,
        stdout,
        stderr,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_04_kernel_denies_runtime_probes_before_synchronous_fallback() -> Result<()> {
        std::thread::spawn(|| -> Result<()> {
            check(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) })?;
            restrict_calls()?;
            for (call, expected) in [
                (libc::SYS_io_uring_setup, libc::ENOSYS),
                (libc::SYS_io_uring_enter, libc::ENOSYS),
                (libc::SYS_io_uring_register, libc::ENOSYS),
                (libc::SYS_socket, libc::EAFNOSUPPORT),
                (libc::SYS_connect, libc::ENETUNREACH),
            ] {
                let result = unsafe { libc::syscall(call, -1_i64, 0, 0, 0, 0, 0) };
                let errno = std::io::Error::last_os_error().raw_os_error();
                assert_eq!(result, -1);
                assert_eq!(errno, Some(expected));
                assert_eq!(denied_errno(call), errno);
            }
            assert!(fs::read("/dev/null")?.is_empty());
            Ok(())
        })
        .join()
        .unwrap()
    }
}
