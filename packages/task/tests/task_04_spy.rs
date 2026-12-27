use std::path::Path;

use serde_json::json;
use yeti_task::model::Task;
use yeti_task::task_04_spy::execute;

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
