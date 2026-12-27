use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::thread;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use super::audit::Audit;
use super::control::Control;
use super::guest::{Child, denied_errno};
use super::limits::Group;
use super::operations::{Operation, WATCH, check_tgkill, permit};
use super::{Request, check};

#[repr(C)]
#[derive(Default)]
struct Syscall {
    op: u8,
    reserved: [u8; 3],
    arch: u32,
    ip: u64,
    sp: u64,
    fields: [u64; 8],
}

enum Pending {
    File(Operation),
    Denied(i32),
}

#[derive(Default)]
struct Record {
    pending: BTreeMap<i32, Pending>,
    operations: Vec<(String, &'static str)>,
    path_bytes: usize,
    confirmed: u64,
    ran: bool,
}

impl Record {
    fn syscall(&mut self, pid: i32, main: i32, audit: &mut Audit) -> Result<()> {
        let mut info = Syscall::default();
        let bytes = check(unsafe {
            libc::ptrace(
                libc::PTRACE_GET_SYSCALL_INFO,
                pid,
                size_of::<Syscall>(),
                &mut info,
            ) as i32
        })?;
        #[cfg(target_arch = "x86_64")]
        const ARCH: u32 = 0xc000003e;
        #[cfg(target_arch = "aarch64")]
        const ARCH: u32 = 0xc00000b7;
        ensure!(info.arch == ARCH, "unsupported syscall architecture");
        let value = info.fields[0] as i64;
        match info.op {
            1 if bytes >= 80 => {
                ensure!(!self.pending.contains_key(&pid), "unpaired syscall entry");
                let args = info.fields[1..7].try_into()?;
                if let Some(errno) = denied_errno(value) {
                    self.pending.insert(pid, Pending::Denied(errno));
                } else if value == libc::SYS_tgkill {
                    check_tgkill(pid, args)?;
                } else if WATCH.contains(&value) {
                    self.pending
                        .insert(pid, Pending::File(Operation::begin(pid, value, args)?));
                } else {
                    permit(value, args)?;
                }
            }
            2 if bytes >= 33 => match self.pending.remove(&pid) {
                None => (),
                Some(Pending::Denied(errno)) => ensure!(
                    value == -i64::from(errno),
                    "missing kernel denial for unavailable task facility"
                ),
                Some(Pending::File(call)) => {
                    audit.confirm(pid, call.nr, value)?;
                    self.confirmed += 1;
                    self.ran |= pid == main && call.nr == libc::SYS_execve && value == 0;
                    let start = self.operations.len();
                    call.finish(pid, value, &mut self.operations)?;
                    for (path, _) in &self.operations[start..] {
                        self.path_bytes += path.len();
                    }
                    ensure!(
                        self.path_bytes <= 8 * 1024 * 1024,
                        "TASK-04 path budget exceeded"
                    );
                }
            },
            _ => bail!("missing syscall data"),
        }
        Ok(())
    }
}

fn resume(pid: i32, signal: i32) -> Result<()> {
    check(unsafe { libc::ptrace(libc::PTRACE_SYSCALL, pid, 0, signal) as i32 })?;
    Ok(())
}

fn prepare(main: i32, group: &Group) -> Result<()> {
    let mut status = 0;
    check(unsafe { libc::waitpid(main, &mut status, 0) })?;
    ensure!(
        libc::WIFSTOPPED(status) && libc::WSTOPSIG(status) == libc::SIGSTOP,
        "cannot start unprivileged task; check cwd and guest tools"
    );
    let options = libc::PTRACE_O_TRACESYSGOOD
        | libc::PTRACE_O_EXITKILL
        | libc::PTRACE_O_TRACEFORK
        | libc::PTRACE_O_TRACEVFORK
        | libc::PTRACE_O_TRACECLONE
        | libc::PTRACE_O_TRACEEXEC;
    check(unsafe { libc::ptrace(libc::PTRACE_SETOPTIONS, main, 0, options) as i32 })?;
    group.add(main)
}

fn supervise(main: i32, mut audit: Audit) -> Result<(i32, Record)> {
    let mut status = 0;
    resume(main, 0)?;
    let mut record = Record::default();
    let mut exit = None;
    loop {
        let pid = unsafe { libc::waitpid(-1, &mut status, libc::__WALL) };
        if pid == -1 {
            match io::Error::last_os_error().raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::ECHILD) => break,
                _ => bail!("failed to wait for build descendants"),
            }
        }
        if libc::WIFEXITED(status) || libc::WIFSIGNALED(status) {
            ensure!(
                !record.pending.contains_key(&pid),
                "interrupted file operation"
            );
            if pid == main {
                exit = Some(if libc::WIFEXITED(status) {
                    libc::WEXITSTATUS(status)
                } else {
                    128 + libc::WTERMSIG(status)
                });
            }
            continue;
        }
        ensure!(libc::WIFSTOPPED(status), "unknown task state");
        let signal = libc::WSTOPSIG(status);
        if signal == libc::SIGTRAP | 0x80 {
            record.syscall(pid, main, &mut audit)?;
            resume(pid, 0)?;
        } else if (signal == libc::SIGTRAP && status >> 16 != 0) || signal == libc::SIGSTOP {
            resume(pid, 0)?;
        } else {
            resume(pid, signal)?;
        }
    }
    audit.finish()?;
    ensure!(
        record.ran && record.confirmed > 0,
        "missing task executable or telemetry"
    );
    Ok((exit.context("missing main task result")?, record))
}

fn capture(file: File) -> thread::JoinHandle<io::Result<Vec<u8>>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        file.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    })
}

pub(super) fn run(
    child: Child,
    group: &Group,
    audit: Audit,
    request: &Request,
    control: Control<'_>,
) -> Result<Option<Value>> {
    let stdout = capture(child.stdout);
    let stderr = capture(child.stderr);
    prepare(child.pid, group)?;
    let Some(((exit, record), sample_origin_ns, samples)) =
        control.guard(group, || group.measure(|| supervise(child.pid, audit)))?
    else {
        return Ok(None);
    };
    let cpu_ms = samples
        .last()
        .context("missing final CPU measurement")?
        .cpu_ms;
    let (peak_kib, oom) = group.usage()?;
    let text = |handle: thread::JoinHandle<io::Result<Vec<u8>>>| -> Result<String> {
        let bytes = handle.join().ok().context("failed to read task output")??;
        ensure!(bytes.len() <= 1024 * 1024, "task output exceeds limit");
        let text = String::from_utf8(bytes).context("task output is not UTF-8")?;
        if request
            .env
            .values()
            .any(|v| !v.is_empty() && text.contains(v))
        {
            return Ok("[redacted]".into());
        }
        Ok(text)
    };
    Ok(Some(json!({
        "version": 1, "exit_code": if oom {137} else {exit},
        "stdout": text(stdout)?, "stderr": text(stderr)?,
        "cpu_ms": cpu_ms, "peak_kib": peak_kib, "resource_failure": oom,
        "sample_origin_ns":sample_origin_ns, "samples":samples,
        "confirmed": record.confirmed, "operations": record.operations,
    })))
}
