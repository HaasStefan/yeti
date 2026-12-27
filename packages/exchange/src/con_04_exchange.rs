use crate::git::{Repo, copy_pack};
use crate::process::{FRAME, TIMEOUT, invoke};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt;
use std::io::{BufRead, BufReader, Read, Seek, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

pub enum Action {
    Sync {
        revision: String,
        include_dirty: bool,
    },
    Vm {
        args: Vec<String>,
    },
    Exec {
        workspace: String,
        args: Vec<String>,
    },
    Export {
        workspace: String,
        branch: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    Ping {},
    Shutdown {},
    Dashboard {
        workspace: String,
        port: u16,
    },
    Sync {
        commit: String,
    },
    Vm {
        args: Vec<String>,
    },
    Exec {
        workspace: String,
        args: Vec<String>,
    },
    Export {
        workspace: String,
    },
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Problem(pub &'static str, pub &'static str);

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.1)
    }
}

impl std::error::Error for Problem {}

pub(crate) fn failure(error: anyhow::Error) -> Value {
    let Problem(code, message) = error.downcast_ref::<Problem>().copied().unwrap_or(Problem(
        "unavailable",
        "Check Git and the guest connection. Inspect worktrees and refs before retrying.",
    ));
    json!({"ok": false, "error": code, "message": message})
}

pub(crate) fn line(reader: &mut impl BufRead) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    reader.take(FRAME).read_until(b'\n', &mut buffer)?;
    ensure!(buffer.last() == Some(&b'\n'), "Missing or oversized frame.");
    Ok(buffer)
}

pub(crate) fn encode(value: &impl Serialize) -> Result<Vec<u8>> {
    let mut data = serde_json::to_vec(value)?;
    data.push(b'\n');
    ensure!(
        data.len() as u64 <= FRAME,
        Problem("invalid", "Limit each JSON request and reply to 1 MiB.")
    );
    Ok(data)
}

pub(crate) fn reply(input: &mut impl BufRead) -> Result<Value> {
    let value: Value = serde_json::from_slice(&line(input)?)?;
    let valid = match value["ok"].as_bool() {
        Some(true) => !value["data"].is_null(),
        Some(false) => value["error"].is_string() && value["message"].is_string(),
        _ => false,
    };
    ensure!(valid, "Invalid reply.");
    Ok(value)
}

fn exchange(repo: &Path, mut ssh: Command, action: Action) -> Result<Value> {
    let mut source = Repo::checkout(repo)?;
    let mut destination = None;
    let request = match action {
        Action::Sync {
            revision,
            include_dirty,
        } => {
            let mut commit = source.resolve(&revision)?;
            if include_dirty {
                commit = source.dirty(&commit)?;
            }
            Request::Sync { commit }
        }
        Action::Vm { args } => Request::Vm { args },
        Action::Exec { workspace, args } => Request::Exec { workspace, args },
        Action::Export { workspace, branch } => {
            destination = Some((source.new_branch(&branch)?, branch));
            Request::Export { workspace }
        }
    };
    let mut input = tempfile::tempfile()?;
    input.write_all(&encode(&request)?)?;
    if let Request::Sync { commit } = &request {
        input = source.pack(commit, input)?;
    } else {
        input.rewind()?;
    }
    let exporting = destination.is_some();
    let (status, (value, payload), _) = invoke(
        ssh.stdin(input).stderr(Stdio::null()),
        TIMEOUT + Duration::from_secs(60),
        move |pipe| {
            let mut stream = BufReader::new(pipe);
            let value = reply(&mut stream)?;
            let pack = if exporting && value["ok"] == true {
                let mut file = tempfile::tempfile()?;
                copy_pack(stream, &mut file)?;
                Some(file)
            } else {
                ensure!(stream.fill_buf()?.is_empty(), "Unexpected guest output.");
                None
            };
            Ok((value, pack))
        },
    )?;
    ensure!(status.success(), "SSH failed.");
    if value["ok"] == false {
        return Ok(value);
    }
    match request {
        Request::Sync { commit } => {
            ensure!(value["data"]["commit"] == commit, "Wrong import receipt.");
        }
        Request::Exec { .. } => {
            let data = &value["data"];
            ensure!(
                data["stdout"].is_string()
                    && data["stderr"].is_string()
                    && data["exit_code"].is_i64(),
                "Invalid command reply."
            );
        }
        _ => {}
    }
    if let (Some((name, branch)), Some(pack)) = (destination, payload) {
        let commit = value["data"]["commit"].as_str().unwrap_or_default();
        source.publish(pack, commit, &name, None)?;
        return Ok(json!({"ok":true, "data":{"commit":commit, "branch":branch}}));
    }
    Ok(value)
}

pub fn run(repo: &Path, ssh: Command, action: Action) -> Result<Value> {
    Ok(exchange(repo, ssh, action).unwrap_or_else(failure))
}
