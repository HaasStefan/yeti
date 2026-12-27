mod audit;
mod guest;
mod limits;
mod operations;
mod trace;

use std::collections::BTreeMap;
use std::fs::{self, File, Permissions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

const AGENT: u32 = 1001;
const SOCKET: &str = "/run/yeti/fspy.sock";
const JAIL: &str = "/run/yeti/fspy-root";
const MAX_REQUEST: usize = 256 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u32,
    view: String,
    cwd: String,
    command: Vec<String>,
    env: BTreeMap<String, String>,
    cpu: u32,
    memory_mib: u64,
}

fn check(result: i32) -> io::Result<i32> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

fn authorize(stream: &UnixStream) -> Result<()> {
    let mut peer = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = size_of_val(&peer) as libc::socklen_t;
    check(unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut peer).cast(),
            &mut len,
        )
    })?;
    ensure!(
        peer.uid == AGENT && peer.gid == AGENT,
        "not the guest agent"
    );
    Ok(())
}

impl Request {
    fn validate(&self) -> Result<()> {
        ensure!(self.version == 1, "unknown fspy request version");
        ensure!(
            self.view.len() == 36
                && self
                    .view
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() || b == b'-'),
            "invalid view ID"
        );
        ensure!(
            self.cwd == "."
                || self.cwd.split('/').all(|s| {
                    !matches!(s, "" | "." | ".." | ".git") && !s.contains(['\\', '\0'])
                }),
            "unsafe working directory"
        );
        ensure!(
            self.command.first().is_some_and(|s| !s.is_empty())
                && self.command.iter().all(|s| !s.contains('\0')),
            "invalid task command"
        );
        for (key, value) in &self.env {
            ensure!(
                !key.is_empty()
                    && !key.as_bytes()[0].is_ascii_digit()
                    && key.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
                    && !matches!(key.as_str(), "PATH" | "PWD" | "HOME" | "TMPDIR" | "LC_ALL")
                    && !value.contains('\0'),
                "invalid or reserved environment name"
            );
        }
        ensure!(
            (1..=1024).contains(&self.cpu) && (1..=1_048_576).contains(&self.memory_mib),
            "invalid cgroup limits"
        );
        Ok(())
    }

    fn ready(&self) -> Result<PathBuf> {
        let id = &self.view;
        let record: Value =
            serde_json::from_reader(File::open(format!("/var/lib/yeti/registry/{id}.json"))?)?;
        let root = PathBuf::from(format!("/var/lib/yeti/views/{id}/view"));
        ensure!(
            record["id"] == *id
                && record["uid"] == AGENT
                && record["gid"] == AGENT
                && record["phase"] == "ready"
                && record.get("failed_step") == Some(&Value::Null)
                && root.canonicalize()? == root
                && root.metadata()?.uid() == AGENT
                && fs::read_to_string("/proc/self/mountinfo")?
                    .lines()
                    .any(|line| {
                        line.split(' ').nth(4) == root.to_str() && line.contains(" - overlay ")
                    }),
            "not an owned ready workspace"
        );
        Ok(root)
    }
}

fn run(mut stream: &UnixStream, base: &Path) -> Result<Value> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut bytes = Vec::new();
    Read::by_ref(&mut stream)
        .take(MAX_REQUEST as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_REQUEST, "fspy request exceeds limit");
    let request: Request = serde_json::from_slice(&bytes).context("invalid fspy request")?;
    request.validate()?;
    let root = request.ready().context("select an owned ready view")?;
    let group = limits::Group::new(base, &request).context("cannot enforce task cgroup")?;
    guest::isolate(&root).context("cannot isolate workspace")?;
    request.ready().context("workspace no longer ready")?;
    let audit = audit::Audit::attach(group.id()?).context("cannot attach required Aya probe")?;
    let child = guest::start(&request)?;
    let result = trace::run(child, &group, audit, &request)?;
    request.ready().context("workspace no longer ready")?;
    Ok(result)
}

fn handle(mut stream: UnixStream, base: &Path) -> Result<()> {
    let reply = match run(&stream, base) {
        Ok(value) => value,
        Err(error) => json!({"version":1, "error":error.to_string()}),
    };
    let data = serde_json::to_vec(&reply)?;
    ensure!(data.len() <= 16 * 1024 * 1024, "fspy reply exceeds limit");
    stream.write_all(&data)?;
    Ok(())
}

pub fn serve() -> Result<()> {
    ensure!(
        std::env::args_os().len() == 1
            && unsafe { libc::geteuid() } == 0
            && fs::read("/etc/yeti/task-guest-v1")? == b"1\n"
            && Command::new("/run/current-system/sw/bin/systemd-detect-virt")
                .args(["--vm", "--quiet"])
                .status()?
                .success(),
        "yeti-fspyd requires the dedicated Yeti guest"
    );
    let base = limits::delegate()?;
    fs::create_dir_all(JAIL)?;
    match fs::remove_file(SOCKET) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
        _ => (),
    }
    let listener = UnixListener::bind(SOCKET)?;
    fs::set_permissions(SOCKET, Permissions::from_mode(0o660))?;
    unsafe { libc::signal(libc::SIGCHLD, libc::SIG_IGN) };
    for stream in listener.incoming() {
        let stream = stream?;
        if authorize(&stream).is_err() {
            continue;
        }
        match unsafe { libc::fork() } {
            -1 => bail!("cannot fork fspy worker"),
            0 => {
                drop(listener);
                unsafe { libc::signal(libc::SIGCHLD, libc::SIG_DFL) };
                let result = handle(stream, &base);
                unsafe { libc::_exit(i32::from(result.is_err())) }
            }
            _ => (),
        }
    }
    Ok(())
}
