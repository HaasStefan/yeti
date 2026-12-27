use std::collections::BTreeSet;
use std::env;
use std::fs::{self, DirBuilder};
use std::io::{self, Write};
use std::net::SocketAddr;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use rustix::process::{getegid, geteuid};
use serde_json::{Value, json};
use tokio::runtime::Builder;
use tonic::{Code, Status};
use yeti_ci::ci_01_contract::{
    CacheMode, CiConfig, GuestIdentity, Scope, WorkerCaps, valid_task_id,
};
use yeti_ci::ci_01_transport::{Tls, validate_uri};
use yeti_ci::{ci_01_cache, ci_01_orchestrator, ci_01_schedule, ci_01_transport, ci_01_worker};
use yeti_protocol::valid_name;
use yeti_task::model::Config;
use yeti_task::task_03_graph;

const CONFIG: &str = include_str!("../../../docs/public/schemas/ci-v1.schema.json");

type Result<T> = std::result::Result<T, Failure>;

enum Failure {
    Invalid(String),
    Unavailable(&'static str),
    RunnerDetail(String),
    Denied,
    Busy,
    Failed(Value),
}

impl Failure {
    fn invalid(message: &str) -> Self {
        Self::Invalid(message.into())
    }

    fn runner(error: anyhow::Error) -> Self {
        let category = ci_01_worker::failure_category(&error);
        if let Some(view) = error.downcast_ref::<ci_01_worker::RetainedView>() {
            return Self::RunnerDetail(if category == "ci_unknown" {
                view.to_string()
            } else {
                format!("{category}: {view}")
            });
        }
        if category != "ci_unknown" {
            return Self::RunnerDetail(format!(
                "{category}: check the pinned worker view and guest observer before retrying."
            ));
        }
        if matches!(
            error.downcast_ref::<Status>().map(Status::code),
            Some(Code::PermissionDenied | Code::Unauthenticated)
        ) {
            return Self::Denied;
        }
        if error
            .downcast_ref::<io::Error>()
            .is_some_and(|e| e.kind() == io::ErrorKind::WouldBlock)
        {
            return Self::Busy;
        }
        let message = error.to_string();
        if ["unknown task:", "repeatable:", "shareable:"]
            .iter()
            .any(|prefix| message.starts_with(prefix))
        {
            return Self::Invalid(format!("{message}. Check task IDs with yeti task graph."));
        }
        Self::Unavailable(
            "Check the pinned view, graph, runner capacity, peer grants and certificates.",
        )
    }

    fn reply(self) -> (Value, u8) {
        let (code, message) = match &self {
            Self::Invalid(message) => ("invalid", message.as_str()),
            Self::Unavailable(message) => ("unavailable", *message),
            Self::RunnerDetail(message) => ("unavailable", message.as_str()),
            Self::Denied => (
                "denied",
                "Use an authorized runner and a matching repository, project and role.",
            ),
            Self::Busy => ("busy", "Wait for this project's active run to finish."),
            Self::Failed(_) => (
                "failed",
                "The run failed. Check data.error and the ordered events before starting a new run.",
            ),
        };
        let errors = errors();
        let detail = &errors[code];
        let mut reply = json!({
            "version":1,"ok":false,"error":code,"message":message,
            "action":detail["action"],"retry":detail["retry"]
        });
        if let Self::Failed(summary) = self {
            reply["data"] = summary;
        }
        (reply, detail["exit"].as_u64().unwrap() as u8)
    }
}

fn errors() -> Value {
    json!({
        "invalid":{"exit":2,"action":"correct_input","retry":"never"},
        "unavailable":{"exit":3,"action":"check_runner_and_inspect","retry":"after_inspection"},
        "denied":{"exit":4,"action":"check_access","retry":"never"},
        "busy":{"exit":5,"action":"wait_for_run","retry":"after_release"},
        "failed":{"exit":1,"action":"inspect_and_repair","retry":"after_repair"}
    })
}

fn summary_schema(success: bool) -> Value {
    let mut properties = json!({
        "version":{"const":1}, "runId":{"type":"string","minLength":1},
        "snapshot":{"type":"object","required":["commit","tree"]},
        "graphDigest":{"type":"string","pattern":"^[a-f0-9]{64}$"},
        "attempts":{"type":"array","items":{"type":"object","required":["taskId","attempt","state","cache"]}},
        "events":{"type":"array","items":{"type":"object","required":["sequence","runId","kind","elapsedMs","data"]}},
        "workers":{"type":"array","items":{"type":"object","required":["workerId","activeMs","elapsedMs","cpuMs","peakKiB"]}},
        "elapsedMs":{"type":"integer","minimum":0}, "criticalChainMs":{"type":"integer","minimum":0},
        "warnings":{"type":"array","items":{"type":"string"}},
        "conditional":{"type":"array","items":{"type":"string"}}
    });
    if success {
        properties["state"] = json!({"const":"succeeded"});
        properties["output"] = json!({"type":"string","pattern":"^/"});
        properties["error"] = json!({"type":"null"});
    } else {
        properties["state"] = json!({"const":"failed"});
        properties["output"] = json!({"type":"null"});
        properties["error"] = json!({"type":"object","required":["code","message","action"]});
    }
    let required: Vec<_> = properties.as_object().unwrap().keys().collect();
    json!({"type":"object","properties":properties,"required":required})
}

fn discovery(schema: bool) -> Value {
    let mut commands = json!({
        "orchestrate":{"usage":"yeti ci orchestrate [TASK...]","example":"yeti ci orchestrate web:test","mutates":true,
            "description":"Start at the root of a ready view. Set YETI_CI_REPO. Omit YETI_CI_LISTEN to run without peers. Set YETI_CI_CACHE for remote cache access."},
        "worker":{"usage":"yeti ci worker","example":"yeti ci worker","mutates":true,
            "description":"Start in a matching ready view. Set YETI_CI_REPO, YETI_CI_WORKER_ID and YETI_CI_ORCHESTRATOR."},
        "cache":{"usage":"yeti ci cache","example":"yeti ci cache","mutates":true,
            "description":"Serve the shared cache outside a checkout. Set YETI_CI_LISTEN and YETI_CI_CACHE_DIR."},
        "help":{"usage":"yeti ci help","example":"yeti ci help","mutates":false},
        "schema":{"usage":"yeti ci schema","example":"yeti ci schema","mutates":false}
    });
    if !schema {
        return json!({"version":1,"commands":commands,"schema":"yeti ci schema"});
    }
    let config: Value = serde_json::from_str(CONFIG).unwrap();
    let draft = &config["$schema"];
    for (name, command) in commands.as_object_mut().unwrap() {
        let mut request = json!({
            "$schema":draft, "type":"object", "additionalProperties":false,
            "required":["version","op"], "properties":{"version":{"const":1},"op":{"const":name}}
        });
        let data = match name.as_str() {
            "orchestrate" => {
                request["properties"]["targets"] = config["$defs"]["taskIds"].clone();
                summary_schema(true)
            }
            "worker" => {
                json!({"type":"object","required":["role","workerId"],"properties":{"role":{"const":"worker"},"workerId":{"type":"string"}}})
            }
            "cache" => {
                json!({"type":"object","required":["role","listen"],"properties":{"role":{"const":"cache"},"listen":{"type":"string"}}})
            }
            _ => {
                json!({"type":"object","required":["version","commands"],"properties":{"version":{"const":1}}})
            }
        };
        command["request"] = request;
        command["response"] = json!({
            "$schema":draft, "oneOf":[
                {"type":"object","required":["version","ok","data"],"additionalProperties":false,
                    "properties":{"version":{"const":1},"ok":{"const":true},"data":data}},
                {"type":"object","required":["version","ok","error","message","action","retry"],"additionalProperties":false,
                    "properties":{"version":{"const":1},"ok":{"const":false},"error":{"enum":["invalid","unavailable","denied","busy"]},
                    "message":{"type":"string"},"action":{"type":"string"},"retry":{"type":"string"}}}
            ]
        });
        if name == "orchestrate" {
            let failure = &mut command["response"]["oneOf"][1];
            failure["properties"]["error"]["enum"]
                .as_array_mut()
                .unwrap()
                .push(json!("failed"));
            failure["properties"]["data"] = summary_schema(false);
            failure["if"] = json!({"properties":{"error":{"const":"failed"}}});
            failure["then"] = json!({"required":["data"]});
            failure["else"] = json!({"properties":{"data":false}});
        }
    }
    json!({"version":1,"commands":commands,"config":config,"success_exit":0,"errors":errors(),
        "transport":"yeti.ci.v1","runner":"Use https://HOST:PORT for peers and IP:PORT for listeners. Set YETI_CI_CA, YETI_CI_CERT and YETI_CI_KEY for network access, plus YETI_CI_ALLOWLIST for listeners. Use absolute paths outside the checkout. YETI_CI_HOME selects private orchestrator state."})
}

fn setting(name: &str) -> Result<String> {
    env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Failure::Invalid(format!("Set {name} on the runner.")))
}

fn reject(names: &[&str]) -> Result<()> {
    if let Some(name) = names.iter().find(|name| env::var_os(name).is_some()) {
        return Err(Failure::Invalid(format!("Unset {name} for this role.")));
    }
    Ok(())
}

fn endpoint(name: &str) -> Result<String> {
    let uri = setting(name)?;
    validate_uri(&uri)
        .map_err(|_| Failure::Invalid(format!("Use https://HOST:PORT for {name}.")))?;
    Ok(uri)
}

fn external(path: &Path, root: Option<&Path>) -> bool {
    path.is_absolute()
        && !path.components().any(|part| part == Component::ParentDir)
        && !path.starts_with("/workspace")
        && !path.starts_with("/var/lib/yeti/views")
        && !root.is_some_and(|dir| path.starts_with(dir))
}

fn network(root: Option<&Path>, server: bool) -> Result<()> {
    if server {
        setting("YETI_CI_LISTEN")?
            .parse::<SocketAddr>()
            .map_err(|_| Failure::invalid("Use IP:PORT for YETI_CI_LISTEN."))?;
    } else {
        reject(&["YETI_CI_ALLOWLIST"])?;
    }
    for name in ["YETI_CI_CA", "YETI_CI_CERT", "YETI_CI_KEY"]
        .into_iter()
        .chain(server.then_some("YETI_CI_ALLOWLIST"))
    {
        let path = PathBuf::from(setting(name)?);
        if !external(&path, root)
            || !path.symlink_metadata().is_ok_and(|meta| meta.is_file())
            || !path.canonicalize().is_ok_and(|p| external(&p, root))
        {
            return Err(Failure::Invalid(format!(
                "Set {name} to an absolute regular file outside the checkout."
            )));
        }
    }
    Ok(())
}

fn caller() -> Result<()> {
    if !cfg!(target_os = "linux") || geteuid().as_raw() != 1001 || getegid().as_raw() != 1001 {
        return Err(Failure::Denied);
    }
    Ok(())
}

fn state(root: &Path, scope: &Scope) -> Result<PathBuf> {
    let home = env::var_os("YETI_CI_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/var/lib/yeti/tasks/1001/.ci"));
    let repo = home.join(&scope.repo);
    let state = repo.join(&scope.project);
    if !external(&home, Some(root))
        || root.starts_with(&home)
        || state.ancestors().any(|p| p.is_symlink())
    {
        return Err(Failure::invalid(
            "Use an absolute private YETI_CI_HOME outside the checkout without links or '..'.",
        ));
    }
    caller()?;
    GuestIdentity::detect().map_err(|_| Failure::Denied)?;
    for dir in [&home, &repo, &state] {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|_| Failure::Unavailable("Check write access to YETI_CI_HOME."))?;
        if !dir
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && m.uid() == geteuid().as_raw() && m.mode() & 0o077 == 0)
        {
            return Err(Failure::invalid(
                "Use runner-owned CI state directories with mode 0700.",
            ));
        }
    }
    Ok(state)
}

async fn cache() -> Result<Option<Value>> {
    reject(&[
        "YETI_CI_REPO",
        "YETI_CI_WORKER_ID",
        "YETI_CI_ORCHESTRATOR",
        "YETI_CI_CACHE",
        "YETI_CI_HOME",
    ])?;
    let dir = PathBuf::from(setting("YETI_CI_CACHE_DIR")?);
    if !external(&dir, None)
        || dir
            .ancestors()
            .any(|p| p.is_symlink() || p.join(".git").exists())
    {
        return Err(Failure::invalid(
            "Use an absolute YETI_CI_CACHE_DIR outside the checkout without links or '..'.",
        ));
    }
    network(None, true)?;
    caller()?;
    ci_01_cache::serve_from_env().await.map_err(|_| {
        Failure::Unavailable("Check cache storage, listener, TLS files and allowlist.")
    })?;
    Ok(None)
}

async fn worker(root: &Path, scope: Scope, task: &Config) -> Result<Value> {
    reject(&["YETI_CI_LISTEN", "YETI_CI_CACHE", "YETI_CI_HOME"])?;
    let worker_id = setting("YETI_CI_WORKER_ID")?;
    if !valid_name(&worker_id) || worker_id == "local" {
        return Err(Failure::invalid(
            "Use a unique workspace name other than local for YETI_CI_WORKER_ID.",
        ));
    }
    let uri = endpoint("YETI_CI_ORCHESTRATOR")?;
    network(Some(root), false)?;
    caller()?;
    let snapshot = ci_01_worker::guest_pin(root, &scope.repo).map_err(|_| Failure::Denied)?;
    let caps = WorkerCaps {
        worker_id: worker_id.clone(),
        guest: GuestIdentity::detect().map_err(|_| Failure::Denied)?,
        capacity: ci_01_schedule::capacity(task)
            .map_err(|_| Failure::Unavailable("Check the worker CPU and memory limits."))?,
    };
    let register = caps
        .register(scope, snapshot)
        .map_err(|_| Failure::Denied)?;
    let tls = Tls::from_env()
        .map_err(|_| Failure::Unavailable("Check access to the worker TLS files."))?;
    ci_01_transport::worker(&uri, tls, register)
        .await
        .map_err(Failure::runner)?;
    Ok(json!({"role":"worker","workerId":worker_id}))
}

async fn run() -> Result<Option<Value>> {
    let args = env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|_| Failure::invalid("Use UTF-8 arguments."))
        })
        .collect::<Result<Vec<_>>>()?;
    let Some((op, targets)) = args.split_first() else {
        return Err(Failure::invalid("Choose a command with yeti ci help."));
    };
    match op.as_str() {
        "help" | "--help" | "schema" if targets.is_empty() => {
            return Ok(Some(discovery(op == "schema")));
        }
        "cache" if targets.is_empty() => return cache().await,
        "worker" if targets.is_empty() => {}
        "orchestrate" => {
            let mut seen = BTreeSet::new();
            if !targets
                .iter()
                .all(|id| valid_task_id(id) && seen.insert(id))
            {
                return Err(Failure::invalid("Use unique Task IDs. See yeti ci schema."));
            }
        }
        _ => {
            return Err(Failure::invalid(
                "Check the command and arguments with yeti ci help.",
            ));
        }
    }
    reject(&["YETI_CI_CACHE_DIR"])?;
    let root = env::current_dir().map_err(|_| Failure::invalid("Start in a ready view."))?;
    let task = task_03_graph::config(&root)
        .map_err(|err| Failure::Invalid(format!("Check .yeti/task.json: {err}")))?;
    let path = root.join(".yeti/ci.json");
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(Failure::invalid(
            "Use a regular .yeti/ci.json at the view root.",
        ));
    }
    let bytes =
        fs::read(path).map_err(|_| Failure::invalid("Check read access to .yeti/ci.json."))?;
    let ci = CiConfig::parse(&bytes)
        .map_err(|err| Failure::Invalid(format!("Check .yeti/ci.json: {err}")))?;
    let scope = Scope {
        repo: setting("YETI_CI_REPO")?,
        project: task.project.clone(),
    };
    scope.validate().map_err(|_| {
        Failure::invalid(
            "Use a registered repository name for YETI_CI_REPO and a valid Task project.",
        )
    })?;
    if op == "worker" {
        return worker(&root, scope, &task).await.map(Some);
    }
    reject(&["YETI_CI_WORKER_ID", "YETI_CI_ORCHESTRATOR"])?;
    let listener = env::var_os("YETI_CI_LISTEN").is_some();
    let remote = ci.cache != CacheMode::Off && task.cache_enabled();
    if remote {
        endpoint("YETI_CI_CACHE")?;
    }
    if listener || remote {
        network(Some(&root), listener)?;
    } else {
        reject(&["YETI_CI_ALLOWLIST"])?;
    }
    let state = state(&root, &scope)?;
    let summary = ci_01_orchestrator::orchestrate(&root, &state, scope, ci, targets)
        .await
        .map_err(Failure::runner)?;
    if summary["state"] == "failed" {
        return Err(Failure::Failed(summary));
    }
    let published = summary["runId"]
        .as_str()
        .filter(|id| valid_name(id))
        .map(|id| state.join("results").join(id));
    if summary["version"] != 1
        || summary["state"] != "succeeded"
        || summary.get("error") != Some(&Value::Null)
        || !published.is_some_and(|dir| dir.to_str() == summary["output"].as_str() && dir.is_dir())
    {
        return Err(Failure::Unavailable(
            "Incomplete run summary. Inspect CI state before starting another run.",
        ));
    }
    Ok(Some(summary))
}

fn main() -> ExitCode {
    let result = Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|_| Failure::Unavailable("Check the runner thread and file limits."))
        .and_then(|runtime| {
            let result = runtime.block_on(run());
            runtime.shutdown_timeout(Duration::from_secs(10));
            result
        });
    let (reply, status) = match result {
        Ok(Some(data)) => (json!({"version":1,"ok":true,"data":data}), 0),
        Ok(None) => return ExitCode::SUCCESS,
        Err(error) => error.reply(),
    };
    if writeln!(io::stdout().lock(), "{reply}").is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::from(status)
}

#[test]
fn ci_01_worker_diagnostic_hides_context() {
    let error = ci_01_worker::View::create(
        &Default::default(),
        &Default::default(),
        &Default::default(),
    )
    .err()
    .unwrap()
    .context("runner-private");
    let (reply, exit) = Failure::runner(error).reply();
    assert_eq!(exit, 3);
    assert!(reply["message"].as_str().unwrap().contains("ci_run_key"));
    assert!(!reply.to_string().contains("runner-private"));
    let untrusted = Status::unavailable("ci_run_key: runner-private");
    let (reply, _) = Failure::runner(untrusted.into()).reply();
    assert!(!reply.to_string().contains("ci_run_key"));
    assert!(!reply.to_string().contains("runner-private"));
}
