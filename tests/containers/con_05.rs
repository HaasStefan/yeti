use serde_json::{Value, json};
use std::env::{self, consts};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const DATE: &str = "2025-01-01T12:00:00Z";

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", repo.join("no-global-config"))
        .env("GIT_AUTHOR_DATE", DATE)
        .env("GIT_COMMITTER_DATE", DATE)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn configure(repo: &Path, cpus: u32) {
    let config = json!({
        "version": 1, "cpus": cpus, "memoryMiB": if cpus == 1 { 1024 } else { 2048 },
        "diskGiB": if cpus == 1 { 2 } else { 8 }, "packages": [],
    });
    fs::write(repo.join(".yeti/container.json"), config.to_string()).unwrap();
}

fn seed(repo: &Path, contents: &str, cpus: u32) -> String {
    fs::create_dir_all(repo.join(".yeti")).unwrap();
    git(repo, &["init", "-b", "main"]);
    git(repo, &["config", "user.name", "CON-05"]);
    git(repo, &["config", "user.email", "con-05@example.invalid"]);
    git(repo, &["config", "core.autocrlf", "false"]);
    configure(repo, cpus);
    fs::write(
        repo.join(".yeti/task.json"),
        r#"{"version":1,"project":"con05"}"#,
    )
    .unwrap();
    fs::write(repo.join("tracked"), contents).unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-m", "base"]);
    git(repo, &["rev-parse", "HEAD"])
}

fn host_state(repo: &Path) -> Value {
    json!({
        "head": git(repo, &["rev-parse", "HEAD"]),
        "branch": git(repo, &["symbolic-ref", "HEAD"]),
        "index": git(repo, &["ls-files", "--stage"]),
        "status": git(repo, &["status", "--porcelain"]),
        "tracked": fs::read(repo.join("tracked")).unwrap(),
        "note": fs::read(repo.join("note")).unwrap(),
        "config": fs::read(repo.join(".yeti/container.json")).unwrap(),
    })
}

struct Run {
    root: PathBuf,
    cli: PathBuf,
    image: String,
    accel: String,
}

impl Run {
    fn record(&self, event: Value) {
        println!("{event}");
        let mut log = OpenOptions::new()
            .append(true)
            .create(true)
            .open(self.root.join("events.jsonl"))
            .unwrap();
        writeln!(log, "{event}").unwrap();
    }

    fn vm<'a>(&'a self, repo: &'a Path, name: &'a str) -> Vm<'a> {
        Vm {
            run: self,
            repo,
            name,
        }
    }

    fn check_accelerator(&self, id: &str) {
        if self.accel == "kvm" {
            OpenOptions::new()
                .read(true)
                .write(true)
                .open("/dev/kvm")
                .expect("the test runner must retain read/write access to /dev/kvm");
            self.record(json!({"id": id, "kvmAccess": "read-write"}));
        }
        assert!(id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()));
        let path = self.root.join("home/instances").join(id).join("state.json");
        let state: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let pid = state["run"]["pid"].as_u64().unwrap().to_string();
        #[cfg(unix)]
        let process = Command::new("ps")
            .args(["-ww", "-p", &pid, "-o", "command="])
            .output()
            .unwrap();
        #[cfg(windows)]
        let process = Command::new("pwsh")
            .args(["-NoProfile", "-Command"])
            .arg(format!(
                "(Get-CimInstance Win32_Process -Filter 'ProcessId={pid}').CommandLine"
            ))
            .output()
            .unwrap();
        assert!(process.status.success());
        let command = String::from_utf8(process.stdout).unwrap();
        assert!(command.contains(&format!("qemu-system-{}", consts::ARCH)));
        let mut args = command.split_whitespace();
        assert!(args.any(|arg| arg == "-accel"));
        let observed = args.next().unwrap();
        assert_eq!(observed, self.accel);
        assert!(!args.any(|arg| arg == "-accel"));
        self.record(json!({
            "id": id, "qemuAccel": observed,
            "mode": if observed == "tcg" { "SOFTWARE" } else { "HARDWARE" },
        }));
    }
}

struct Vm<'a> {
    run: &'a Run,
    repo: &'a Path,
    name: &'a str,
}

struct Dashboard(Child);

impl Drop for Dashboard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn request(address: SocketAddr, path: &str, origin: &str) -> String {
    let timeout = Duration::from_secs(15);
    let mut stream = TcpStream::connect_timeout(&address, timeout).unwrap();
    stream.set_read_timeout(Some(timeout)).unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {address}\r\nOrigin: {origin}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

impl Vm<'_> {
    fn command(&self, op: &str) -> Command {
        let mut cmd = Command::new(&self.run.cli);
        cmd.current_dir(self.repo)
            .env("YETI_HOME", self.run.root.join("home"))
            .env_remove("YETI_IMAGE_DIR")
            .arg(op);
        if self.name != "default" && op != "containers" {
            cmd.args(["--name", self.name]);
        }
        cmd
    }

    fn invoke(&self, args: &[&str]) -> Value {
        let output = self.command(args[0]).args(&args[1..]).output().unwrap();
        let reply: Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|e| panic!("{args:?}: {e}, exit {}", output.status));
        self.run.record(json!({
            "repo": self.repo.file_name().unwrap().to_str(), "name": self.name,
            "command": args[0], "exit": output.status.code(), "error": reply["error"],
        }));
        assert_eq!(reply["ok"], output.status.success(), "{args:?}: {reply}");
        reply
    }

    fn ok(&self, args: &[&str]) -> Value {
        let mut reply = self.invoke(args);
        assert_eq!(reply["ok"], true, "{args:?}: {reply}");
        assert!(reply.get("data").is_some());
        reply["data"].take()
    }

    fn reject(&self, args: &[&str], code: &str) {
        let reply = self.invoke(args);
        assert_eq!(reply["ok"], false, "{args:?}: {reply}");
        assert_eq!(reply["error"], code, "{args:?}: {reply}");
        for field in ["message", "action"] {
            assert!(!reply[field].as_str().unwrap().is_empty());
        }
    }

    fn up(&self, extra: &[&str]) -> String {
        let mut args = vec!["up", "--image", &self.run.image, "--accel", &self.run.accel];
        args.extend_from_slice(extra);
        let data = self.ok(&args);
        assert_eq!(data["name"], self.name);
        assert_eq!(data["state"], "running");
        assert_eq!(data["arch"], consts::ARCH);
        assert_eq!(data["accel"], self.run.accel);
        assert_eq!(data["software"], self.run.accel == "tcg");
        let id = data["id"].as_str().unwrap();
        self.run.check_accelerator(id);
        id.to_owned()
    }

    fn exec(&self, tree: &str, script: &str) -> String {
        let data = self.ok(&["exec", tree, "--", "sh", "-eu", "-c", script]);
        assert_eq!(data["exit_code"], 0, "{tree}: {script}: {data}");
        data["stdout"].as_str().unwrap().trim_end().into()
    }

    fn dashboard(&self) -> (Dashboard, SocketAddr) {
        let mut client = Dashboard(
            self.command("dashboard")
                .arg("fix")
                .stdout(Stdio::piped())
                .stdin(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let mut startup = String::new();
        BufReader::new(client.0.stdout.take().unwrap())
            .read_line(&mut startup)
            .unwrap();
        let reply: Value = serde_json::from_str(&startup).unwrap();
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(startup, format!("{reply}\n"));
        let url = reply["data"]["url"].as_str().unwrap();
        let origin = url.strip_suffix('/').unwrap();
        let addr: SocketAddr = origin.strip_prefix("http://").unwrap().parse().unwrap();
        assert_eq!(addr.ip(), Ipv4Addr::LOCALHOST);
        assert_eq!(
            reply,
            json!({"version":1,"ok":true,"data":{"url":format!("http://{addr}/")}})
        );
        let page = request(addr, "/", origin);
        assert!(page.starts_with("HTTP/1.1 200") && page.contains("text/html"));
        let runs = request(addr, "/api/runs", origin);
        let (_, body) = runs.split_once("\r\n\r\n").unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(body).unwrap(),
            json!({"ok":true,"data":{"runs":[],"next":null}})
        );
        assert!(request(addr, "/api/runs", "http://127.0.0.2").starts_with("HTTP/1.1 403"));
        assert_eq!(self.dashboard_owner(), "1001 700");
        self.run.record(json!({"test":"task_02_dashboard","name":self.name,"loopback":true,"history":true,"foreignOrigin":403}));
        (client, addr)
    }

    fn dashboard_owner(&self) -> String {
        self.exec(
            "fix",
            r#"for dir in /var/lib/yeti/exchange/dashboard-*; do
                 if test -S "$dir/http.sock"; then stat -c '%u %a' "$dir"; fi
               done"#,
        )
    }

    fn boot(&self, cpus: u32) -> String {
        let output = self.exec(
            "fix",
            "id -u; uname -m
             cat /proc/sys/kernel/random/boot_id /sys/devices/system/cpu/online
             grep '^MemTotal:' /proc/meminfo",
        );
        let mut fields = output.lines();
        let uid = fields.next().unwrap().parse::<u32>().unwrap();
        assert_ne!(uid, 0);
        let arch = fields.next().unwrap();
        assert_eq!(arch, consts::ARCH);
        let boot = fields.next().unwrap();
        assert_eq!(boot.len(), 36);
        assert_eq!(fields.next().unwrap(), if cpus == 1 { "0" } else { "0-1" });
        let kib: u32 = fields
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        assert!((cpus * 700..=cpus * 1024).contains(&(kib / 1024)));
        self.run.record(json!({
            "guest": arch, "boot": boot, "uid": uid, "cpus": cpus, "memoryKiB": kib,
        }));
        boot.into()
    }

    fn commit(&self, tree: &str) -> String {
        self.ok(&["vm", "--", "create", "repo", "main", tree]);
        self.exec(tree, &format!(
            "test \"$(cat tracked)\" = base; test ! -e note
             printf '{tree}' > tracked
             GIT_AUTHOR_DATE={DATE} GIT_COMMITTER_DATE={DATE} git -c user.name=CON-05 -c user.email=con-05@example.invalid commit -qam {tree}
             printf '{tree}-unsaved' > tracked
             git rev-parse HEAD"
        ))
    }

    fn verify(&self, base: &str, commits: &[(&str, String)]) {
        let list = self.ok(&["vm", "--", "list"]);
        assert_eq!(list.as_array().unwrap().len(), commits.len());
        for (tree, commit) in commits {
            let view = self.ok(&["vm", "--", "inspect", tree]);
            assert_eq!(view["name"], *tree);
            assert_eq!(view["state"], "ready");
            assert_eq!(view["commit"], base);
            assert!(list.as_array().unwrap().contains(&view));
            let saved = self.exec(
                tree,
                "git rev-parse HEAD HEAD^; git show HEAD:tracked; echo; cat tracked",
            );
            assert_eq!(saved, format!("{commit}\n{base}\n{tree}\n{tree}-unsaved"));
        }
    }
}

impl Drop for Vm<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let _ = self.command("stop").output();
        }
    }
}

#[test]
fn con_05_native_lifecycle() {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .join("target");
    let run = Run {
        root: target.join(format!("con-05-{}", std::process::id())),
        cli: target
            .join("debug")
            .join(format!("yeti{}", consts::EXE_SUFFIX)),
        image: env::var("YETI_TEST_IMAGE").unwrap(),
        accel: env::var("YETI_TEST_ACCEL").unwrap(),
    };
    fs::create_dir(&run.root).unwrap();
    assert_eq!(consts::ARCH, env::var("YETI_TEST_ARCH").unwrap());
    assert!(matches!(run.accel.as_str(), "kvm" | "hvf" | "whpx" | "tcg"));
    let image = Path::new(&run.image);
    assert!(image.is_absolute());
    let manifest: Value =
        serde_json::from_slice(&fs::read(image.join("image.json")).unwrap()).unwrap();
    assert_eq!(manifest["arch"], consts::ARCH);
    run.record(json!({
        "host": consts::OS, "arch": consts::ARCH, "requested": run.accel,
        "revision": env::var("GITHUB_SHA").ok(),
        "image": manifest["init"], "imageArch": manifest["arch"],
    }));

    let first = run.root.join("first");
    let base = seed(&first, "base", 2);
    let vm = run.vm(&first, "default");
    configure(&first, 17);
    vm.reject(
        &["up", "--image", &run.image, "--accel", &run.accel],
        "invalid",
    );
    configure(&first, 2);
    vm.reject(
        &["up", "--image", "missing", "--accel", &run.accel],
        "unavailable",
    );
    fs::write(first.join("tracked"), "staged").unwrap();
    git(&first, &["add", "tracked"]);
    fs::write(first.join("tracked"), "working").unwrap();
    fs::write(first.join("note"), "private").unwrap();
    let original = host_state(&first);

    let id = vm.up(&["--revision", &base]);
    vm.ok(&["sync"]);
    let commits = [("fix", vm.commit("fix")), ("test", vm.commit("test"))];
    assert_ne!(commits[0].1, commits[1].1);
    let mut boot = vm.boot(2);
    assert_eq!(vm.up(&[]), id);
    assert_eq!(vm.boot(2), boot);
    vm.reject(&["sync", "--include-dirty"], "conflict");
    vm.reject(&["destroy"], "conflict");
    vm.reject(&["vm", "--", "remove", "fix"], "needs_retention");
    vm.verify(&base, &commits);
    vm.reject(&["dashboard", "missing"], "not_found");
    let (dashboard, address) = vm.dashboard();
    vm.reject(
        &["dashboard", "fix", "--port", &address.port().to_string()],
        "conflict",
    );
    assert_eq!(vm.ok(&["vm", "--", "inspect", "fix"])["state"], "ready");
    drop(dashboard);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !vm.dashboard_owner().is_empty() {
        assert!(Instant::now() < deadline, "Guest dashboard did not stop");
        std::thread::sleep(Duration::from_millis(200));
    }
    let (mut dashboard, _) = vm.dashboard();
    vm.ok(&["stop"]);
    let deadline = Instant::now() + Duration::from_secs(20);
    while dashboard.0.try_wait().unwrap().is_none() {
        assert!(
            Instant::now() < deadline,
            "Dashboard did not exit after stop"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(vm.ok(&["containers"])[0]["state"], "stopped");
    for op in ["start", "rebuild"] {
        assert_eq!(vm.ok(&[op])["id"], id);
        run.check_accelerator(&id);
        vm.verify(&base, &commits);
        let next = vm.boot(2);
        assert_ne!(next, boot);
        boot = next;
    }

    let exported = vm.ok(&["export", "fix", "returned"]);
    assert_eq!(exported["commit"], commits[0].1);
    assert_eq!(exported["branch"], "returned");
    vm.reject(&["export", "test", "returned"], "conflict");
    assert_eq!(
        git(&first, &["rev-parse", "refs/heads/returned"]),
        commits[0].1
    );
    assert_eq!(git(&first, &["show", "returned:tracked"]), "fix");
    assert_eq!(git(&first, &["rev-parse", "returned^"]), base);
    assert_eq!(host_state(&first), original);

    configure(&first, 1);
    let dirty = host_state(&first);
    let named = run.vm(&first, "review");
    let second = run.root.join("second");
    seed(&second, "other", 1);
    let other = run.vm(&second, "default");
    let review_id = named.up(&["--include-dirty"]);
    let other_id = other.up(&[]);
    assert_ne!(review_id, other_id);
    assert_ne!(id, review_id);
    assert_ne!(id, other_id);
    let instances = vm.ok(&["containers"]);
    let instances = instances.as_array().unwrap();
    assert_eq!(instances.len(), 3);
    for instance in [&id, &review_id, &other_id] {
        assert!(
            instances
                .iter()
                .any(|v| v["id"] == *instance && v["state"] == "running")
        );
    }
    for guest in [&named, &other] {
        guest.ok(&["vm", "--", "create", "repo", "main", "fix"]);
        assert_ne!(guest.boot(1), boot);
    }
    assert_eq!(
        named.exec("fix", "cat tracked note; echo changed > tracked"),
        "workingprivate"
    );
    assert_eq!(other.exec("fix", "test ! -e note; cat tracked"), "other");
    vm.verify(&base, &commits);
    assert_eq!(host_state(&first), dirty);
    for guest in [&other, &named, &vm] {
        guest.ok(&["stop"]);
    }
    fs::remove_dir_all(run.root.join("home")).unwrap();
    fs::remove_dir_all(&first).unwrap();
    fs::remove_dir_all(&second).unwrap();
    run.record(json!({"test": "con_05_native_lifecycle", "result": "passed"}));
}
