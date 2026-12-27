use std::fs;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use serde_json::json;

use super::evidence::{Reply, Snapshot};
use super::{Batch, Execution, Task};

pub(super) fn capture(root: &Path) -> Result<Batch> {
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
    Ok(Batch {
        view: view.to_owned(),
        before: Snapshot::capture(&root)?,
        root,
    })
}

impl Batch {
    pub(crate) fn execute(&self, task: &Task, cpu: u32, memory_mib: u64) -> Result<Execution> {
        let bytes = serde_json::to_vec(&json!({
            "version": 1, "view": self.view, "command": task.command, "cwd": task.cwd,
            "env": task.env, "cpu": cpu, "memory_mib": memory_mib,
        }))?;
        ensure!(bytes.len() <= 256 * 1024, "TASK-04 command exceeds 256 KiB");
        let mut stream = UnixStream::connect("/run/yeti/fspy.sock")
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
        stream.write_all(&bytes)?;
        stream.shutdown(Shutdown::Write)?;
        let mut reply = Vec::new();
        stream.take(16 * 1024 * 1024 + 1).read_to_end(&mut reply)?;
        ensure!(reply.len() <= 16 * 1024 * 1024, "oversize TASK-04 reply");
        let reply: Reply = serde_json::from_slice(&reply)
            .context("incomplete TASK-04 reply; check yeti-fspyd and rerun")?;
        self.before.finish(&self.root, reply)
    }
}
