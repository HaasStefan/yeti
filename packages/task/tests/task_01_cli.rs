use std::fs::{self, File};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use fs2::FileExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use yeti_task::model::{Attempt, Event, Run};
use yeti_task::task_05_history::Store;

struct Fixture {
    dir: TempDir,
    repo: PathBuf,
    home: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
        let home = dir.path().join("state");
        let repo = checkout(dir.path(), "work", "web");
        Self { dir, repo, home }
    }

    fn cli(&self) -> Command {
        let mut cli = Command::new(env!("CARGO_BIN_EXE_yeti-task"));
        cli.current_dir(self.repo.join("nested"))
            .env("YETI_TASK_HOME", &self.home);
        cli
    }

    fn run(&self, args: &[&str], status: i32) -> Value {
        invoke(&mut self.cli(), args, status)
    }
}

fn checkout(root: &Path, name: &str, project: &str) -> PathBuf {
    let repo = root.join(name);
    fs::create_dir_all(repo.join(".yeti")).unwrap();
    fs::create_dir(repo.join("nested")).unwrap();
    fs::write(
        repo.join(".yeti/task.json"),
        json!({"version":1, "project":project}).to_string(),
    )
    .unwrap();
    repo
}

fn invoke(cli: &mut Command, args: &[&str], status: i32) -> Value {
    let out = cli.args(args).output().unwrap();
    assert_eq!(out.status.code(), Some(status), "{args:?}: {out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.stdout, format!("{reply}\n").as_bytes());
    assert_eq!(reply["version"], 1);
    assert_eq!(reply["ok"], status == 0);
    assert!(!reply.to_string().contains("secret-value"));
    reply
}

#[test]
fn task_01_cli_offline_discovery() {
    let fx = Fixture::new();
    let offline =
        |args: &[&str]| invoke(fx.cli().current_dir(fx.dir.path()).env("PATH", ""), args, 0);
    let schema = offline(&["schema"]);
    assert_eq!(schema, offline(&["schema"]));
    let help = offline(&["help"]);
    assert_eq!(help, offline(&["--help"]));
    let catalog = &schema["data"];
    let published: Value = serde_json::from_str(include_str!(
        "../../../docs/public/schemas/task-cli-v1.schema.json"
    ))
    .unwrap();
    assert_eq!(catalog["api"], published);
    for (op, entry) in help["data"]["commands"].as_object().unwrap() {
        let command = &catalog["commands"][op];
        assert_eq!(command["usage"], entry["usage"]);
        assert_eq!(command["request"]["properties"]["op"]["const"], *op);
        assert_eq!(
            command["response"]["oneOf"][1],
            published["$defs"]["failure"]
        );
    }
    for args in [
        &["run", "--warn-missing", "--warn-missing"][..],
        &["run", "--unknown"],
        &["run", "a", "a"],
        &["graph", "extra"],
        &["history", "--limit", "0"],
        &["inspect", "run", "--after", "-1"],
        &["logs"],
        &["serve", "--port", "65536"],
        &["cache", "clear", "all"],
    ] {
        let reply = fx.run(args, 2);
        assert_eq!(reply["error"], "invalid");
        assert_eq!(reply["action"], catalog["errors"]["invalid"]["action"]);
    }
    assert!(!fx.home.exists());
}

#[test]
fn task_01_cli_graph_and_targets() {
    let fx = Fixture::new();
    let path = fx.repo.join(".yeti/tasks.ts");
    fs::write(&path, r#"export default {version:1,tasks:[{id:"web:test",name:"Test",command:["echo","secret-value"],env:{KEY:"secret-value"}}]}"#).unwrap();
    let graph = fx.run(&["graph"], 0);
    assert_eq!(graph["data"]["tasks"][0]["id"], "web:test");
    let failure = fx.run(
        &["run", "unknown", "--warn-missing", "--warn-double-write"],
        2,
    );
    assert!(failure["message"].as_str().unwrap().contains("unknown"));
    fs::write(path, "throw Error('secret-value')").unwrap();
    assert_eq!(fx.run(&["graph"], 2)["error"], "invalid");
    assert!(!fx.home.exists());
}

#[test]
fn task_01_cli_failure_keeps_run_id_and_redacts_payloads() {
    let fx = Fixture::new();
    fs::write(
        fx.repo.join(".yeti/tasks.ts"),
        r#"export default {version:1,tasks:[{
            id:"checkout:native", name:"Build", command:["./must-not-run","secret-value"],
            env:{UV_USE_IO_URING:"0",TOKEN:"secret-value",FLAG:"1",PRIVATE_TEXT:"requires"}
        },{
            id:"release", name:"Release", command:["./must-not-run"],
            env:{PRIVATE_DETAIL:"release attempt 1: capture task inputs: TASK-04"}
        }]}"#,
    )
    .unwrap();
    let failure = fx.run(&["run"], 1);
    let history = fx.run(&["history"], 0);
    let id = history["data"]["runs"][0]["id"].as_str().unwrap();
    let message = failure["message"].as_str().unwrap();
    assert!(
        message.starts_with(&format!("run {id} failed:")),
        "{message}"
    );
    assert_eq!(message.matches("TASK-04").count(), 2, "{message}");
    assert!(!message.contains("release attempt 1"), "{message}");
    assert!(message.contains("attempt 1:"), "{message}");
    assert!(!message.contains("requires"), "{message}");
    assert!(
        message.contains(&format!("`yeti task logs {id}`")),
        "{message}"
    );
    assert!(!message.contains("./must-not-run"));
    let logs = fx.run(&["logs", id], 0);
    assert_eq!(logs["data"]["logs"][0]["runId"], id);
    let store = Store::open(&fx.home.join("web")).unwrap();
    seed(&store, "saved", "web");
    let logs = fx.run(&["logs", "saved"], 0);
    assert_eq!(logs["data"]["logs"][0]["stderr"], "[redacted] [redacted]");
}

#[test]
fn task_01_cli_run_lock_and_recovery() {
    let fx = Fixture::new();
    fs::write(
        fx.repo.join(".yeti/tasks.ts"),
        "export default {version:1,tasks:[]}",
    )
    .unwrap();
    let run = fx.run(&["run", "--warn-double-write", "--warn-missing"], 0);
    assert_eq!(run["data"]["state"], "succeeded");
    let state = fx.home.join("web");
    let lock = File::open(state.join("run.lock")).unwrap();
    lock.try_lock_exclusive().unwrap();
    assert_eq!(fx.run(&["run"], 5)["error"], "busy");
    let store = Store::open(&state).unwrap();
    store
        .begin(
            &serde_json::from_value(json!({
                "id":"active", "project":"web", "revision":"main", "startedMs":1,
                "state":"running", "graph":{"version":1, "tasks":[]}
            }))
            .unwrap(),
        )
        .unwrap();
    let inspect = || fx.run(&["inspect", "active"], 0)["data"]["run"]["state"].clone();
    assert_eq!(inspect(), "running");
    drop(lock);
    assert_eq!(inspect(), "interrupted");
}

#[test]
fn task_01_cli_private_state() {
    let fx = Fixture::new();
    let link = fx.dir.path().join("alias");
    symlink(&fx.repo, &link).unwrap();
    for path in [
        PathBuf::from("relative"),
        fx.repo.join("bad"),
        fx.repo.join("../bad"),
        link.join("bad"),
    ] {
        let reply = invoke(fx.cli().env("YETI_TASK_HOME", path), &["history"], 2);
        assert_eq!(reply["error"], "invalid");
    }
    assert!(!fx.repo.join("bad").exists());
    let cli = |key: &str| {
        invoke(
            fx.cli()
                .env_remove("YETI_TASK_HOME")
                .env_remove("XDG_STATE_HOME")
                .env(key, &fx.home),
            &["history"],
            0,
        )
    };
    for (key, dir) in [
        ("XDG_STATE_HOME", "yeti/tasks/web"),
        ("HOME", ".local/state/yeti/tasks/web"),
    ] {
        assert_eq!(cli(key)["data"]["runs"], json!([]));
        let mode = fx.home.join(dir).metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
    symlink(&fx.repo, fx.home.join("web")).unwrap();
    assert_eq!(fx.run(&["cache", "clear"], 2)["error"], "invalid");
    assert!(!fx.repo.join("run.lock").exists());
}

#[test]
fn task_01_cli_nearest_config() {
    let fx = Fixture::new();
    let nested = fx.repo.join("nested/.yeti");
    fs::create_dir(&nested).unwrap();
    let path = nested.join("task.json");
    fs::write(&path, r#"{"version":2,"project":"nested"}"#).unwrap();
    assert!(
        fx.run(&["history"], 2)["message"]
            .as_str()
            .unwrap()
            .contains("version")
    );
    fs::remove_file(&path).unwrap();
    symlink(fx.repo.join(".yeti/task.json"), &path).unwrap();
    assert_eq!(fx.run(&["history"], 2)["error"], "invalid");
    assert!(!fx.home.exists());
    fs::remove_file(&path).unwrap();
    fs::write(&path, r#"{"version":1,"project":"nested"}"#).unwrap();
    fx.run(&["history"], 0);
    assert!(fx.home.join("nested").is_dir());
    assert!(!fx.home.join("web").exists());
}

fn seed(store: &Store, id: &str, project: &str) {
    let run: Run = serde_json::from_value(json!({
        "id":id,"state":"running","project":project,"revision":"HEAD","startedMs":1,
        "graph":{"version":1,"tasks":[{"id":"web:test","name":"Test","command":["echo"],"env":{"TOKEN":"secret-value","UV_USE_IO_URING":"0"}}]}
    })).unwrap();
    store.begin(&run).unwrap();
    for attempt in [1, 2] {
        store
            .record(&Attempt {
                run_id: id.into(),
                task_id: "web:test".into(),
                attempt,
                state: "succeeded".into(),
                start_ms: 0,
                end_ms: Some(1),
                cpu_ms: 1,
                peak_kib: 2,
                cache: "miss".into(),
                reason: None,
                exit_code: Some(0),
                stdout: format!("attempt {attempt}"),
                stderr: "secret-value 0".into(),
            })
            .unwrap();
        store
            .event(&Event {
                sequence: 0,
                run_id: id.into(),
                task_id: Some("web:test".into()),
                attempt: Some(attempt),
                elapsed_ms: 1,
                kind: "finished".into(),
                data: json!({}),
            })
            .unwrap();
    }
    store.finish(id, "succeeded", 2).unwrap();
}

#[test]
fn task_01_cli_shared_history_and_clear() {
    let fx = Fixture::new();
    fs::write(
        fx.repo.join(".yeti/tasks.ts"),
        "throw Error('must not evaluate')",
    )
    .unwrap();
    fx.run(&["history"], 0);
    let state = fx.home.join("web");
    let store = Store::open(&state).unwrap();
    seed(&store, "first", "web");
    seed(&store, "second", "web");
    seed(&store, "foreign", "other");
    let other = checkout(fx.dir.path(), "other", "other");
    let peer = checkout(fx.dir.path(), "peer", "web");
    let reply = invoke(
        fx.cli().current_dir(peer).env("PATH", ""),
        &["history", "--limit", "1"],
        0,
    );
    assert_eq!(reply["data"]["nextBefore"], "second");
    let older = fx.run(&["history", "--before", "second"], 0);
    assert_eq!(older["data"]["runs"][0]["id"], "first");
    assert_eq!(older["data"]["nextBefore"], Value::Null);
    assert_eq!(
        invoke(fx.cli().current_dir(other), &["inspect", "first"], 4)["error"],
        "not_found"
    );
    for op in ["inspect", "logs"] {
        assert_eq!(fx.run(&[op, "foreign"], 4)["error"], "not_found");
    }
    let lock = File::open(state.join("run.lock")).unwrap();
    lock.try_lock_exclusive().unwrap();
    assert_eq!(fx.run(&["cache", "clear"], 5)["error"], "busy");
    let page = fx.run(&["inspect", "first", "--limit", "1"], 0);
    assert_eq!(page["data"]["nextAfter"], 1);
    drop(lock);
    fx.run(&["cache", "clear"], 0);
    let tail = fx.run(&["inspect", "first", "--after", "1"], 0);
    assert_eq!(tail["data"]["events"][0]["sequence"], 2);
    let logs = fx.run(&["logs", "first", "--limit", "1"], 0);
    assert_eq!(logs["data"]["nextAfter"], "web:test:1");
    let tail = fx.run(&["logs", "first", "--after", "web:test:1"], 0);
    assert_eq!(tail["data"]["logs"][0]["stdout"], "attempt 2");
    assert_eq!(tail["data"]["nextAfter"], Value::Null);
}
