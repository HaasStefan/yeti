#![cfg(unix)]

use serde_json::{Value, json};
use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{self, Command};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

struct Socket(PathBuf);

impl Socket {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = format!(
            ".cli-01-{}-{}",
            process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        fs::create_dir(&dir).unwrap();
        Self(PathBuf::from(dir).join("daemon.sock"))
    }

    fn stdout(&self, args: &[impl AsRef<OsStr>], status: i32) -> Vec<u8> {
        let output = Command::new(env!("CARGO_BIN_EXE_yeti"))
            .env("YETI_SOCKET", &self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert!(output.stdout.ends_with(b"\n"));
        assert_eq!(
            std::str::from_utf8(&output.stdout).unwrap().lines().count(),
            1
        );
        output.stdout
    }

    fn run(&self, args: &[impl AsRef<OsStr>], status: i32) -> Value {
        serde_json::from_slice(&self.stdout(args, status)).unwrap()
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        if self.0.exists() {
            fs::remove_file(&self.0).unwrap();
        }
        fs::remove_dir(self.0.parent().unwrap()).unwrap();
    }
}

fn exchange(args: &[&str], request: Value, reply: String, status: i32) -> Value {
    let socket = Socket::new();
    let listener = UnixListener::bind(&socket.0).unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        assert!(line.ends_with('\n'));
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), request);
        stream.write_all(reply.as_bytes()).unwrap();
    });
    let output = socket.run(args, status);
    server.join().unwrap();
    output
}

#[test]
fn cli_01_sends_each_command_and_prints_success() {
    let record = json!({
        "name":"fix","repo":"demo","commit":"a".repeat(40),"state":"ready","path":"/work/fix"
    });
    for (args, request, data) in [
        (
            &["create", "demo", "topic/fix", "fix"][..],
            json!({"version":1,"op":"create","repo":"demo","revision":"topic/fix","name":"fix"}),
            record.clone(),
        ),
        (&["list"], json!({"version":1,"op":"list"}), json!([])),
        (
            &["inspect", "fix"],
            json!({"version":1,"op":"inspect","name":"fix"}),
            record,
        ),
        (
            &["remove", "fix"],
            json!({"version":1,"op":"remove","name":"fix","retain":false}),
            json!({"name":"fix","retained_path":null}),
        ),
        (
            &["remove", "fix", "--retain"],
            json!({"version":1,"op":"remove","name":"fix","retain":true}),
            json!({"name":"fix","retained_path":"/var/lib/yeti/saved/1000/fix-1"}),
        ),
    ] {
        let reply = json!({"ok":true,"data":data});
        assert_eq!(exchange(args, request, format!("{reply}\n"), 0), reply);
    }
}

#[test]
fn cli_01_preserves_daemon_errors_and_exit_status() {
    let schema = Socket::new().run(&["schema"], 0);
    for (error, status) in [
        ("failed", 1),
        ("invalid", 2),
        ("unavailable", 3),
        ("not_found", 4),
        ("denied", 4),
        ("conflict", 5),
        ("busy", 5),
        ("needs_retention", 6),
    ] {
        let reply = json!({"ok":false,"error":error,"message":"Check the workspace."});
        let request = json!({"version":1,"op":"remove","name":"fix","retain":false});
        assert_eq!(
            exchange(&["remove", "fix"], request, format!("{reply}\n"), status),
            reply
        );
        let recovery = &schema["data"]["errors"][error];
        assert_eq!(recovery["exit"], status);
        assert!(!recovery["action"].as_str().unwrap().is_empty());
        assert!(matches!(
            recovery["retry"].as_str().unwrap(),
            "never" | "after_inspection" | "after_release" | "after_repair"
        ));
    }
}

#[test]
fn cli_01_rejects_bad_arguments_before_connection() {
    let socket = Socket::new();
    let listener = UnixListener::bind(&socket.0).unwrap();
    listener.set_nonblocking(true).unwrap();
    for args in [
        &[][..],
        &["unknown"],
        &["list", "x"],
        &["inspect"],
        &["inspect", "../x"],
        &["create", "demo", "--help", "fix"],
        &["create", "/repo", "main", "fix"],
        &["remove", "fix", "--force"],
        &["remove", "fix", "--retain", "--retain"],
    ] {
        let reply = socket.run(args, 2);
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["error"], "invalid");
    }
    let args = [OsStr::new("inspect"), OsStr::from_bytes(b"\xff")];
    assert_eq!(socket.run(&args, 2)["error"], "invalid");
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

#[test]
fn cli_01_reports_missing_service_lost_reply_and_malformed_reply() {
    assert_eq!(Socket::new().run(&["list"], 3)["error"], "unavailable");
    for line in [
        "",
        "{\"ok\":true",
        "{\"ok\":true,\"data\":[]}",
        "not JSON\n",
        "{\"ok\":true,\"data\":[],\"owner\":0}\n",
        "{\"ok\":true,\"data\":{\"name\":\"x\",\"retained_path\":null}}\n",
    ] {
        let reply = exchange(&["list"], json!({"version":1,"op":"list"}), line.into(), 3);
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["error"], "unavailable");
    }
}

#[test]
fn ax_01_offline_discovery() {
    let socket = Socket::new();
    let listener = UnixListener::bind(&socket.0).unwrap();
    listener.set_nonblocking(true).unwrap();
    let missing = Socket::new();
    let schema = socket.stdout(&["schema"], 0);
    assert_eq!(schema, missing.stdout(&["schema"], 0));
    let help = socket.stdout(&["--help"], 0);
    assert_eq!(help, missing.stdout(&["help"], 0));
    let help: Value = serde_json::from_slice(&help).unwrap();
    let schema: Value = serde_json::from_slice(&schema).unwrap();
    assert_eq!(help["ok"], true);
    assert_eq!(schema["ok"], true);
    let catalog = &schema["data"];
    assert_eq!(catalog["version"], 1);
    assert_eq!(catalog["commands"].as_object().unwrap().len(), 4);
    for op in ["create", "inspect", "list", "remove"] {
        let command = &catalog["commands"][op];
        let scoped = socket.run(&["schema", op], 0);
        assert_eq!(scoped["data"]["commands"], json!({(op):command}));
        assert_eq!(scoped["data"]["errors"], catalog["errors"]);
        assert_eq!(command["mutates"], matches!(op, "create" | "remove"));
        assert_eq!(command["usage"], help["data"]["commands"][op]["usage"]);
        assert_eq!(command["example"], help["data"]["commands"][op]["example"]);
        let example = command["example"].as_str().unwrap();
        let args: Vec<_> = example.strip_prefix("yeti ").unwrap().split(' ').collect();
        assert_eq!(args[0], op);
        let reply = missing.run(&args, 3);
        assert_eq!(reply["error"], "unavailable");
        assert!(!reply["message"].as_str().unwrap().contains(".cli-01-"));
    }
    assert_eq!(
        catalog["errors"]["unavailable"]["retry"],
        "after_inspection"
    );
    assert_eq!(
        catalog["errors"]["needs_retention"]["action"],
        "keep_or_retain"
    );
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

#[test]
fn ax_01_invalid_discovery_is_local() {
    let socket = Socket::new();
    for args in [
        &["schema", "unknown"][..],
        &["schema", "inspect", "fix"],
        &["help", "create"],
        &["--help", "--retain"],
    ] {
        let reply = socket.run(args, 2);
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["error"], "invalid");
        assert!(reply["message"].as_str().unwrap().contains("yeti help"));
    }
}

#[test]
fn task_01_guest_dispatch_ignores_path() {
    guest_dispatch("task", &["run", "web:test", "--warn-missing"]);
}

#[test]
fn ci_01_guest_dispatch_ignores_path() {
    guest_dispatch("ci", &["orchestrate", "web:test"]);
}

fn guest_dispatch(command: &str, args: &[&str]) {
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::Path;

    fn write_script(path: &Path, script: &str) {
        let status = Command::new("/bin/sh")
            .args(["-c", r#"printf '%s' "$1" > "$2""#, "sh", script])
            .arg(path)
            .status()
            .unwrap();
        assert!(status.success());
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let help = Socket::new().run(&["help"], 0);
    assert_eq!(
        help["data"][format!("{command}_schema")],
        format!("yeti {command} schema")
    );
    assert_eq!(
        help["data"]["commands"][command]["example"],
        format!("yeti {command} help")
    );
    let binary = Path::new(env!("CARGO_BIN_EXE_yeti"));
    let dir = tempfile::tempdir_in(binary.parent().unwrap()).unwrap();
    let client = dir.path().join("yeti");
    let sibling = dir.path().join(format!("yeti-{command}"));
    let checkout = dir.path().join("repo");
    let decoy = checkout.join(format!("yeti-{command}"));
    fs::hard_link(binary, &client).unwrap();
    fs::create_dir(&checkout).unwrap();
    write_script(&decoy, "#!/bin/sh\nexit 33\n");
    let invoke = || {
        Command::new(&client)
            .env("PATH", &checkout)
            .current_dir(&checkout)
            .arg(command)
            .args(args)
            .output()
            .unwrap()
    };
    for linked in [false, true] {
        if linked {
            symlink(&decoy, &sibling).unwrap();
        }
        let result = invoke();
        assert_eq!(result.status.code(), Some(3));
        assert!(result.stderr.is_empty());
        let reply: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(reply["error"], "unavailable");
        assert_eq!(reply["action"], "check_guest_installation");
    }
    #[cfg(target_os = "linux")]
    {
        fs::remove_file(&sibling).unwrap();
        write_script(&sibling, "#!/bin/sh\nprintf '%s\\n' \"$@\"\nexit 5\n");
        let result = invoke();
        assert_eq!(result.status.code(), Some(5));
        assert_eq!(result.stdout, format!("{}\n", args.join("\n")).as_bytes());
        assert!(result.stderr.is_empty());
    }
}
