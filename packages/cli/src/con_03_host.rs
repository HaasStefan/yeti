use crate::{cli_01_client, con_03_config, con_03_schema, con_04_exchange, task_02_dashboard};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::Command;
use yeti_containers::Action;
use yeti_protocol::{ErrorCode, VERSION, valid_name, valid_revision};

pub const ACCELERATORS: [&str; 5] = ["auto", "kvm", "hvf", "whpx", "tcg"];

#[derive(Debug)]
pub struct Failure(pub ErrorCode, pub String);

impl Failure {
    pub fn invalid(message: impl Into<String>) -> Self {
        Self(ErrorCode::Invalid, message.into())
    }

    pub fn usage() -> Self {
        Self::invalid("Check command arguments with yeti help or yeti schema containers.")
    }

    pub fn host(error: anyhow::Error) -> Self {
        Self(yeti_containers::error_code(&error), format!("{error:#}"))
    }
}

pub(crate) fn root() -> Result<PathBuf, Failure> {
    let mut git = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            git.env_remove(key);
        }
    }
    let output = git
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|_| Failure(ErrorCode::Unavailable, "Install Git and check PATH.".into()))?;
    let missing = || Failure::invalid("Run this command in a readable Git checkout.");
    if !output.status.success() {
        return Err(missing());
    }
    let path = output.stdout.strip_suffix(b"\n").ok_or_else(missing)?;
    #[cfg(unix)]
    let path = {
        use std::os::unix::ffi::OsStrExt;
        std::ffi::OsStr::from_bytes(path)
    };
    #[cfg(not(unix))]
    let path =
        std::str::from_utf8(path.strip_suffix(b"\r").unwrap_or(path)).map_err(|_| missing())?;
    std::fs::canonicalize(path).map_err(|_| missing())
}

fn execute(arguments: &[OsString]) -> Result<Output, Failure> {
    let args: Vec<_> = arguments
        .iter()
        .map(|s| {
            s.to_str()
                .ok_or_else(|| Failure::invalid("Use UTF-8 command arguments."))
        })
        .collect::<Result<_, _>>()?;
    let (op, mut args) = args.split_first().ok_or_else(Failure::usage)?;
    if *op == "containers" {
        return if args.is_empty() {
            yeti_containers::list()
                .map(Output::Reply)
                .map_err(Failure::host)
        } else {
            Err(Failure::usage())
        };
    }

    let mut name = None;
    let mut image = None;
    let mut accel = None;
    let mut revision = None;
    let mut include_dirty = false;
    let sync = matches!(*op, "up" | "sync");
    while let [flag, rest @ ..] = args {
        if *flag == "--include-dirty" && sync && !include_dirty {
            include_dirty = true;
            args = rest;
            continue;
        }
        if !flag.starts_with('-') || *flag == "--" {
            break;
        }
        let [value, tail @ ..] = rest else {
            return Err(Failure::usage());
        };
        match *flag {
            "--name" if name.is_none() && valid_name(value) => name = Some(*value),
            "--image"
                if matches!(*op, "up" | "rebuild")
                    && image.is_none()
                    && !value.is_empty()
                    && !value.starts_with('-') =>
            {
                image = Some(PathBuf::from(value))
            }
            "--accel" if *op == "up" && accel.is_none() && ACCELERATORS.contains(value) => {
                accel = Some(*value)
            }
            "--revision" if sync && revision.is_none() && valid_revision(value) => {
                revision = Some(*value)
            }
            _ => return Err(Failure::usage()),
        }
        args = tail;
    }
    let name = name.unwrap_or("default");
    let action = match (*op, args) {
        ("dashboard", _) => return task_02_dashboard::start(name, args).map(Output::Dashboard),
        ("up" | "sync", []) => {
            let repo = root()?;
            let transfer = yeti_exchange::Action::Sync {
                revision: revision.unwrap_or("HEAD").into(),
                include_dirty,
            };
            if *op == "sync" {
                return con_04_exchange::run(&repo, name, transfer).map(Output::Reply);
            }
            let up = Action::Up {
                config: con_03_config::read(&repo)?,
                image,
                accel: accel.unwrap_or("auto").into(),
            };
            let mut instance = yeti_containers::manage(&repo, name, up).map_err(Failure::host)?;
            let mut imported = con_04_exchange::run(&repo, name, transfer)
                .map_err(|Failure(code, message)| {
                    Failure(code, format!("The environment started or was reused, but sync did not confirm the import. {message}"))
                })?;
            instance["commit"] = imported["commit"].take();
            return Ok(Output::Reply(instance));
        }
        ("stop", []) => Action::Stop,
        ("start", []) => Action::Start,
        ("rebuild", []) => {
            let repo = root()?;
            let config = con_03_config::read(&repo)?;
            return yeti_containers::manage(&repo, name, Action::Rebuild { image, config })
                .map(Output::Reply)
                .map_err(Failure::host);
        }
        ("destroy", []) => Action::Destroy,
        _ => {
            let exchange = con_04_exchange::parse(op, args)?;
            return con_04_exchange::run(&root()?, name, exchange).map(Output::Reply);
        }
    };
    yeti_containers::manage(&root()?, name, action)
        .map(Output::Reply)
        .map_err(Failure::host)
}

enum Output {
    Reply(Value),
    Dashboard(task_02_dashboard::Dashboard),
}

pub fn run(arguments: &[OsString], output: &mut impl Write) -> Option<io::Result<u8>> {
    let op = arguments.first()?.to_str()?;
    if !con_03_schema::COMMANDS.iter().any(|entry| entry.0 == op) {
        return None;
    }
    let (reply, status) = match execute(arguments) {
        Ok(Output::Dashboard(dashboard)) => return Some(dashboard.serve(output)),
        Ok(Output::Reply(data)) => (json!({"version": VERSION, "ok": true, "data": data}), 0),
        Err(Failure(error, message)) => {
            let recovery = con_03_schema::recovery(error);
            (
                json!({
                    "version": VERSION, "ok": false, "error": error, "message": message,
                    "action": recovery["action"], "retry": recovery["retry"]
                }),
                cli_01_client::error_exit(error),
            )
        }
    };
    Some(writeln!(output, "{reply}").map(|()| status))
}
