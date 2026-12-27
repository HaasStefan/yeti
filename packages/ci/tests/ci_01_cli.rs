use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::Command;

use serde_json::{Value, json};
use tempfile::TempDir;

struct Runner {
    dir: TempDir,
    root: PathBuf,
}

impl Runner {
    fn new() -> Self {
        let dir = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
        let root = dir.path().join("view");
        fs::create_dir_all(root.join(".yeti")).unwrap();
        fs::write(
            root.join(".yeti/task.json"),
            r#"{"version":1,"project":"web"}"#,
        )
        .unwrap();
        fs::write(
            root.join(".yeti/ci.json"),
            r#"{"version":1,"reserveCpu":1,"reserveMemoryMiB":512}"#,
        )
        .unwrap();
        fs::write(root.join(".yeti/tasks.ts"), "import {writeFileSync} from 'node:fs'; writeFileSync('executed',''); throw Error('runner-private')").unwrap();
        Self { dir, root }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_yeti-ci"));
        cmd.current_dir(&self.root)
            .env_clear()
            .env("YETI_CI_REPO", "demo")
            .env("YETI_CI_KEY", self.dir.path().join("runner-private.pem"));
        cmd
    }

    fn invoke(&self, cmd: &mut Command, args: &[&str], status: i32) -> Value {
        let output = cmd.args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(status), "{args:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.stdout, format!("{reply}\n").as_bytes());
        assert_eq!(reply["version"], 1);
        assert_eq!(reply["ok"], status == 0);
        assert!(!reply.to_string().contains("runner-private"));
        if status != 0 {
            assert!(reply.get("data").is_none());
            assert!(reply["message"].is_string());
            assert!(reply["retry"].is_string());
            assert!(reply["action"].is_string());
        }
        assert!(!self.root.join("executed").exists());
        reply
    }
}

#[test]
fn ci_01_cli_offline_discovery() {
    let runner = Runner::new();
    let read = |op: &str| {
        runner.invoke(
            runner
                .command()
                .current_dir(runner.dir.path())
                .env("PATH", ""),
            &[op],
            0,
        )
    };
    let help = read("help");
    assert_eq!(help, read("--help"));
    let schema = read("schema");
    assert_eq!(schema, read("schema"));
    let published: Value = serde_json::from_str(include_str!(
        "../../../docs/public/schemas/ci-v1.schema.json"
    ))
    .unwrap();
    assert_eq!(schema["data"]["config"], published);
    for op in ["orchestrate", "worker", "cache", "help", "schema"] {
        let entry = &schema["data"]["commands"][op];
        assert_eq!(entry["usage"], help["data"]["commands"][op]["usage"]);
        assert_eq!(entry["request"]["properties"]["op"]["const"], op);
        assert_eq!(entry["response"]["oneOf"].as_array().unwrap().len(), 2);
    }
}

#[test]
fn ci_01_cli_rejects_unknown_commands_and_options() {
    let runner = Runner::new();
    for args in [
        &[][..],
        &["help", "extra"],
        &["schema", "worker"],
        &["worker", "extra"],
        &["cache", "start"],
        &["orchestrate", "a", "a"],
        &["orchestrate", "--worker"],
        &["orchestrate", "a; touch executed"],
    ] {
        let reply = runner.invoke(&mut runner.command(), args, 2);
        assert_eq!(reply["error"], "invalid");
        assert_eq!(reply["action"], "correct_input");
    }
}

#[test]
fn ci_01_cli_requires_regular_settings_before_network() {
    let runner = Runner::new();
    let config = runner.root.join(".yeti/ci.json");
    for (field, value) in [
        ("version", json!(2)),
        ("reserveCpu", json!(0)),
        ("repeatable", json!(["a", "a"])),
        ("cache", json!("remote")),
    ] {
        let mut settings = json!({"version":1,"reserveCpu":1,"reserveMemoryMiB":512});
        settings[field] = value;
        fs::write(&config, settings.to_string()).unwrap();
        for role in ["worker", "orchestrate"] {
            let reply = runner.invoke(&mut runner.command(), &[role], 2);
            assert!(
                reply["message"].as_str().unwrap().contains(field),
                "{reply}"
            );
        }
    }
    let backup = runner.dir.path().join("ci.json");
    fs::rename(&config, &backup).unwrap();
    symlink(backup, config).unwrap();
    let error = runner.invoke(&mut runner.command(), &["orchestrate"], 2);
    assert!(error["message"].as_str().unwrap().contains("regular"));
}

#[test]
fn ci_01_cli_scope_role_and_endpoints() {
    let runner = Runner::new();
    for (op, key, value) in [
        ("orchestrate", "YETI_CI_REPO", "../demo"),
        ("orchestrate", "YETI_CI_LISTEN", "runner-private:1234"),
        ("orchestrate", "YETI_CI_HOME", "relative"),
        ("worker", "YETI_CI_WORKER_ID", "local"),
        ("worker", "YETI_CI_WORKER_ID", "../worker"),
        ("worker", "YETI_CI_LISTEN", "127.0.0.1:8000"),
        ("worker", "YETI_CI_ORCHESTRATOR", "http://localhost:8000"),
        (
            "worker",
            "YETI_CI_ORCHESTRATOR",
            "https://runner-private@localhost:8000",
        ),
        (
            "worker",
            "YETI_CI_ORCHESTRATOR",
            "https://localhost:8000/path",
        ),
        ("cache", "YETI_CI_CACHE_DIR", "relative"),
        ("cache", "YETI_CI_WORKER_ID", "other"),
    ] {
        let mut command = runner.command();
        match op {
            "worker" => {
                command.env("YETI_CI_WORKER_ID", "alpha");
            }
            "cache" => {
                command.env_remove("YETI_CI_REPO");
            }
            _ => {}
        }
        let reply = runner.invoke(command.env(key, value), &[op], 2);
        assert!(reply["message"].as_str().unwrap().contains(key), "{reply}");
    }
    fs::write(
        runner.root.join(".yeti/task.json"),
        r#"{"version":1,"project":"../demo"}"#,
    )
    .unwrap();
    let error = runner.invoke(&mut runner.command(), &["worker"], 2);
    assert!(error["message"].as_str().unwrap().contains("project"));
}

#[test]
fn ci_01_cli_no_checkout_credentials_or_state() {
    let runner = Runner::new();
    let inside = runner.root.join("runner-private");
    let link = runner.dir.path().join("outside");
    symlink(&runner.root, &link).unwrap();
    for home in [inside.clone(), link.join("state")] {
        let error = runner.invoke(
            runner.command().env("YETI_CI_HOME", home),
            &["orchestrate"],
            2,
        );
        assert!(error["message"].as_str().unwrap().contains("YETI_CI_HOME"));
    }
    assert!(!inside.exists() && !runner.root.join("state").exists());
    fs::write(&inside, "runner-private").unwrap();
    fs::write(
        runner.root.join(".yeti/ci.json"),
        r#"{"version":1,"reserveCpu":1,"reserveMemoryMiB":512,"cache":"sync"}"#,
    )
    .unwrap();
    let error = runner.invoke(
        runner
            .command()
            .env("YETI_CI_CACHE", "https://localhost:8000")
            .env("YETI_CI_CA", link.join("runner-private")),
        &["orchestrate"],
        2,
    );
    assert!(error["message"].as_str().unwrap().contains("YETI_CI_CA"));
}

#[test]
fn ci_01_cli_local_mode_needs_a_guest_not_tls() {
    let runner = Runner::new();
    let home = runner.dir.path().join("state");
    let reply = runner.invoke(
        runner.command().env("YETI_CI_HOME", &home),
        &["orchestrate", "web:test"],
        4,
    );
    assert_eq!(reply["error"], "denied");
    assert!(!home.exists());
}
