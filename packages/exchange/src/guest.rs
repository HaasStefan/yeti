use crate::con_04_exchange::{Problem, Request, encode, failure, line, reply};
use crate::git::{Repo, copy_pack, oid};
use crate::process::{TIMEOUT, bytes, invoke};
use crate::task_02_bridge::Dashboard;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{self, BufRead, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

const REPOSITORY: &str = "/var/lib/yeti/repository";
const INVALID: Problem = Problem("invalid", "Check the guest command and arguments.");

fn demote() -> Result<()> {
    let ok = unsafe {
        libc::initgroups(c"agent".as_ptr(), 1001) == 0
            && libc::setgid(1001) == 0
            && libc::setuid(1001) == 0
            && libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
    };
    ensure!(ok, "Cannot switch to the agent.");
    std::env::set_current_dir("/home/agent")?;
    Ok(())
}

fn agent(cmd: &mut Command) -> &mut Command {
    cmd.env("HOME", "/home/agent")
        .env("USER", "agent")
        .env("LOGNAME", "agent")
        .env("LANG", "C.UTF-8")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
}

fn cli(args: &[String]) -> Result<Value> {
    ensure!(
        matches!(
            args.first().map(String::as_str),
            Some("create" | "list" | "inspect" | "remove")
        ),
        INVALID
    );
    let mut command = if unsafe { libc::geteuid() } == 0 {
        ensure!(args == ["list"], INVALID);
        let mut command = Command::new("setpriv");
        command.current_dir("/home/agent").args([
            "--reuid=1001",
            "--regid=1001",
            "--init-groups",
            "--no-new-privs",
            "--",
            "yeti",
        ]);
        command
    } else {
        Command::new("yeti")
    };
    let (status, out, _) = invoke(
        agent(&mut command).args(args),
        Duration::from_secs(65),
        bytes,
    )?;
    let mut input = out.as_slice();
    let value = reply(&mut input)?;
    ensure!(
        input.is_empty() && value["ok"] == status.success(),
        "Invalid CLI response."
    );
    Ok(value)
}

fn active() -> Result<bool> {
    let list = cli(&["list".into()])?;
    Ok(!list["data"]
        .as_array()
        .context("Service not ready.")?
        .is_empty())
}

fn exec(path: &Path, args: &[String]) -> Result<Value> {
    let (program, args) = args.split_first().context(INVALID)?;
    ensure!(!program.is_empty(), INVALID);
    let (status, out, err) = invoke(
        agent(&mut Command::new(program))
            .args(args)
            .env("GIT_AUTHOR_NAME", "Yeti Agent")
            .env("GIT_AUTHOR_EMAIL", "agent@yeti.invalid")
            .env("GIT_COMMITTER_NAME", "Yeti Agent")
            .env("GIT_COMMITTER_EMAIL", "agent@yeti.invalid")
            .current_dir(path)
            .stderr(Stdio::piped()),
        TIMEOUT,
        bytes,
    )
    .context(Problem(
        "failed",
        "Check the program, its output size and the five-minute time limit.",
    ))?;
    let code = status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or_default());
    Ok(json!({
        "ok": true,
        "data": {
            "stdout": String::from_utf8_lossy(&out),
            "stderr": String::from_utf8_lossy(&err),
            "exit_code": code,
        }
    }))
}

enum Response {
    Reply(Value, Option<File>),
    Dashboard(Dashboard, tempfile::TempDir),
}

fn workspace(name: &str, request: &Request, lock: File) -> Result<Response> {
    demote()?;
    let inspection = cli(&["inspect".into(), name.into()])?;
    if inspection["ok"] == false {
        return Ok(Response::Reply(inspection, None));
    }
    let data = &inspection["data"];
    ensure!(data["name"] == name && data["repo"] == "repo", INVALID);
    ensure!(
        data["state"] == "ready",
        Problem("busy", "Inspect the worktree and wait for it to be ready.")
    );
    let path = Path::new(data["path"].as_str().context(INVALID)?);
    ensure!(path.is_absolute(), INVALID);
    if let Request::Exec { args, .. } = request {
        return Ok(Response::Reply(exec(path, args)?, None));
    }
    if let Request::Dashboard { port, .. } = request {
        ensure!(*port != 0, INVALID);
        let dir = tempfile::Builder::new()
            .prefix("dashboard-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/var/lib/yeti/exchange")?;
        let mut cmd = Command::new("yeti");
        agent(&mut cmd)
            .current_dir(path)
            .args(["task", "serve"])
            .env("YETI_DASHBOARD_SOCKET", dir.path().join("http.sock"))
            .env("YETI_DASHBOARD_HOST_PORT", port.to_string());
        let parent = std::process::id();
        unsafe {
            cmd.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0
                    || libc::getppid() as u32 != parent
                {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                Ok(())
            });
        }
        drop(lock);
        let dashboard = Dashboard::spawn(&mut cmd, *port, None)?;
        ensure!(
            dashboard.ready()["ok"] == true,
            Problem(
                "unavailable",
                "Check the dashboard installation and .yeti/task.json."
            )
        );
        return Ok(Response::Dashboard(dashboard, dir));
    }
    let repo = Repo::checkout(path)?;
    let commit = repo.resolve("HEAD")?;
    let pack = repo.pack(&commit, tempfile::tempfile_in("/var/lib/yeti/exchange")?)?;
    Ok(Response::Reply(
        json!({"ok": true, "data": {"commit": commit}}),
        Some(pack),
    ))
}

fn dispatch(input: &mut impl BufRead) -> Result<Response> {
    ensure!(
        unsafe { libc::geteuid() } == 0,
        "Expected a forced root command."
    );
    unsafe { libc::alarm(60) };
    let request: Request = serde_json::from_slice(&line(input)?).context(INVALID)?;
    unsafe { libc::alarm(0) };
    let root = Path::new(REPOSITORY);
    let metadata = root.symlink_metadata()?;
    ensure!(
        metadata.is_dir() && metadata.uid() == 0 && metadata.mode() & 0o022 == 0,
        "Expected a private repository."
    );
    let lock = File::open(root)?;
    let mode = if matches!(request, Request::Sync { .. } | Request::Shutdown {}) {
        libc::LOCK_EX
    } else {
        libc::LOCK_SH
    };
    ensure!(
        unsafe { libc::flock(lock.as_raw_fd(), mode | libc::LOCK_NB) } == 0,
        Problem("busy", "Wait for the active guest operation to finish.")
    );
    let result = match request {
        Request::Ping {} => {
            active()?;
            json!({"ok":true, "data":{"version":1}})
        }
        Request::Shutdown {} => {
            let (status, _, _) = invoke(
                Command::new("systemctl")
                    .args(["--no-block", "poweroff"])
                    .stdin(Stdio::null())
                    .stderr(Stdio::null()),
                Duration::from_secs(15),
                bytes,
            )?;
            ensure!(status.success(), "Cannot request poweroff.");
            json!({"ok":true, "data":{"version":1}})
        }
        Request::Sync { commit } => {
            ensure!(oid(&commit), INVALID);
            let mut file = tempfile::tempfile_in(root)?;
            unsafe { libc::alarm(300) };
            copy_pack(input, &mut file)?;
            unsafe { libc::alarm(0) };
            Repo::bare(root)?.import(file, &commit, active()?)?;
            json!({"ok":true, "data":{"commit":commit}})
        }
        Request::Vm { args } => {
            demote()?;
            cli(&args)?
        }
        Request::Exec {
            workspace: ref name,
            ..
        }
        | Request::Export {
            workspace: ref name,
        }
        | Request::Dashboard {
            workspace: ref name,
            ..
        } => {
            return workspace(name, &request, lock);
        }
    };
    Ok(Response::Reply(result, None))
}

pub fn serve() -> io::Result<()> {
    let result = dispatch(&mut io::stdin().lock());
    let (data, pack) = result
        .and_then(|response| match response {
            Response::Dashboard(session, dir) => {
                session.guest(&dir.path().join("http.sock"))?;
                Ok((Vec::new(), None))
            }
            Response::Reply(value, pack) => Ok((encode(&value)?, pack)),
        })
        .unwrap_or_else(|e| (encode(&failure(e)).unwrap(), None));
    let mut out = io::stdout().lock();
    out.write_all(&data)?;
    if let Some(mut file) = pack {
        io::copy(&mut file, &mut out)?;
    }
    out.flush()
}
