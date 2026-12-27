use crate::con_03_host::failure;
use crate::platform;
use crate::state::Instance;
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use yeti_protocol::ErrorCode;

pub(crate) fn keygen(repo: &Path, dir: &Path) -> Result<()> {
    platform::tool(repo, "ssh")?;
    let mut diagnostic = tempfile::tempfile_in(dir)?;
    let mut child = platform::tool(repo, "ssh-keygen")?
        .current_dir(platform::command_path(dir))
        .args([
            "-q",
            "-t",
            "ed25519",
            "-N",
            "",
            "-C",
            "yeti",
            "-f",
            "id_ed25519",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(diagnostic.try_clone()?)
        .spawn()?;
    let status = platform::wait(&mut child, Duration::from_secs(15))?;
    if !status.success() {
        diagnostic.rewind()?;
        let mut bytes = Vec::new();
        diagnostic.take(2048).read_to_end(&mut bytes)?;
        let message = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
        let recovery = if message.contains("programdata") {
            "Restore the Windows ProgramData environment variable"
        } else if message.contains("permission denied") || message.contains("access is denied") {
            "Check write access to the private YETI_HOME directory"
        } else if message.contains("no space left") {
            "Free space on the YETI_HOME volume"
        } else {
            "Check OpenSSH Ed25519 support and the private YETI_HOME directory"
        };
        bail!("Cannot create the guest identity (ssh-keygen {status}). {recovery}")
    }
    Ok(())
}

fn console_key(dir: &Path) -> Result<Option<String>> {
    let log = File::open(dir.join("serial.log"))?;
    for line in BufReader::new(log.take(8 << 20)).split(b'\n') {
        let line = line?;
        let Some(value) = line.strip_prefix(b"YETI_HOST_KEY=ssh-ed25519 ") else {
            continue;
        };
        let value = value.strip_suffix(b"\r").unwrap_or(value);
        if value.len() < 68 {
            continue;
        }
        ensure!(
            value.len() == 68
                && value.starts_with(b"AAAAC3NzaC1lZDI1NTE5AAAAI")
                && value
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || b"+/".contains(b)),
            "Invalid guest Ed25519 host key. Check the trusted image"
        );
        return Ok(Some(format!("ssh-ed25519 {}", std::str::from_utf8(value)?)));
    }
    Ok(None)
}

fn pin(dir: &Path, vm: &mut Instance) -> Result<bool> {
    let Some(key) = console_key(dir)? else {
        return Ok(false);
    };
    if let Some(pinned) = &vm.host_key {
        ensure!(
            *pinned == key,
            failure(
                ErrorCode::Conflict,
                "Guest host key changed. Verify the image and recover the original disk"
            )
        );
    } else {
        vm.host_key = Some(key.clone());
        vm.save(dir)?;
    }
    fs::write(dir.join("known_hosts"), format!("yeti {key}\n"))?;
    Ok(true)
}

pub(crate) fn command(repo: &Path, dir: &Path, vm: &Instance) -> Result<Command> {
    let run = vm.run.as_ref().context("Start the guest first")?;
    let key = vm
        .host_key
        .as_ref()
        .context("Wait for a verified guest host key")?;
    ensure!(
        fs::read_to_string(dir.join("known_hosts"))? == format!("yeti {key}\n"),
        failure(
            ErrorCode::Conflict,
            "Guest pin file changed. Verify private Yeti storage"
        )
    );
    let mut ssh = platform::tool(repo, "ssh")?;
    ssh.current_dir(platform::command_path(dir))
        .args([
            "-F",
            "none",
            "-T",
            "-a",
            "-x",
            "-e",
            "none",
            "-o",
            "IdentityFile=./id_ed25519",
        ])
        .args([
            "-o",
            "BatchMode=yes",
            "-o",
            "IdentitiesOnly=yes",
            "-o",
            "IdentityAgent=none",
        ])
        .args([
            "-o",
            "PreferredAuthentications=publickey",
            "-o",
            "ClearAllForwardings=yes",
        ])
        .args([
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "HostKeyAlgorithms=ssh-ed25519",
        ])
        .args([
            "-o",
            "UserKnownHostsFile=./known_hosts",
            "-o",
            "GlobalKnownHostsFile=none",
        ])
        .args([
            "-o",
            "HostKeyAlias=yeti",
            "-o",
            "UpdateHostKeys=no",
            "-o",
            "ConnectTimeout=4",
        ])
        .args(["-o", "ServerAliveInterval=5", "-o", "ServerAliveCountMax=3"])
        .args(["-p", &run.port.to_string(), "root@127.0.0.1"]);
    Ok(ssh)
}

#[derive(Debug)]
struct LostReply;

impl std::fmt::Display for LostReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OpenSSH did not confirm the guest reply")
    }
}

fn request(repo: &Path, dir: &Path, vm: &Instance, op: &str) -> Result<()> {
    let mut response = tempfile::tempfile_in(dir)?;
    let mut diagnostic = tempfile::tempfile_in(dir)?;
    let mut child = command(repo, dir, vm)?
        .stdin(Stdio::piped())
        .stdout(response.try_clone()?)
        .stderr(diagnostic.try_clone()?)
        .spawn()?;
    let sent = writeln!(child.stdin.take().unwrap(), "{{\"op\":\"{op}\"}}");
    let status = platform::wait(&mut child, Duration::from_secs(12)).context(LostReply)?;
    if !status.success() {
        diagnostic.rewind()?;
        let mut bytes = Vec::new();
        diagnostic.take(4096).read_to_end(&mut bytes)?;
        let message = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
        if message.contains("permission denied") || message.contains("host key verification failed")
        {
            bail!(failure(
                ErrorCode::Denied,
                "OpenSSH rejected authentication. Check the guest identity and pinned host key"
            ));
        }
        return Err(anyhow::anyhow!("SSH session ended with {status}")).context(LostReply);
    }
    sent.context(LostReply)?;
    response.rewind()?;
    let data: Value = serde_json::from_reader(response.take(4096)).context(LostReply)?;
    ensure!(
        data["error"] != "busy",
        failure(
            ErrorCode::Busy,
            "Wait for the active guest operation to finish"
        )
    );
    ensure!(data["ok"] == true, "Guest rejected the lifecycle request");
    ensure!(
        data["data"]["version"].is_null() || data["data"]["version"] == 1,
        "Use an image with guest protocol version 1"
    );
    Ok(())
}

pub(crate) fn ready(repo: &Path, dir: &Path, vm: &mut Instance) -> Result<()> {
    if vm.run.as_ref().is_some_and(|r| r.ready) {
        return request(repo, dir, vm, "ping");
    }
    let timeout = if vm.host_key.is_none() {
        (600 + 6 * u64::from(vm.config.disk_gib)).min(1800)
    } else {
        180
    };
    let deadline = Instant::now() + Duration::from_secs(timeout);
    let mut pinned = false;
    while Instant::now() < deadline {
        ensure!(
            vm.active()?,
            "QEMU exited. Check the private qemu.log and serial.log"
        );
        if !pinned {
            pinned = pin(dir, vm)?;
        }
        if pinned && request(repo, dir, vm, "ping").is_ok() {
            vm.run.as_mut().unwrap().ready = true;
            vm.initialized = true;
            vm.save(dir)?;
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    bail!("Guest not ready. Check the private qemu.log and serial.log, then retry start")
}

pub(crate) fn stop(repo: &Path, dir: &Path, vm: &mut Instance) -> Result<()> {
    if vm.active()? {
        if !vm.run.as_ref().is_some_and(|r| r.ready) {
            ensure!(
                pin(dir, vm)?,
                "Wait for a verified guest before requesting shutdown"
            );
        }
        let reply = request(repo, dir, vm, "shutdown");
        if reply.as_ref().is_err_and(|e| !e.is::<LostReply>()) {
            return reply;
        }
        let deadline = Instant::now() + Duration::from_secs(90);
        while vm.active()? {
            if Instant::now() >= deadline {
                reply
                    .context("QEMU is still running after the shutdown request. Check the guest and retry stop")?;
                bail!(
                    "QEMU is still running after the guest accepted shutdown. Check the guest and retry stop"
                )
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    vm.run = None;
    vm.save(dir)
}
