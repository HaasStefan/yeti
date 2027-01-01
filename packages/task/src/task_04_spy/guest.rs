use std::fs;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use serde_json::json;

use super::evidence::{Reply, Snapshot};
use super::{Batch, Execution, ObserverFailure, Task};

fn view(root: &Path) -> Result<(PathBuf, String)> {
    ensure!(
        unsafe { libc::geteuid() } == 1001
            && unsafe { libc::getegid() } == 1001
            && fs::read("/etc/yeti/task-guest-v1").is_ok_and(|v| v == b"1\n"),
        "TASK-04 requires the dedicated Linux guest agent; use yeti exec"
    );
    let root = root.canonicalize()?;
    let parts = root
        .strip_prefix("/var/lib/yeti/views")
        .ok()
        .and_then(Path::to_str)
        .and_then(|path| path.split_once('/'));
    let Some((view, "view")) = parts else {
        bail!("TASK-04 requires an owned ready view; use yeti exec")
    };
    let view = view.to_owned();
    Ok((root, view))
}

pub(super) fn capture(root: &Path) -> Result<Batch> {
    let (root, view) = view(root)?;
    Ok(Batch {
        view,
        before: Snapshot::capture(&root)?,
        root,
    })
}

pub(super) fn execute_cancellable(
    root: &Path,
    task: &Task,
    cpu: u32,
    memory_mib: u64,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Execution>> {
    let (root, view) = view(root).map_err(|_| ObserverFailure::new("fspy_view", true))?;
    let Some(before) = Snapshot::capture_until(&root, cancelled)
        .map_err(|_| ObserverFailure::new("fspy_snapshot", true))?
    else {
        return Ok(None);
    };
    Batch { root, view, before }
        .request(task, cpu, memory_mib, Some(cancelled))
        .map_err(|error| {
            error
                .downcast::<ObserverFailure>()
                .unwrap_or_else(|_| ObserverFailure::new("fspy_transport", false))
                .into()
        })
}

fn wait_for_reply(stream: &UnixStream, cancelled: &dyn Fn() -> bool) -> Result<bool> {
    let mut poll = libc::pollfd {
        fd: stream.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        if cancelled() {
            stream.shutdown(Shutdown::Write)?;
            return Ok(true);
        }
        match unsafe { libc::poll(&mut poll, 1, 25) } {
            0 => continue,
            -1 => {
                let error = std::io::Error::last_os_error();
                if error.kind() != std::io::ErrorKind::Interrupted {
                    return Err(error.into());
                }
            }
            _ => return Ok(false),
        }
    }
}

impl Batch {
    pub(crate) fn execute(&self, task: &Task, cpu: u32, memory_mib: u64) -> Result<Execution> {
        self.request(task, cpu, memory_mib, None)?
            .context("unexpected task cancellation")
    }

    fn prepare(
        &self,
        task: &Task,
        cpu: u32,
        memory_mib: u64,
        version: u32,
    ) -> Result<(UnixStream, Vec<u8>)> {
        let bytes = serde_json::to_vec(&json!({
            "version": version, "view": self.view, "command": task.command, "cwd": task.cwd,
            "env": task.env, "cpu": cpu, "memory_mib": memory_mib,
        }))?;
        ensure!(bytes.len() <= 256 * 1024, "TASK-04 command exceeds 256 KiB");
        let stream = UnixStream::connect("/run/yeti/fspy.sock")
            .context("TASK-04 unavailable; check yeti-fspyd in the guest")?;
        let mut peer = libc::ucred {
            pid: 0,
            uid: 1,
            gid: 1,
        };
        let mut size = size_of_val(&peer) as libc::socklen_t;
        ensure!(
            unsafe {
                libc::getsockopt(
                    stream.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_PEERCRED,
                    (&raw mut peer).cast(),
                    &mut size,
                )
            } == 0
                && peer.uid == 0,
            "TASK-04 refused untrusted guest service"
        );
        Ok((stream, bytes))
    }

    fn request(
        &self,
        task: &Task,
        cpu: u32,
        memory_mib: u64,
        cancelled: Option<&dyn Fn() -> bool>,
    ) -> Result<Option<Execution>> {
        let (mut stream, bytes) = if cancelled.is_some() {
            self.prepare(task, cpu, memory_mib, 2)
                .map_err(|_| ObserverFailure::new("fspy_preflight", true))?
        } else {
            self.prepare(task, cpu, memory_mib, 1)?
        };
        let stop_requested = if let Some(cancelled) = cancelled {
            if cancelled() {
                return Ok(None);
            }
            stream.set_write_timeout(Some(Duration::from_secs(10)))?;
            stream.write_all(&[0])?;
            stream.write_all(&(bytes.len() as u32).to_be_bytes())?;
            stream.write_all(&bytes)?;
            let requested = wait_for_reply(&stream, cancelled)?;
            stream.set_read_timeout(Some(Duration::from_secs(10)))?;
            requested
        } else {
            stream.write_all(&bytes)?;
            stream.shutdown(Shutdown::Write)?;
            false
        };
        let mut reply = Vec::new();
        stream.take(16 * 1024 * 1024 + 1).read_to_end(&mut reply)?;
        ensure!(reply.len() <= 16 * 1024 * 1024, "oversize TASK-04 reply");
        let reply: Reply = serde_json::from_slice(&reply)
            .context("incomplete TASK-04 reply; check yeti-fspyd and rerun")?;
        let completed = cancelled.is_some()
            && matches!(
                reply,
                Reply::Success {
                    version: 1,
                    confirmed: 1..,
                    ..
                }
            );
        let result = self
            .before
            .complete(&self.root, reply, stop_requested)
            .map_err(|error| {
                if completed {
                    ObserverFailure::new("fspy_evidence", true).into()
                } else {
                    error
                }
            })?;
        if result.is_some() && cancelled.is_some_and(|check| check()) {
            return Ok(None);
        }
        Ok(result)
    }
}
