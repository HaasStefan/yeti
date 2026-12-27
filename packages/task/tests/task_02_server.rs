use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{Value, from_value, json};
use tempfile::tempdir_in;
use yeti_task::model::{Access, Attempt, Event, Graph, Run, Task};
use yeti_task::task_05_cache::{Cache, observe};
use yeti_task::task_05_history::Store;

struct Dashboard {
    process: Child,
    host: String,
}

impl Drop for Dashboard {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Dashboard {
    fn command(root: &Path, workers: usize) -> Result<Command> {
        let checkout = root.join("repo");
        fs::create_dir_all(checkout.join(".yeti"))?;
        fs::write(
            checkout.join(".yeti/task.json"),
            r#"{"version":1,"project":"web"}"#,
        )?;
        let mut command = Command::new(env!("CARGO_BIN_EXE_yeti-task"));
        command
            .current_dir(checkout)
            .env("YETI_TASK_HOME", root.canonicalize()?.join("private"))
            .env("RAYON_NUM_THREADS", workers.to_string())
            .env_remove("YETI_DASHBOARD_SOCKET")
            .env_remove("YETI_DASHBOARD_HOST_PORT")
            .arg("serve")
            .stdout(Stdio::piped());
        Ok(command)
    }

    fn start(root: &Path, workers: usize) -> Result<Self> {
        Self::launch(&mut Self::command(root, workers)?)
    }

    fn launch(command: &mut Command) -> Result<Self> {
        let mut server = Self {
            process: command.spawn()?,
            host: String::new(),
        };
        let mut line = String::new();
        BufReader::new(server.process.stdout.take().unwrap()).read_line(&mut line)?;
        let frame: Value = serde_json::from_str(&line)?;
        anyhow::ensure!(frame["ok"] == true, "{line}");
        let url = frame["data"]["url"].as_str().unwrap();
        assert!(url.starts_with("http://127.0.0.1:") || url == "http://127.0.0.1/");
        server.host = url[7..url.len() - 1].into();
        Ok(server)
    }

    fn send(&self, path: &str, body: Option<Value>, host: &str, origin: &str) -> Result<TcpStream> {
        let mut stream = TcpStream::connect(&self.host)?;
        stream.set_read_timeout(Some(Duration::from_secs(60)))?;
        let method = if body.is_some() { "POST" } else { "GET" };
        let body = body.map(|v| v.to_string()).unwrap_or_default();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{origin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )?;
        Ok(stream)
    }

    fn api(&self, path: &str, body: Option<Value>, status: u16) -> Result<Value> {
        read(self.send(path, body, &self.host, &self.host)?, status)
    }

    fn graph(&self, request: Value) -> Result<Value> {
        self.api("/api/graph", Some(request), 200)
    }
}

fn read(mut socket: impl Read, status: u16) -> Result<Value> {
    let mut text = String::new();
    socket.read_to_string(&mut text)?;
    let (headers, body) = text.split_once("\r\n\r\n").unwrap();
    assert!(
        headers.starts_with(&format!("HTTP/1.1 {status} ")),
        "{headers} {body}"
    );
    assert!(
        !headers
            .to_lowercase()
            .contains("access-control-allow-origin")
    );
    assert!(!body.contains("secret_value"));
    let result: Value = serde_json::from_str(body)?;
    assert_eq!(result["ok"], status == 200);
    Ok(if status == 200 {
        result["data"].clone()
    } else {
        result["error"].clone()
    })
}

fn check_asset(mut stream: impl Read, mime: &str, expected: &[u8]) -> Result<()> {
    let mut response = Vec::new();
    stream.read_to_end(&mut response)?;
    let end = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let headers = std::str::from_utf8(&response[..end])?.to_lowercase();
    assert!(headers.starts_with("http/1.1 200 "));
    assert!(headers.contains(&format!("content-type: {mime}")));
    assert!(headers.contains("script-src 'self';"));
    assert!(headers.contains("font-src 'self';"));
    assert!(headers.contains("img-src 'self';"));
    assert!(headers.contains("cross-origin-resource-policy: same-origin"));
    assert_eq!(&response[end + 4..], expected);
    Ok(())
}

#[test]
fn task_02_offline_brand_assets() -> Result<()> {
    let dir = tempdir_in(".")?;
    let server = Dashboard::start(dir.path(), 1)?;
    for (path, mime, local) in [
        (
            "/cache.js",
            "text/javascript; charset=utf-8",
            "web/cache.js",
        ),
        (
            "/worktrees.js",
            "text/javascript; charset=utf-8",
            "web/worktrees.js",
        ),
        (
            "/worktrees.css",
            "text/css; charset=utf-8",
            "web/worktrees.css",
        ),
        (
            "/theme.js",
            "text/javascript; charset=utf-8",
            "web/theme.js",
        ),
        (
            "/favicon.svg",
            "image/svg+xml",
            "../../docs/public/favicon.svg",
        ),
        (
            "/brand/yeti-logo-snow.svg",
            "image/svg+xml",
            "../../docs/public/brand/yeti-logo-snow.svg",
        ),
        (
            "/brand/yeti-logo-ink.svg",
            "image/svg+xml",
            "../../docs/public/brand/yeti-logo-ink.svg",
        ),
        (
            "/fonts/host-grotesk.woff2",
            "font/woff2",
            "web/fonts/host-grotesk.woff2",
        ),
        (
            "/fonts/commit-mono.woff2",
            "font/woff2",
            "web/fonts/commit-mono.woff2",
        ),
        (
            "/fonts/host-grotesk-OFL.txt",
            "text/plain",
            "web/fonts/host-grotesk-OFL.txt",
        ),
        (
            "/fonts/commit-mono-OFL.txt",
            "text/plain",
            "web/fonts/commit-mono-OFL.txt",
        ),
    ] {
        let stream = server.send(path, None, &server.host, &server.host)?;
        check_asset(
            stream,
            mime,
            &fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(local))?,
        )?;
    }
    server.api("/fonts/SOURCES.txt", None, 404)?;
    read(
        server.send("/favicon.svg", None, &server.host, "foreign.test")?,
        403,
    )?;
    Ok(())
}

#[test]
fn task_02_private_guest_socket_and_host_origin() -> Result<()> {
    let dir = tempdir_in(".")?;
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700))?;
    let mut command = Dashboard::command(dir.path(), 1)?;
    let socket = dir.path().canonicalize()?.join("s");
    command.env("YETI_DASHBOARD_SOCKET", &socket);
    assert!(Dashboard::launch(&mut command).is_err());
    for (port, host) in [("80", "127.0.0.1"), ("17747", "127.0.0.1:17747")] {
        command.env("YETI_DASHBOARD_HOST_PORT", port);
        let server = Dashboard::launch(&mut command)?;
        assert_eq!(server.host, host);
        assert!(Dashboard::launch(&mut command).is_err());
        for (origin, status) in [("127.0.0.1:9999", 403), (host, 200)] {
            let mut stream = UnixStream::connect(&socket)?;
            stream.set_read_timeout(Some(Duration::from_secs(5)))?;
            write!(
                stream,
                "GET /api/runs HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{origin}\r\nConnection: close\r\n\r\n"
            )?;
            read(stream, status)?;
        }
        let mut stream = UnixStream::connect(&socket)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(
            stream,
            "GET /fonts/host-grotesk.woff2 HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}\r\nConnection: close\r\n\r\n"
        )?;
        check_asset(
            stream,
            "font/woff2",
            include_bytes!("../web/fonts/host-grotesk.woff2"),
        )?;
        drop(server);
        fs::remove_file(&socket)?;
    }
    Ok(())
}

fn run() -> Run {
    Run {
        id:"42".into(), project:"web".into(), state:"running".into(),
        revision:"main".into(), started_ms:1234, finished_ms:None,
        graph:from_value(json!({"version":1,"tasks":[
            {"id":"prepare","name":"Prepare","command":["setup"],"env":{"TOKEN":"secret_value"}},
            {"id":"compile","name":"Café","command":["make"],"deps":["prepare"],"kind":"build","package":"web","tags":["ci"],"labels":{"owner":"ui"}},
            {"id":"lint","name":"Lint","command":["lint"],"deps":["prepare","compile"]},
            {"id":"bundle","name":"Bundle","command":["bundle"],"deps":["compile","lint"]},
            {"id":"test","name":"Test","command":["test"],"deps":["bundle"]}
        ]})).unwrap(),
    }
}

fn event() -> Event {
    Event {
        run_id: "42".into(),
        sequence: 0,
        elapsed_ms: 9,
        task_id: Some("compile".into()),
        attempt: Some(1),
        kind: "sample".into(),
        data: json!({"cpuMs":2,"memoryKiB":24}),
    }
}

fn attempt() -> Attempt {
    from_value(json!({"runId":"42","taskId":"compile","attempt":1,"state":"running",
        "startMs":4,"cpuMs":2,"peakKiB":24,"cache":"miss","stdout":"abc🦀secret_value","stderr":""})).unwrap()
}

#[test]
fn task_08_cache_project_history_and_scope() -> Result<()> {
    let dir = tempdir_in(".")?;
    let server = Dashboard::start(dir.path(), 2)?;
    let state = dir.path().join("private/web");
    let empty = server.api("/api/cache", None, 200)?;
    assert!(empty["server"]["uptimeMs"].is_u64());
    assert!(empty["history"]["reuseRate"].is_null());
    assert_eq!(empty["inventory"]["entries"], json!([]));
    assert!(!fs::read_dir(&state)?.any(|entry| entry.unwrap().path().is_dir()));
    let store = Store::open(&state)?;
    for i in 0..=21 {
        let id = format!("run-{i:02}");
        let project = if i == 21 { "other" } else { "web" };
        store.begin(&Run {
            id: id.clone(),
            project: project.into(),
            started_ms: 1000 + i,
            ..run()
        })?;
        store.record(&Attempt {
            run_id: id.clone(),
            cache: match i {
                0 | 21 => "hit",
                1 => "miss",
                _ => "bypass",
            }
            .into(),
            state: "succeeded".into(),
            end_ms: Some(7),
            ..attempt()
        })?;
        store.finish(&id, "succeeded", 1100)?;
    }
    let stats = server.api("/api/cache", None, 200)?;
    let history = &stats["history"];
    assert_eq!(stats["project"], "web");
    assert_eq!(history["runCount"], 21);
    assert_eq!(history["hit"], 1);
    assert_eq!(history["miss"], 1);
    assert_eq!(history["bypass"], 19);
    assert_eq!(history["reuseRate"], 0.5);
    assert_eq!(history["trend"].as_array().unwrap().len(), 20);
    assert_eq!(history["trend"][0]["runId"], "run-01");
    assert_eq!(history["trend"][19]["runId"], "run-20");
    assert!(!stats.to_string().contains("run-21"));
    for invalid in [
        "project=other",
        "limit=0",
        "limit=101",
        "offset=-1",
        "limit=1&limit=2",
    ] {
        server.api(&format!("/api/cache?{invalid}"), None, 400)?;
    }
    let all = json!({"project":"web","all":true});
    fs::write(
        dir.path().join("repo/.yeti/task.json"),
        r#"{"version":1,"project":"other"}"#,
    )?;
    server.api("/api/cache", None, 403)?;
    server.api("/api/cache/preview", Some(all), 403)?;
    Ok(())
}

#[test]
fn task_08_cache_counts_decisions_not_retries() -> Result<()> {
    let dir = tempdir_in(".")?;
    let server = Dashboard::start(dir.path(), 1)?;
    let store = Store::open(&dir.path().join("private/web"))?;
    for (id, cache, attempts) in [
        ("a", "miss", 3),
        ("b", "hit", 1),
        ("c", "bypass", 2),
        ("d", "miss", 0),
    ] {
        store.begin(&Run {
            id: id.into(),
            ..run()
        })?;
        for number in 1..=attempts {
            store.record(&Attempt {
                run_id: id.into(),
                attempt: number,
                cache: cache.into(),
                start_ms: u64::from(number) * 5,
                end_ms: Some(u64::from(number) * 5 + 4),
                state: if number == attempts {
                    "succeeded"
                } else {
                    "failed"
                }
                .into(),
                ..attempt()
            })?;
        }
        store.finish(id, "succeeded", 1300)?;
    }
    let stats = server.api("/api/cache", None, 200)?;
    let history = &stats["history"];
    assert_eq!(history["miss"], 1);
    assert_eq!(history["hit"], 1);
    assert_eq!(history["bypass"], 1);
    assert_eq!(history["reuseRate"], 0.5);
    assert_eq!(
        history["trend"],
        json!([
            {"runId":"a","startedMs":1234,"hit":0,"miss":1,"bypass":0},
            {"runId":"b","startedMs":1234,"hit":1,"miss":0,"bypass":0},
            {"runId":"c","startedMs":1234,"hit":0,"miss":0,"bypass":1},
            {"runId":"d","startedMs":1234,"hit":0,"miss":0,"bypass":0}
        ])
    );
    Ok(())
}

#[test]
fn task_08_cache_preview_eviction_and_guardrails() -> Result<()> {
    use fs2::FileExt;

    let dir = tempdir_in(".")?;
    let server = Dashboard::start(dir.path(), 2)?;
    let state = dir.path().join("private/web");
    let root = dir.path().join("repo");
    let cache = Cache::open(&state, "web")?;
    for name in ["left", "right"] {
        fs::write(root.join(name), "shared")?;
        let write = observe(&root, name, Access::Write)?;
        cache.publish(vec![cache.stage(&root, name, name, &[write])?])?;
    }
    let page = server.api("/api/cache?limit=1", None, 200)?;
    let second = server.api("/api/cache?limit=1&offset=1", None, 200)?;
    let inventory = &page["inventory"];
    assert_eq!(inventory["entryCount"], 2);
    assert_eq!(inventory["artifactCount"], 1);
    assert_eq!(inventory["artifactBytes"], 6);
    assert_eq!(inventory["nextOffset"], 1);
    let id = &inventory["entries"][0]["id"];
    assert_ne!(id, &second["inventory"]["entries"][0]["id"]);
    let all = json!({"project":"web","all":true});
    let selected = json!({"project":"web","ids":[id]});
    let preview =
        |scope: &Value, status| server.api("/api/cache/preview", Some(scope.clone()), status);
    let evict = |scope: &Value, plan: &Value, status| {
        let mut reply = scope.clone();
        reply["token"] = plan["token"].clone();
        reply["confirm"] = json!(true);
        server.api("/api/cache/evict", Some(reply), status)
    };
    for invalid in [
        json!({"project":"web","ids":["../left"]}),
        json!({"project":"web","ids":[id,id]}),
        json!({"project":"web","ids":[id],"all":true}),
        json!({"project":"web","ids":null,"all":true}),
        json!({"project":"web","all":true,"path":"left"}),
        json!(["web", null, true]),
    ] {
        preview(&invalid, 400)?;
    }
    preview(&json!({"project":"other","all":true}), 403)?;
    let store = Store::open(&state)?;
    store.begin(&run())?;
    store.record(&attempt())?;
    let before = server.api("/api/runs/42", None, 200)?;
    assert_eq!(before["run"]["state"], "running");
    assert_eq!(
        server.api("/api/cache", None, 200)?["history"]["activeRunCount"],
        1
    );
    let old = preview(&all, 200)?;
    assert_eq!(server.api("/api/runs/42", None, 200)?, before);
    let plan = preview(&selected, 200)?;
    assert_eq!(plan["sharedBytes"], 6);
    assert_eq!(plan["reclaimableBytes"], 0);
    assert_eq!(evict(&all, &plan, 409)?, "stale_preview");
    let locked_plan = preview(&selected, 200)?;
    let lock = fs::File::open(state.join("run.lock"))?;
    lock.try_lock_exclusive()?;
    assert_eq!(preview(&selected, 409)?, "busy");
    assert_eq!(evict(&selected, &locked_plan, 409)?, "busy");
    drop(lock);
    let plan = preview(&selected, 200)?;
    let lease = cache.lookup(&root, "left")?.unwrap();
    assert_eq!(evict(&selected, &plan, 409)?, "busy");
    drop(lease);
    assert_eq!(evict(&selected, &plan, 409)?, "stale_preview");
    let plan = preview(&selected, 200)?;
    server.api(
        "/api/cache/evict",
        Some(json!({"project":"web","ids":[id],"token":plan["token"]})),
        400,
    )?;
    let removed = evict(&selected, &plan, 200)?;
    assert_eq!(removed["entries"], 1);
    assert_eq!(removed["reclaimedBytes"], 0);
    assert_eq!(evict(&selected, &plan, 409)?, "stale_preview");
    assert_eq!(evict(&all, &old, 409)?, "stale_preview");
    assert_eq!(evict(&all, &preview(&all, 200)?, 200)?["reclaimedBytes"], 6);
    assert_eq!(
        server.api("/api/cache", None, 200)?["inventory"]["entryCount"],
        0
    );
    assert_eq!(fs::read_to_string(root.join("left"))?, "shared");
    assert_eq!(server.api("/api/runs/42", None, 200)?, before);
    Ok(())
}

#[test]
fn wt_03_worktrees_guest_boundary_and_project_origin() -> Result<()> {
    let dir = tempdir_in(".")?;
    let server = Dashboard::start(dir.path(), 1)?;
    assert_eq!(server.api("/api/worktrees", None, 503)?, "unavailable");
    let create = json!({"repo":"demo","name":"work","revision":"main"});
    let remove = json!({"repo":"demo","name":"work","id":"id1","retain":true,"confirm":true});
    for (mime, body, status) in [
        ("text/plain", create.to_string(), 415),
        ("application/json", "{".to_owned(), 400),
        ("application/json", " ".repeat(65537), 413),
    ] {
        let mut stream = TcpStream::connect(&server.host)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(
            stream,
            "POST /api/worktrees/create HTTP/1.1\r\nHost: {0}\r\nOrigin: http://{0}\r\nContent-Type: {mime}\r\nContent-Length: {1}\r\nConnection: close\r\n\r\n{body}",
            server.host,
            body.len()
        )?;
        read(stream, status)?;
    }
    for (path, body) in [
        ("/api/worktrees/create", create.clone()),
        ("/api/worktrees/remove", remove.clone()),
        ("/api/cache/preview", json!({"project":"web","all":true})),
        (
            "/api/cache/evict",
            json!({"project":"web","all":true,"token":"a".repeat(64),"confirm":true}),
        ),
    ] {
        read(
            server.send(path, Some(body.clone()), &server.host, "foreign.test")?,
            403,
        )?;
        let mut stream = TcpStream::connect(&server.host)?;
        write!(
            stream,
            "POST {path} HTTP/1.1\r\nHost: {0}\r\nReferer: http://{0}/\r\nSec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\nContent-Length: {1}\r\nConnection: close\r\n\r\n{body}",
            server.host,
            body.to_string().len()
        )?;
        assert_eq!(read(stream, 403)?, "forbidden");
        server.api(path, None, 404)?;
    }
    server.api("/api/worktrees/create", Some(create.clone()), 503)?;
    server.api("/api/worktrees/remove", Some(remove.clone()), 503)?;
    for (body, field, value) in [
        (create.clone(), "name", json!("../outside")),
        (create.clone(), "revision", json!("/outside")),
        (create, "project", json!("other")),
        (remove.clone(), "id", json!("")),
        (remove.clone(), "force", json!(true)),
        (remove, "confirm", json!(false)),
    ] {
        let path = if body.get("id").is_some() {
            "/api/worktrees/remove"
        } else {
            "/api/worktrees/create"
        };
        let mut invalid = body;
        invalid[field] = value;
        server.api(path, Some(invalid), 400)?;
    }
    Ok(())
}

#[test]
fn task_02_project_history_events_and_logs() -> Result<()> {
    let dir = tempdir_in(".")?;
    let store = Store::open(&dir.path().join("private/web"))?;
    store.begin(&Run {
        id: "other".into(),
        project: "other".into(),
        ..run()
    })?;
    store.begin(&Run {
        id: "41".into(),
        ..run()
    })?;
    store.finish("41", "succeeded", 1300)?;
    store.begin(&run())?;
    store.record(&attempt())?;
    store.event(&event())?;
    let server = Dashboard::start(dir.path(), 4)?;
    read(
        server.send("/api/runs", None, "foreign.test", &server.host)?,
        403,
    )?;
    read(
        server.send("/api/runs", None, &server.host, "foreign.test")?,
        403,
    )?;
    let mut no_origin = TcpStream::connect(&server.host)?;
    write!(
        no_origin,
        "GET /api/runs HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        server.host
    )?;
    read(no_origin, 403)?;
    server.api("/api/runs/other", None, 404)?;
    server.api("/api/runs/other/events", None, 404)?;
    server.api("/api/runs/other/logs", None, 404)?;
    server.api("/api/graph",Some(json!({"requestId":"a","query":{"runId":"other","sequence":"latest","snapshotVersion":1}})),404)?;
    let first = server.api("/api/runs?limit=1", None, 200)?;
    assert_eq!(first["next"], "42");
    assert!(first["runs"][0].get("graph").is_none());
    let last = server.api("/api/runs?before=42", None, 200)?;
    assert_eq!(last["runs"].as_array().unwrap().len(), 1);
    assert_eq!(last["runs"][0]["id"], "41");
    assert_eq!(last["next"], Value::Null);
    let detail = server.api("/api/runs/42", None, 200)?;
    assert_eq!(detail["sequence"], 1);
    assert_eq!(detail["attempts"][0]["state"], "running");
    assert!(detail["attempts"][0].get("stdout").is_none());
    assert!(detail["run"].get("graph").is_none());
    let summary = server.api("/api/runs/42?attempts=0", None, 200)?;
    assert_eq!(summary["attempts"], json!([]));
    assert_eq!(summary["taskCount"], 5);
    let events = server.api("/api/runs/42/events?limit=1", None, 200)?;
    assert_eq!(events["next"], 1);
    store.event(&event())?;
    let more = server.api("/api/runs/42/events?after=1", None, 200)?;
    assert_eq!(more["events"][0]["sequence"], 2);
    let log = "/api/runs/42/logs?task=compile&attempt=1&stream=stdout";
    let start = server.api(&format!("{log}&limit=4"), None, 200)?;
    assert_eq!(start, json!({"text":"abc","next":3}));
    let end = server.api(&format!("{log}&offset=3"), None, 200)?;
    assert_eq!(end, json!({"text":"🦀[redacted]","next":null}));
    server.api(&format!("{log}&offset=4"), None, 400)?;
    server.api("/api/runs?limit=101", None, 400)?;
    Ok(())
}

#[test]
fn task_02_virtual_workers_across_filters_pages_and_retries() -> Result<()> {
    let dir = tempdir_in(".")?;
    let store = Store::open(&dir.path().join("private/web"))?;
    let ids = ["lint:d", "lint:c", "lint:b", "lint:a", "verify", "replay"];
    let tasks = ids.map(|id| {
        let kind = if id.starts_with("lint:") {
            "lint"
        } else {
            "test"
        };
        json!({"id":id,"kind":kind,"name":kind,"command":["true"]})
    });
    store.begin(&Run {
        graph: from_value(json!({"version":1,"tasks":tasks}))?,
        ..run()
    })?;
    let record = |task_id: &str, number, start_ms, end_ms, state: &str| {
        store.record(&Attempt {
            task_id: task_id.into(),
            attempt: number,
            start_ms,
            end_ms,
            state: state.into(),
            cache: if task_id == "replay" { "hit" } else { "miss" }.into(),
            stdout: String::new(),
            ..attempt()
        })
    };
    record("lint:d", 1, 0, Some(5), "succeeded")?;
    record("lint:c", 1, 0, Some(5), "failed")?;
    record("lint:b", 1, 0, Some(8), "succeeded")?;
    record("lint:a", 1, 0, None, "running")?;
    record("lint:c", 2, 5, Some(5), "failed")?;
    record("lint:c", 3, 5, Some(9), "succeeded")?;
    record("replay", 1, 5, Some(7), "succeeded")?;
    record("verify", 1, 8, Some(12), "succeeded")?;
    let server = Dashboard::start(dir.path(), 1)?;
    let detail = server.api("/api/runs/42", None, 200)?;
    let spans = detail["attempts"].as_array().unwrap();
    let lanes: Vec<_> = spans
        .iter()
        .map(|s| s["worker"].as_u64().unwrap())
        .collect();
    assert_eq!(lanes, [1, 2, 3, 3, 3, 4, 4, 2]);
    let mut query = json!({"runId":"42","snapshotVersion":1,"sequence":"latest"});
    let first = server.graph(json!({"requestId":"first","query":query,"limit":3}))?;
    assert_eq!(first["nodes"][0]["attempts"][0]["worker"], 1);
    assert_eq!(first["nodes"][1]["attempts"][0]["worker"], 2);
    assert_eq!(first["nodes"][2]["attempts"], json!(&spans[2..5]));
    query["filters"] = json!([{"field":"id","value":"verify"}]);
    let filtered = server.graph(json!({"requestId":"filtered","query":query}))?;
    assert_eq!(filtered["nodes"][0]["attempts"][0]["worker"], 2);
    record("lint:a", 1, 0, Some(8), "succeeded")?;
    store.event(&Event {
        task_id: Some("lint:a".into()),
        ..event()
    })?;
    let last = server.graph(json!({"requestId":"last","limit":3,
        "viewId":first["viewId"],"cursor":first["next"]}))?;
    assert_eq!(last["nodes"][0]["attempts"][0]["worker"], 4);
    assert_eq!(last["nodes"][1]["attempts"][0]["cache"], "hit");
    assert_eq!(last["nodes"][1]["attempts"][0]["worker"], 4);
    assert_eq!(last["nodes"][2], filtered["nodes"][0]);
    let delta = server.graph(json!({"requestId":"delta","query":query,
        "previousViewId":filtered["viewId"]}))?;
    let mut updated = filtered["nodes"].clone();
    updated[0]["attempts"][0]["worker"] = json!(1);
    assert_eq!(delta["nodes"], updated);
    Ok(())
}

#[test]
fn task_02_time_range_filtered_snapshot() -> Result<()> {
    let dir = tempdir_in(".")?;
    let store = Store::open(&dir.path().join("private/web"))?;
    let tasks: Vec<_> = (0..103)
        .map(|i| {
            let deps = match i {
                101 => vec!["t000", "t100"],
                102 => vec!["t101"],
                _ => vec![],
            };
            json!({"id":format!("t{i:03}"),"name":"Build","command":["make"],"deps":deps,
            "package":if i == 1 { "native" } else { "web" }})
        })
        .collect();
    store.begin(&Run {
        graph: from_value(json!({"version":1,"tasks":tasks}))?,
        ..run()
    })?;
    let record = |task_id: &str, number, start_ms, end_ms, state: &str| {
        store.record(&Attempt {
            task_id: task_id.into(),
            attempt: number,
            start_ms,
            end_ms,
            state: state.into(),
            cache: if task_id == "t101" { "hit" } else { "miss" }.into(),
            stdout: String::new(),
            ..attempt()
        })
    };
    record("t000", 1, 0, Some(10), "succeeded")?;
    record("t001", 1, 10, Some(30), "succeeded")?;
    record("t002", 1, 12, Some(12), "succeeded")?;
    record("t100", 1, 1, Some(3), "failed")?;
    record("t100", 2, 10, Some(15), "succeeded")?;
    record("t101", 1, 15, Some(18), "succeeded")?;
    record("t102", 1, 18, None, "running")?;
    let server = Dashboard::start(dir.path(), 2)?;
    let query = |start, end| {
        json!({
            "runId":"42","snapshotVersion":1,"sequence":"latest",
            "filters":[{"field":"package","value":"web"}],
            "timeRange":{"startMs":start,"endMs":end}
        })
    };
    let early = server.graph(json!({"requestId":"early","query":query(1,3)}))?;
    assert_eq!(early["nodes"][0]["id"], "t000");
    assert_eq!(early["nodes"][1]["id"], "t100");
    assert_eq!(early["nodes"][1]["attempts"].as_array().unwrap().len(), 2);
    let first = server.graph(json!({"requestId":"focus","query":query(10,20),"limit":1}))?;
    assert_eq!(first["nodes"][0], early["nodes"][1]);
    assert_eq!(first["nodes"][0]["attempts"][1]["worker"], 2);
    assert_eq!(first["edges"], json!([{"from":"t100","to":"t101"}]));
    let open = server.graph(json!({"requestId":"open","query":query(20,21)}))?;
    assert_eq!(open["nodes"][0]["id"], "t102");
    record("t102", 1, 18, Some(19), "succeeded")?;
    store.event(&Event {
        task_id: Some("t102".into()),
        elapsed_ms: 19,
        ..event()
    })?;
    let next = server.graph(
        json!({"requestId":"next","viewId":first["viewId"],"cursor":first["next"],"limit":1}),
    )?;
    assert_eq!(next["nodes"][0]["id"], "t101");
    assert_eq!(next["nodes"][0]["cache"], "hit");
    assert_eq!(next["edges"], json!([{"from":"t101","to":"t102"}]));
    let last =
        server.graph(json!({"requestId":"last","viewId":first["viewId"],"cursor":next["next"]}))?;
    assert_eq!(last["nodes"], open["nodes"]);
    assert_eq!(last["sequence"], 0);
    assert!(last["next"].is_null());
    let delta = server.graph(
        json!({"requestId":"delta","query":query(15,18),"previousViewId":first["viewId"]}),
    )?;
    assert_eq!(delta["removedNodes"], json!(["t100", "t102"]));
    assert_eq!(delta["removedEdges"].as_array().unwrap().len(), 2);
    assert_eq!(delta["nodes"], json!([]));
    let idle = server.graph(json!({"requestId":"idle","query":query(19,30)}))?;
    assert_eq!(idle["empty"], "no_matches");
    assert_eq!(idle["edges"], json!([]));
    let mut gap = query(3, 10);
    gap["filters"] = json!([{"field":"id","value":"t100"}]);
    assert_eq!(
        server.graph(json!({"requestId":"gap","query":gap}))?["empty"],
        "no_matches"
    );
    Ok(())
}

#[test]
fn task_02_time_range_rejects_invalid_bounds() -> Result<()> {
    let dir = tempdir_in(".")?;
    Store::open(&dir.path().join("private/web"))?.begin(&run())?;
    let server = Dashboard::start(dir.path(), 1)?;
    for range in [
        Value::Null,
        json!([1, 2]),
        json!({"startMs":0}),
        json!({"startMs":-1,"endMs":2}),
        json!({"startMs":0,"endMs":1.5}),
        json!({"startMs":"1","endMs":2}),
        json!({"startMs":2,"endMs":2}),
        json!({"startMs":3,"endMs":2}),
        json!({"startMs":1,"endMs":2,"extra":true}),
    ] {
        let request = json!({"requestId":"invalid","query":{
            "runId":"42","snapshotVersion":1,"sequence":"latest","timeRange":range}});
        assert_eq!(
            server.api("/api/graph", Some(request), 400)?,
            "invalid_request"
        );
    }
    Ok(())
}

#[test]
fn task_02_diamond_frozen_pages_filters_and_delta() -> Result<()> {
    let dir = tempdir_in(".")?;
    let store = Store::open(&dir.path().join("private/web"))?;
    store.begin(&run())?;
    store.record(&attempt())?;
    store.event(&event())?;
    let server = Dashboard::start(dir.path(), 4)?;
    let mut query = json!({"runId":"42","sequence":"latest","snapshotVersion":1,"from":"prepare","to":"test","depth":3});
    let base = server.graph(json!({"requestId":"q1","query":query,"limit":1}))?;
    assert_eq!(base["nodes"][0]["id"], "bundle");
    assert!(base["nodes"][0].get("deps").is_none());
    assert!(base["nodes"][0].get("command").is_none());
    store.record(&Attempt {
        state: "succeeded".into(),
        end_ms: Some(19),
        ..attempt()
    })?;
    store.event(&event())?;
    let mut page = base.clone();
    let mut ids = vec![];
    let mut edges = vec![];
    loop {
        assert_eq!(page["sequence"], 1);
        let node = &page["nodes"][0];
        ids.push(node["id"].clone());
        if node["id"] == "compile" {
            assert_eq!(node["state"], "running");
        }
        edges.push(page["edges"][0].clone());
        if page["next"].is_null() {
            break;
        }
        page = server.graph(
            json!({"requestId":"page","limit":1,"viewId":base["viewId"],"cursor":page["next"]}),
        )?;
    }
    assert_eq!(
        json!(ids),
        json!(["bundle", "compile", "lint", "prepare", "test"])
    );
    assert_eq!(
        json!(edges),
        json!([
            {"from":"bundle","to":"test"},{"from":"compile","to":"bundle"},
            {"from":"lint","to":"bundle"},{"from":"prepare","to":"compile"},{"from":"prepare","to":"lint"}
        ])
    );
    query["collapsed"] = json!([{"taskId":"compile","direction":"downstream"}]);
    let delta =
        server.graph(json!({"requestId":"delta","previousViewId":base["viewId"],"query":query}))?;
    assert_eq!(
        delta["removedEdges"],
        json!([{"from":"compile","to":"bundle"}])
    );
    assert_eq!(delta["removedNodes"], json!([]));
    assert_eq!(delta["nodes"][0]["state"], "succeeded");
    assert_eq!(delta["nodes"][0]["id"], "compile");
    server.api(
        "/api/graph",
        Some(json!({"requestId":"bad","viewId":delta["viewId"],"cursor":base["next"]})),
        409,
    )?;
    query["depth"] = json!(2);
    assert_eq!(
        server.graph(json!({"requestId":"none","query":query}))?["empty"],
        "no_path"
    );
    let mut all = json!({"runId":"42","sequence":2,"snapshotVersion":1,"filters":[
        {"field":"kind","value":"build"},{"field":"name","value":"Cafe\u{301}"},
        {"field":"package","value":"web"},{"field":"labels.owner","value":"ui"},
        {"field":"tag","value":"ci"},{"field":"state","value":"succeeded"},{"field":"cache","value":"miss"}
    ]});
    let matches = server.graph(json!({"requestId":"filter","limit":1,"query":all}))?;
    assert_eq!(matches["nodes"][0]["id"], "compile");
    assert_eq!(matches["next"], Value::Null);
    all["filters"][0]["value"] = Value::Null;
    assert_eq!(
        server.graph(json!({"requestId":"miss","query":all}))?["empty"],
        "no_matches"
    );
    all["sequence"] = json!(1);
    server.api(
        "/api/graph",
        Some(json!({"requestId":"bad","query":all})),
        409,
    )?;
    server.api(
        "/api/graph",
        Some(json!({"requestId":"bad","limit":501,"query":query})),
        400,
    )?;
    let mut focus = json!({"runId":"42","sequence":"latest","snapshotVersion":1,
        "selected":"test","depth":1,"direction":"upstream",
        "expanded":[{"taskId":"bundle","direction":"upstream"}]});
    let expanded = server.graph(json!({"requestId":"up","query":focus}))?;
    assert_eq!(
        expanded["edges"],
        json!([
            {"from":"bundle","to":"test"},{"from":"compile","to":"bundle"},{"from":"lint","to":"bundle"}
        ])
    );
    focus["collapsed"] = focus["expanded"].clone();
    server.api(
        "/api/graph",
        Some(json!({"requestId":"conflict","query":focus})),
        400,
    )?;
    focus["expanded"] = json!([]);
    focus["selected"] = json!("bundle");
    let collapsed = server.graph(json!({"requestId":"close","query":focus}))?;
    assert_eq!(collapsed["nodes"].as_array().unwrap().len(), 1);
    assert_eq!(collapsed["edges"], json!([]));
    Ok(())
}

fn large_graph() -> (Graph, Vec<Vec<usize>>) {
    let template: Task = from_value(json!({"id":"a","name":"Build","command":["make"]})).unwrap();
    let mut next = vec![vec![]; 100_000];
    let tasks = (0..100_000)
        .map(|i| {
            let parents = match i {
                0 => vec![],
                1..10_000 => vec![i - 1],
                10_000..30_000 => vec![9999],
                30_000..90_000 => vec![i - 20_000, i - 19_999],
                _ => vec![i - 20_000],
            };
            for &p in &parents {
                next[p].push(i);
            }
            Task {
                id: format!("t{i:05}"),
                deps: parents.iter().map(|p| format!("t{p:05}")).collect(),
                ..template.clone()
            }
        })
        .collect();
    (Graph { version: 1, tasks }, next)
}

fn serial(next: &[Vec<usize>]) -> (Vec<usize>, Vec<(usize, usize)>) {
    let mut seen = vec![false; next.len()];
    let mut queue = VecDeque::from([0]);
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    while let Some(i) = queue.pop_front() {
        if seen[i] {
            continue;
        }
        seen[i] = true;
        nodes.push(i);
        for &j in &next[i] {
            edges.push((i, j));
            queue.push_back(j);
        }
    }
    nodes.sort_unstable();
    edges.sort_unstable();
    (nodes, edges)
}

#[test]
fn task_02_large_dag_serial_oracle_and_cancellation() -> Result<()> {
    let dir = tempdir_in(".")?;
    let store = Store::open(&dir.path().join("private/web"))?;
    let (graph, next) = large_graph();
    store.begin(&Run { graph, ..run() })?;
    let expected = serial(&next);
    let id = |s: &Value| s.as_str().unwrap()[1..].parse::<usize>().unwrap();
    let query = json!({"runId":"42","snapshotVersion":1,"sequence":"latest","from":"t00000","depth":100000});
    for workers in [1, 4] {
        let server = Dashboard::start(dir.path(), workers)?;
        let request = json!({"requestId":"large","query":query,"limit":100});
        let start = Instant::now();
        let mut page = server.graph(request.clone())?;
        let cold = start.elapsed();
        let bytes = serde_json::to_vec(&json!({"ok":true,"data":page}))?.len();
        let mut nodes = Vec::new();
        let mut edges = Vec::new();
        loop {
            nodes.extend(
                page["nodes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|n| id(&n["id"])),
            );
            edges.extend(
                page["edges"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|e| (id(&e["from"]), id(&e["to"]))),
            );
            if page["next"].is_null() {
                break;
            }
            page = server.graph(json!({"requestId":"next","viewId":page["viewId"],"cursor":page["next"],"limit":500}))?;
        }
        assert_eq!(nodes, expected.0);
        assert_eq!(edges, expected.1);
        let mut times = Vec::new();
        for _ in 0..20 {
            let start = Instant::now();
            server.graph(request.clone())?;
            times.push(start.elapsed());
        }
        times.sort_unstable();
        let mut pending_request = request;
        pending_request["query"]["filters"] =
            json!(vec![json!({"field":"search","value":"Build"}); 32]);
        let pending = server.send(
            "/api/graph",
            Some(pending_request),
            &server.host,
            &server.host,
        )?;
        let cancel = Instant::now();
        loop {
            let ack = server.api("/api/cancel", Some(json!({"requestId":"large"})), 200)?;
            if ack["cancelled"] == true {
                break;
            }
            assert!(cancel.elapsed() < Duration::from_secs(2));
        }
        assert_eq!(read(pending, 409)?, "cancelled");
        eprintln!(
            "workers={workers} cold={cold:?} warm_p50={:?} warm_p95={:?} bytes={bytes} cancel={:?}",
            times[9],
            times[18],
            cancel.elapsed()
        );
    }
    Ok(())
}
