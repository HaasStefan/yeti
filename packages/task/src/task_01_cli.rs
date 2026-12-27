mod args;
mod schema;
mod state;

use std::io;
use std::path::Path;

use serde_json::{Value, json};
use yeti_task::model::{Attempt, Policy};
use yeti_task::task_05_cache::Cache;
use yeti_task::task_05_history::{Store, redact, snapshot};
use yeti_task::{task_01_engine, task_02_server, task_03_graph};

use args::Command;

type Result<T> = std::result::Result<T, Failure>;

pub enum Failure {
    Invalid(String),
    Busy,
    NotFound,
    Unavailable,
    Failed(String),
}

impl Failure {
    fn invalid(message: &str) -> Self {
        Self::Invalid(message.into())
    }

    fn settings(error: anyhow::Error) -> Self {
        let cause = error.to_string();
        let line = cause.lines().next().unwrap_or("Invalid graph");
        Self::Invalid(format!("{line}. Check the checkout and yeti task schema."))
    }

    pub fn reply(self) -> (Value, u8) {
        let (code, message) = match self {
            Self::Invalid(message) => ("invalid", message),
            Self::Failed(message) => ("failed", message),
            Self::NotFound => ("not_found", "Select a run from yeti task history.".into()),
            Self::Busy => (
                "busy",
                "Wait for the active run or cache operation to finish.".into(),
            ),
            Self::Unavailable => (
                "unavailable",
                "Check the guest installation and private task state directory.".into(),
            ),
        };
        let errors = schema::errors();
        let recovery = &errors[code];
        (
            json!({
                "version":1, "ok":false, "error":code, "message":message,
                "action":recovery["action"], "retry":recovery["retry"]
            }),
            recovery["exit"].as_u64().unwrap() as u8,
        )
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::WouldBlock {
            Self::Busy
        } else {
            Self::Unavailable
        }
    }
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        match error.downcast_ref::<rusqlite::Error>() {
            Some(rusqlite::Error::QueryReturnedNoRows) => Self::NotFound,
            Some(rusqlite::Error::SqliteFailure(err, _))
                if err.code == rusqlite::ErrorCode::DatabaseBusy =>
            {
                Self::Busy
            }
            _ => Self::Failed(format!(
                "{error}. Check the task state and inspect the run before retrying."
            )),
        }
    }
}

fn history(store: &Store, project: &str, limit: usize, before: Option<&str>) -> Result<Value> {
    let mut runs = store.runs(project, limit + 1, before)?;
    let more = runs.len() > limit;
    runs.truncate(limit);
    let next = runs.last().filter(|_| more).map(|run| &run.id);
    let summaries: Vec<_> = runs
        .iter()
        .map(|run| {
            json!({
                "id":run.id, "project":run.project, "revision":run.revision,
                "state":run.state, "startedMs":run.started_ms, "finishedMs":run.finished_ms
            })
        })
        .collect();
    Ok(json!({"runs":summaries, "nextBefore":next}))
}

fn logs(attempts: &[Attempt], limit: usize, after: Option<&str>) -> Result<Value> {
    let cursor = |attempt: &Attempt| format!("{}:{}", attempt.task_id, attempt.attempt);
    let start = match after {
        None => 0,
        Some(key) => {
            attempts
                .iter()
                .position(|item| cursor(item) == key)
                .ok_or_else(|| {
                    Failure::invalid("Use nextAfter from the previous page of logs for this run.")
                })?
                + 1
        }
    };
    let end = (start + limit).min(attempts.len());
    let page = &attempts[start..end];
    let next = page.last().filter(|_| end < attempts.len()).map(cursor);
    let logs: Vec<_> = page
        .iter()
        .map(|item| {
            json!({
                "runId":item.run_id, "taskId":item.task_id, "attempt":item.attempt,
                "stdout":item.stdout, "stderr":item.stderr
            })
        })
        .collect();
    Ok(json!({"logs":logs, "nextAfter":next}))
}

fn query(command: Command, state: &Path, project: &str) -> Result<Value> {
    let store = Store::open(state)?;
    match state::lock(state) {
        Ok(_lock) => store.recover(project)?,
        Err(Failure::Busy) => {}
        Err(error) => return Err(error),
    }
    let id = match &command {
        Command::History { limit, before } => {
            return history(&store, project, *limit, before.as_deref());
        }
        Command::Inspect { id, .. } | Command::Logs { id, .. } => id,
        _ => unreachable!(),
    };
    let run = store.run(id)?;
    if run.project != project {
        return Err(Failure::NotFound);
    }
    let attempts = store.attempts(id)?;
    match &command {
        Command::Logs { limit, after, .. } => logs(&attempts, *limit, after.as_deref()),
        Command::Inspect { limit, after, .. } => {
            let mut events = store.events(id, *after, limit + 1)?;
            let more = events.len() > *limit;
            events.truncate(*limit);
            let next = events.last().filter(|_| more).map(|event| event.sequence);
            Ok(json!({"run":run, "attempts":attempts, "events":events, "nextAfter":next}))
        }
        _ => unreachable!(),
    }
}

pub fn run() -> Result<Option<Value>> {
    let command = args::parse()?;
    match command {
        Command::Help => return Ok(Some(schema::help())),
        Command::Schema => return Ok(Some(schema::catalog())),
        _ => {}
    }
    let root = state::root()?;
    if matches!(command, Command::Graph | Command::Run { .. }) {
        let (mut config, graph) = task_03_graph::load(&root).map_err(Failure::settings)?;
        let Command::Run {
            targets,
            warn_missing,
            warn_double_write,
        } = command
        else {
            return Ok(Some(json!(snapshot(&graph))));
        };
        for target in &targets {
            if graph
                .tasks
                .binary_search_by_key(&target.as_str(), |task| task.id.as_str())
                .is_err()
            {
                return Err(Failure::Invalid(format!(
                    "Unknown task {target}. Select an ID from yeti task graph."
                )));
            }
        }
        if warn_missing {
            config.missing_dependency = Policy::Warn;
        }
        if warn_double_write {
            config.double_write = Policy::Warn;
        }
        let state = state::project(&root, &config.project)?;
        return task_01_engine::run(&root, &state, &config, &graph, &targets)
            .map(Some)
            .map_err(|error| {
                if let Some(failure) = error.downcast_ref::<task_01_engine::RunFailure>() {
                    return Failure::Failed(failure.to_string());
                }
                if error
                    .downcast_ref::<io::Error>()
                    .is_some_and(|e| e.kind() == io::ErrorKind::WouldBlock)
                {
                    return Failure::Busy;
                }
                let cause = redact(&graph, &format!("{error:#}"));
                Failure::Failed(format!("{cause}. Check yeti task history before retrying."))
            });
    }
    let project = task_03_graph::config(&root)
        .map_err(Failure::settings)?
        .project;
    let state = state::project(&root, &project)?;
    let data = match command {
        Command::Serve(port) => {
            task_02_server::serve_project(&root, &state, &project, port)?;
            return Ok(None);
        }
        Command::Clear => {
            let _lock = state::lock(&state)?;
            Cache::open(&state, &project)?.clear()?
        }
        _ => query(command, &state, &project)?,
    };
    Ok(Some(data))
}
