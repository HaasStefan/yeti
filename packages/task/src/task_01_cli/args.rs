use std::collections::BTreeSet;
use std::env;

use super::{Failure, Result};

pub enum Command {
    Help,
    Schema,
    Graph,
    Run {
        targets: Vec<String>,
        warn_missing: bool,
        warn_double_write: bool,
    },
    History {
        limit: usize,
        before: Option<String>,
    },
    Inspect {
        id: String,
        limit: usize,
        after: u64,
    },
    Logs {
        id: String,
        limit: usize,
        after: Option<String>,
    },
    Clear,
    Serve(u16),
}

fn usage() -> Failure {
    Failure::invalid("Check arguments with yeti task help. Specify each option only once.")
}

fn task_id(id: &str) -> bool {
    id.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphanumeric() || b"_@".contains(b))
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_@.:/+-".contains(&b))
}

fn run(args: &[&str]) -> Result<Command> {
    let mut warn_missing = false;
    let mut warn_double_write = false;
    let mut seen = BTreeSet::new();
    let mut targets = Vec::new();
    for &arg in args {
        match arg {
            "--warn-missing" if !warn_missing => warn_missing = true,
            "--warn-double-write" if !warn_double_write => warn_double_write = true,
            id if task_id(id) && seen.insert(id) => targets.push(id.to_owned()),
            _ => return Err(usage()),
        }
    }
    Ok(Command::Run {
        targets,
        warn_missing,
        warn_double_write,
    })
}

fn identifier(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && !id.contains(char::is_whitespace)
        && !id.contains(char::is_control)
}

fn page(args: &[&str], key: &str) -> Result<(usize, Option<String>)> {
    let mut cursor = None;
    let mut limit = None;
    for pair in args.chunks(2) {
        match pair {
            ["--limit", number] if limit.is_none() => {
                limit = Some(
                    number
                        .parse()
                        .ok()
                        .filter(|n| (1..=100).contains(n))
                        .ok_or_else(|| {
                            Failure::invalid("Use --limit with an integer from 1 to 100.")
                        })?,
                );
            }
            [flag, value] if *flag == key && cursor.is_none() && identifier(value) => {
                cursor = Some((*value).to_owned())
            }
            _ => return Err(usage()),
        }
    }
    Ok((limit.unwrap_or(25), cursor))
}

pub fn parse() -> Result<Command> {
    let owned = env::args_os()
        .skip(1)
        .map(|arg| arg.into_string().map_err(|_| usage()))
        .collect::<Result<Vec<_>>>()?;
    let args: Vec<_> = owned.iter().map(String::as_str).collect();
    Ok(match args.as_slice() {
        ["help" | "--help"] => Command::Help,
        ["schema"] => Command::Schema,
        ["graph"] => Command::Graph,
        ["cache", "clear"] => Command::Clear,
        ["serve"] => Command::Serve(0),
        ["serve", "--port", port] => Command::Serve(
            port.parse()
                .map_err(|_| Failure::invalid("Use --port with an integer from 0 to 65535."))?,
        ),
        ["run", rest @ ..] => return run(rest),
        ["history", rest @ ..] => {
            let (limit, before) = page(rest, "--before")?;
            Command::History { limit, before }
        }
        ["inspect", id, rest @ ..] if identifier(id) => {
            let (limit, after) = page(rest, "--after")?;
            let after = after
                .as_deref()
                .unwrap_or("0")
                .parse()
                .ok()
                .filter(|&n| n <= i64::MAX as u64)
                .ok_or_else(|| {
                    Failure::invalid("Use --after with a nonnegative event sequence.")
                })?;
            Command::Inspect {
                id: (*id).to_owned(),
                limit,
                after,
            }
        }
        ["logs", id, rest @ ..] if identifier(id) => {
            let (limit, after) = page(rest, "--after")?;
            Command::Logs {
                id: (*id).to_owned(),
                limit,
                after,
            }
        }
        _ => return Err(usage()),
    })
}
