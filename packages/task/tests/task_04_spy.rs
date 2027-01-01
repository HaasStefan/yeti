use std::path::Path;

use serde_json::json;
use yeti_task::model::Task;
use yeti_task::task_04_spy::{execute, execute_cancellable};

fn command(script: &str) -> Task {
    serde_json::from_value(json!({
        "id":"task_04", "name":"TASK-04", "command":["sh","-c",script]
    }))
    .unwrap()
}

#[test]
fn task_04_refuses_unregistered_workspace() {
    let result = execute(Path::new("/"), &command("exit 0"), 1, 256);
    assert!(result.unwrap_err().to_string().contains("TASK-04"));
}

#[test]
fn task_04_cancel_before_launch_needs_no_observer() -> anyhow::Result<()> {
    let outcome = execute_cancellable(Path::new("/"), &command("exit 0"), 1, 256, &|| true)?;
    assert!(outcome.is_none());
    Ok(())
}

#[cfg(target_os = "linux")]
fn disposable_view() -> anyhow::Result<std::path::PathBuf> {
    let root = Path::new(&std::env::var("YETI_TASK_04_VIEW")?).canonicalize()?;
    anyhow::ensure!(
        unsafe { libc::geteuid() } == 1001
            && std::fs::read("/etc/yeti/task-guest-v1")? == b"1\n"
            && root.ends_with("view")
            && root
                .strip_prefix("/var/lib/yeti/views")?
                .components()
                .count()
                == 2,
        "use an agent-owned disposable guest view"
    );
    Ok(root)
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires an empty disposable Yeti guest view and the real Aya probe"]
fn task_04_observes_guest_descendants() -> anyhow::Result<()> {
    use std::fs;
    use yeti_task::model::Access;

    let root = disposable_view()?;
    fs::create_dir(root.join("task_04"))?;
    fs::write(root.join("task_04/input"), "controlled")?;
    fs::write(root.join("task_04/remove"), "obsolete")?;
    let mut task = command(
        "set -eu; [ \"$PWD\" = /workspace/task_04 ]; [ ! -e missing ]; ls .; sh -c 'cat input > result'; rm remove",
    );
    task.cwd = "task_04".into();
    let run = execute(&root, &task, 1, 256)?;
    assert_eq!(run.exit_code, 0, "{}", run.stderr);
    assert_eq!(fs::read(root.join("task_04/result"))?, b"controlled");
    for (path, kind) in [
        ("task_04", Access::Enumerate),
        ("task_04/missing", Access::Absent),
        ("task_04/input", Access::Read),
        ("task_04/result", Access::Write),
        ("task_04/remove", Access::Delete),
    ] {
        assert!(
            run.observations
                .iter()
                .any(|op| op.path == path && op.kind == kind)
        );
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a disposable Yeti guest view, cgroup v2 and the real Aya probe"]
fn task_04_cancellable_receipt_checks_regular_files_and_pipes() -> anyhow::Result<()> {
    use std::fs;
    use yeti_task::model::Access;

    let root = disposable_view()?;
    let dir = root.join("task_04_receipt");
    fs::create_dir(&dir)?;
    for file in ["payload", "carried"] {
        fs::write(dir.join(file), vec![0_u8; 160 * 1024])?;
    }
    for letter in ["a", "b", "c", "d", "e"] {
        fs::write(dir.join(format!("line-{letter}")), letter)?;
    }
    let mut task = command(
        "set -eu; test ! -t 0; test ! -t 1; cmp payload carried; cat line-a line-b line-c line-d line-e > receipt",
    );
    task.cwd = "task_04_receipt".into();
    let result = execute_cancellable(&root, &task, 1, 128, &|| false)?.unwrap();
    assert_eq!(result.exit_code, 0);
    assert_eq!(fs::read(dir.join("receipt"))?, b"abcde");
    for file in [
        "payload", "carried", "line-a", "line-b", "line-c", "line-d", "line-e",
    ] {
        assert!(
            result
                .observations
                .iter()
                .any(|op| op.path == format!("task_04_receipt/{file}") && op.kind == Access::Read)
        );
    }
    assert!(
        result
            .observations
            .iter()
            .any(|op| op.path == "task_04_receipt/receipt" && op.kind == Access::Write)
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a disposable Yeti guest view, cgroup v2 and the real Aya probe"]
fn task_04_cancel_waits_for_guest_descendants() -> anyhow::Result<()> {
    use std::fs;
    use std::time::Duration;
    use yeti_task::model::Access;

    let root = disposable_view()?;
    let dir = root.join("task_04_cancel");
    fs::create_dir(&dir)?;
    let mut task = command(
        "set -eu; sh -c 'printf ready > started; sleep 2; printf late > leaked'; printf done > complete",
    );
    task.cwd = "task_04_cancel".into();
    let stopped = execute_cancellable(&root, &task, 1, 256, &|| {
        fs::read(dir.join("started")).is_ok_and(|bytes| bytes == b"ready")
    })?;
    assert!(stopped.is_none());
    assert_eq!(fs::read(dir.join("started"))?, b"ready");
    std::thread::sleep(Duration::from_millis(2200));
    assert!(!dir.join("leaked").try_exists()?);
    assert!(!dir.join("complete").try_exists()?);
    let mut clean = command("set -eu; cat started > verified; printf normal");
    clean.cwd = task.cwd;
    let result = execute_cancellable(&root, &clean, 1, 256, &|| false)?.unwrap();
    assert_eq!(result.exit_code, 0);
    assert_eq!(result.stdout, "normal");
    assert!(result.samples.len() >= 2);
    assert!(
        result
            .observations
            .iter()
            .any(|op| op.path == "task_04_cancel/verified" && op.kind == Access::Write)
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a disposable Yeti guest view, cgroup v2 and the real Aya probe"]
fn task_04_control_disconnect_stops_only_its_request() -> anyhow::Result<()> {
    use std::fs;
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    use std::time::{Duration, Instant};

    let root = disposable_view()?;
    let dir = root.join("task_04_disconnect");
    fs::create_dir(&dir)?;
    let body = serde_json::to_vec(&json!({
        "version":2, "view":root.parent().unwrap().file_name().unwrap().to_str().unwrap(),
        "command":["sh","-ec","printf ready > started; sleep 2; printf late > leaked"],
        "cwd":"task_04_disconnect","env":{},"cpu":1,"memory_mib":256
    }))?;
    let mut stream = UnixStream::connect("/run/yeti/fspy.sock")?;
    stream.write_all(&[0])?;
    stream.write_all(&(body.len() as u32).to_be_bytes())?;
    stream.write_all(&body)?;
    let limit = Instant::now() + Duration::from_secs(20);
    while !fs::read(dir.join("started")).is_ok_and(|bytes| bytes == b"ready") {
        anyhow::ensure!(
            Instant::now() < limit,
            "guest did not start the disconnect fixture"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(stream);
    let sibling = execute(&root, &command("sleep 3; printf independent"), 1, 256)?;
    assert_eq!(sibling.exit_code, 0);
    assert_eq!(sibling.stdout, "independent");
    assert!(!dir.join("leaked").try_exists()?);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a disposable Yeti guest view, cgroup v2 and the real Aya probe"]
fn task_04_samples_running_guest_cgroup() -> anyhow::Result<()> {
    let root = disposable_view()?;
    let task = command("set -eu; printf before; sleep 1; printf after");
    let launch = std::time::Instant::now();
    let result = execute(&root, &task, 1, 256)?;
    assert!(result.sample_origin >= launch);
    assert_eq!(result.exit_code, 0, "{}", result.stderr);
    assert_eq!(result.stdout, "beforeafter");
    assert!(result.stderr.is_empty());
    let points = &result.samples;
    assert!((3..=256).contains(&points.len()));
    assert_eq!(points[0].elapsed_ms, 0);
    let last = points.last().unwrap();
    assert!(last.elapsed_ms >= 1000);
    assert!(u128::from(last.elapsed_ms) <= result.sample_origin.elapsed().as_millis());
    assert_eq!(last.cpu_ms, result.cpu_ms);
    assert!(points[1..points.len() - 1].iter().any(|point| {
        point.elapsed_ms > 0 && point.elapsed_ms < last.elapsed_ms && point.memory_kib > 0
    }));
    assert!(
        points
            .iter()
            .all(|point| point.memory_kib <= result.peak_kib)
    );
    assert!(
        points.windows(2).all(
            |pair| pair[0].elapsed_ms <= pair[1].elapsed_ms && pair[0].cpu_ms <= pair[1].cpu_ms
        )
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a disposable Yeti guest view and the real Aya probe"]
fn task_04_concurrent_independent_writers_recheck_inputs() -> anyhow::Result<()> {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use yeti_task::model::{Config, Graph};
    use yeti_task::task_01_engine::run;

    let root = disposable_view()?;
    let state = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/var/lib/yeti/tasks/1001")?;
    let dir = root.join("task_04_batch");
    fs::create_dir(&dir)?;
    let config: Config = serde_json::from_value(json!({
        "version":1, "project":"task-04-batch", "cpu":2, "memoryMiB":512, "maxParallelism":2
    }))?;
    let mut graph = Graph {
        version: 1,
        tasks: vec![],
    };
    for id in ["left", "right"] {
        fs::write(dir.join(format!("{id}.src")), id)?;
        let mut task = command(&format!(
            "set -eu; n=0; while [ \"$n\" -lt 100 ]; do printf %s \"$n\" > {id}.out; n=$((n+1)); done; cat {id}.src > {id}.out"
        ));
        task.id = id.into();
        task.name = id.into();
        task.cwd = "task_04_batch".into();
        task.cpu = Some(1);
        task.memory_mib = Some(256);
        graph.tasks.push(task);
    }
    let cold = run(&root, state.path(), &config, &graph, &[])?;
    let attempts = cold["attempts"].as_array().unwrap();
    assert_eq!(attempts.len(), 2);
    assert!(attempts.iter().all(|a| a["cache"] == "miss"));
    assert!(attempts[0]["startMs"].as_u64().unwrap() < attempts[1]["endMs"].as_u64().unwrap());
    assert!(attempts[1]["startMs"].as_u64().unwrap() < attempts[0]["endMs"].as_u64().unwrap());
    for id in ["left", "right"] {
        let output = dir.join(format!("{id}.out"));
        assert_eq!(fs::read_to_string(&output)?, id);
        fs::remove_file(output)?;
    }
    fs::write(dir.join("left.src"), "new")?;
    let warm = run(&root, state.path(), &config, &graph, &[])?;
    for attempt in warm["attempts"].as_array().unwrap() {
        let expected = if attempt["taskId"] == "left" {
            "miss"
        } else {
            "hit"
        };
        assert_eq!(attempt["cache"], expected);
    }
    assert_eq!(fs::read(dir.join("left.out"))?, b"new");
    assert_eq!(fs::read(dir.join("right.out"))?, b"right");
    Ok(())
}
