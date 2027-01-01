use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use super::{Execution, Observation, ObserverFailure, ResourceSample};
use crate::model::Access;
use crate::task_05_cache::observe;

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum Reply {
    Failure {
        version: u32,
        code: String,
        stopped: bool,
    },
    Stopped {
        version: u32,
        stopped: bool,
    },
    Error {
        version: u32,
        error: String,
    },
    Success {
        version: u32,
        exit_code: i32,
        stdout: String,
        stderr: String,
        cpu_ms: u64,
        peak_kib: u64,
        sample_origin_ns: u64,
        samples: Vec<ResourceSample>,
        resource_failure: bool,
        confirmed: u64,
        operations: Vec<(String, Access)>,
    },
}

fn clock_anchor() -> Result<(Instant, u64)> {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let instant = Instant::now();
    ensure!(
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) } == 0,
        "cannot read guest monotonic clock"
    );
    let anchor = instant + instant.elapsed() / 2;
    let ns = u64::try_from(now.tv_sec)? * 1_000_000_000 + u64::try_from(now.tv_nsec)?;
    Ok((anchor, ns))
}

#[derive(Default)]
pub(super) struct Snapshot(BTreeMap<String, BTreeMap<Access, Observation>>);

impl Snapshot {
    pub fn capture(root: &Path) -> Result<Self> {
        Self::capture_until(root, &|| false)?.context("unexpected task cancellation")
    }

    pub fn capture_until(root: &Path, cancelled: &dyn Fn() -> bool) -> Result<Option<Self>> {
        let mut snapshot = Self::default();
        let mut pending = vec![".".to_owned()];
        while let Some(path) = pending.pop() {
            if cancelled() {
                return Ok(None);
            }
            let abs = root.join(&path);
            let meta = abs.symlink_metadata()?;
            ensure!(
                meta.is_dir() || (meta.is_file() && meta.nlink() == 1),
                "TASK-04 unsupported link or special file: {path}"
            );
            let mut kinds = vec![Access::Read, Access::Metadata];
            if meta.is_dir() {
                kinds.push(Access::Enumerate);
                for entry in fs::read_dir(&abs)? {
                    let name = entry?
                        .file_name()
                        .into_string()
                        .ok()
                        .context("non-UTF-8 path")?;
                    if name != ".git" {
                        pending.push(if path == "." {
                            name
                        } else {
                            format!("{path}/{name}")
                        });
                    }
                }
            }
            for kind in kinds {
                let input = observe(root, &path, kind)?;
                snapshot
                    .0
                    .entry(path.clone())
                    .or_default()
                    .insert(kind, input);
            }
        }
        Ok(Some(snapshot))
    }

    pub fn complete(
        &self,
        root: &Path,
        reply: Reply,
        stop_requested: bool,
    ) -> Result<Option<Execution>> {
        if let Reply::Failure {
            version,
            code,
            stopped,
        } = reply
        {
            ensure!(
                version == 2 && ObserverFailure::valid_code(&code),
                ObserverFailure::new("fspy_response", false)
            );
            return Err(ObserverFailure::new(&code, stopped).into());
        }
        if let Reply::Stopped { version, stopped } = reply {
            ensure!(
                stop_requested && version == 2 && stopped,
                "unconfirmed task cancellation"
            );
            return Ok(None);
        }
        let result = self.finish(root, reply)?;
        Ok((!stop_requested).then_some(result))
    }

    fn finish(&self, root: &Path, reply: Reply) -> Result<Execution> {
        let Reply::Success {
            version,
            exit_code,
            stdout,
            stderr,
            cpu_ms,
            peak_kib,
            sample_origin_ns,
            samples,
            resource_failure,
            confirmed,
            operations,
        } = reply
        else {
            if let Reply::Error { version: 1, error } = reply {
                bail!("TASK-04: {error}; inspect the private view and rerun")
            }
            bail!("unknown TASK-04 reply version")
        };
        ensure!(version == 1 && confirmed > 0, "missing TASK-04 telemetry");
        let (anchor, now_ns) = clock_anchor()?;
        let age = Duration::from_nanos(
            now_ns
                .checked_sub(sample_origin_ns)
                .context("invalid task clock origin")?,
        );
        let sample_origin = anchor
            .checked_sub(age)
            .context("invalid task elapsed time")?;
        ensure!(
            sample_origin_ns > 0
                && (2..=256).contains(&samples.len())
                && samples[0].elapsed_ms == 0
                && samples.last().is_some_and(
                    |s| s.cpu_ms == cpu_ms && u128::from(s.elapsed_ms) <= age.as_millis()
                )
                && samples.iter().all(|s| s.memory_kib <= peak_kib)
                && samples
                    .windows(2)
                    .all(|pair| pair[0].elapsed_ms <= pair[1].elapsed_ms
                        && pair[0].cpu_ms <= pair[1].cpu_ms),
            "missing or inconsistent task cgroup measurements"
        );
        ensure!(
            !resource_failure || exit_code != 0,
            "inconsistent resource outcome"
        );
        let mut inputs = BTreeSet::new();
        let mut outputs = BTreeMap::new();
        let mut parents = BTreeSet::new();
        for (path, kind) in operations {
            ensure!(
                path == "."
                    || path.split('/').all(|s| {
                        !matches!(s, "" | "." | ".." | ".git") && !s.contains(['\\', '\0'])
                    }),
                "invalid TASK-04 path"
            );
            if matches!(kind, Access::Write | Access::Delete) {
                ensure!(path != ".", "invalid root change");
                if let Some(state) = self.0.get(&path) {
                    inputs.insert(state[&Access::Read].clone());
                }
                parents.insert(path.rsplit_once('/').map_or(".", |(p, _)| p).to_owned());
                outputs.insert(path, kind);
                continue;
            }
            if outputs.contains_key(&path) {
                continue;
            }
            match kind {
                Access::Absent => {
                    ensure!(
                        !self.0.contains_key(&path),
                        "absent probe lost input: {path}"
                    );
                    inputs.insert(Observation {
                        path,
                        kind,
                        digest: None,
                    });
                }
                _ => {
                    let input = self
                        .0
                        .get(&path)
                        .and_then(|entry| entry.get(&kind))
                        .with_context(|| {
                            format!("{kind:?} input changed during execution: {path}")
                        })?;
                    inputs.insert(input.clone());
                }
            }
        }
        for input in &inputs {
            if !(outputs.contains_key(&input.path)
                || input.kind == Access::Enumerate && parents.contains(&input.path))
            {
                ensure!(
                    observe(root, &input.path, input.kind)? == *input,
                    "{:?} input changed during execution: {}",
                    input.kind,
                    input.path
                );
            }
        }
        for (path, &kind) in &outputs {
            if kind == Access::Delete
                && self
                    .0
                    .get(path)
                    .is_some_and(|state| state.contains_key(&Access::Enumerate))
            {
                let prefix = format!("{path}/");
                ensure!(
                    self.0
                        .keys()
                        .filter(|name| name.starts_with(&prefix))
                        .all(|name| outputs.get(name) == Some(&Access::Delete)),
                    "TASK-04 unsupported directory move: {path}"
                );
            }
            inputs.insert(
                observe(root, path, kind)
                    .with_context(|| format!("TASK-04 {kind:?} output mismatch: {path}"))?,
            );
        }
        Ok(Execution {
            exit_code,
            stdout,
            stderr,
            cpu_ms,
            peak_kib,
            sample_origin,
            samples,
            observations: inputs.into_iter().collect(),
            resource_failure,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reply(ops: serde_json::Value, confirmed: u64) -> Reply {
        serde_json::from_value(json!({
            "version":1, "exit_code":0, "stdout":"", "stderr":"",
            "cpu_ms":10, "peak_kib":100, "resource_failure":false,
            "sample_origin_ns":clock_anchor().unwrap().1 - 20_000_000,
            "samples":[{"elapsedMs":0, "cpuMs":0, "memoryKiB":0},
                {"elapsedMs":20, "cpuMs":10, "memoryKiB":10}],
            "confirmed":confirmed, "operations":ops
        }))
        .unwrap()
    }

    #[test]
    fn task_04_failure_codes_require_a_valid_stop_proof() -> Result<()> {
        let before = Snapshot::default();
        for (version, code, stopped, expected, confirmed) in [
            (2, "fspy_attach", true, "fspy_attach", true),
            (
                2,
                "fspy_outcome_syscall_4_errno_9",
                false,
                "fspy_outcome_syscall_4_errno_9",
                false,
            ),
            (
                2,
                "fspy_unsupported_syscall_234",
                true,
                "fspy_unsupported_syscall_234",
                true,
            ),
            (1, "fspy_launch", true, "fspy_response", false),
            (
                2,
                "fspy_outcome_syscall_4_errno_4096",
                true,
                "fspy_response",
                false,
            ),
            (2, "fspy_outcome_syscall_04", true, "fspy_response", false),
            (
                2,
                "fspy_unsupported_syscall_1 SECRET",
                true,
                "fspy_response",
                false,
            ),
            (
                2,
                "fspy_snapshot_/workspace/file",
                true,
                "fspy_response",
                false,
            ),
        ] {
            let error = before
                .complete(
                    Path::new("."),
                    Reply::Failure {
                        version,
                        code: code.to_owned(),
                        stopped,
                    },
                    false,
                )
                .unwrap_err();
            let failure = error
                .downcast_ref::<ObserverFailure>()
                .context("typed failure")?;
            assert_eq!(failure.code(), expected);
            assert_eq!(failure.stopped(), confirmed);
            assert_eq!(error.to_string(), expected);
        }
        Ok(())
    }

    #[test]
    fn task_04_only_acknowledged_cancellation_discards_execution() -> Result<()> {
        let root = Path::new(".");
        let before = Snapshot::default();
        let stop = |version, stopped| Reply::Stopped { version, stopped };
        assert!(before.complete(root, stop(2, true), true)?.is_none());
        assert!(before.complete(root, stop(2, true), false).is_err());
        assert!(before.complete(root, stop(1, true), true).is_err());
        assert!(before.complete(root, stop(2, false), true).is_err());
        assert!(before.complete(root, reply(json!([]), 1), true)?.is_none());
        assert!(before.complete(root, reply(json!([]), 0), true).is_err());
        assert!(before.complete(root, reply(json!([]), 1), false)?.is_some());
        assert!(serde_json::from_slice::<Reply>(b"").is_err());
        assert!(
            serde_json::from_value::<Reply>(json!({
                "version": 2, "stopped": true, "operations": [["output","write"]]
            }))
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn task_04_keeps_inputs_before_write_and_final_state_after_rename() -> Result<()> {
        let temp = tempfile::tempdir_in(".")?;
        let root = temp.path();
        fs::write(root.join("input"), "before")?;
        let original = observe(root, "input", Access::Read)?;
        let snapshot = Snapshot::capture(root)?;
        fs::write(root.join("input"), "after")?;
        fs::rename(root.join("input"), root.join("output"))?;
        let result = snapshot.finish(
            root,
            reply(
                json!([
                    [".", "enumerate"],
                    ["missing", "absent"],
                    ["input", "write"],
                    ["input", "read"],
                    ["input", "delete"],
                    ["output", "write"]
                ]),
                8,
            ),
        )?;
        assert!(result.observations.contains(&original));
        assert!(
            result
                .observations
                .contains(&observe(root, "input", Access::Delete)?)
        );
        assert!(
            result
                .observations
                .contains(&observe(root, "output", Access::Write)?)
        );
        assert!(
            result
                .observations
                .contains(&observe(root, "missing", Access::Absent)?)
        );
        Ok(())
    }

    #[test]
    fn task_04_cache_replays_create_retry_only_with_missing_parent() -> Result<()> {
        use crate::task_05_cache::Cache;

        let view = tempfile::tempdir_in(".")?;
        let state = tempfile::tempdir_in(".")?;
        let root = view.path();
        let cache = Cache::open_for(state.path(), "cart", root)?;
        let before = Snapshot::capture(root)?;
        fs::create_dir(root.join("dist"))?;
        fs::write(root.join("dist/cart.js"), "compiled")?;
        let result = before.finish(
            root,
            reply(
                json!([
                    ["dist", "absent"],
                    ["dist/cart.js", "absent"],
                    ["dist", "write"],
                    ["dist", "metadata"],
                    ["dist/cart.js", "write"],
                    ["dist/cart.js", "read"]
                ]),
                6,
            ),
        )?;
        for path in ["dist", "dist/cart.js"] {
            assert!(result.observations.contains(&Observation {
                path: path.into(),
                kind: Access::Absent,
                digest: None,
            }));
            assert!(
                result
                    .observations
                    .contains(&observe(root, path, Access::Write)?)
            );
        }
        let entry = cache.stage(root, "weak", "cart:build", &result.observations)?;
        cache.publish(vec![entry])?;
        assert!(cache.lookup(root, "weak")?.is_none());
        fs::remove_file(root.join("dist/cart.js"))?;
        assert!(cache.lookup(root, "weak")?.is_none());
        fs::remove_dir(root.join("dist"))?;
        let hit = cache
            .lookup(root, "weak")?
            .context("missing clean-view hit")?;
        cache.replay(root, &hit)?;
        assert_eq!(fs::read(root.join("dist/cart.js"))?, b"compiled");
        Ok(())
    }

    #[test]
    fn task_04_rejects_missing_evidence_and_changed_inputs() -> Result<()> {
        let temp = tempfile::tempdir_in(".")?;
        let root = temp.path();
        fs::write(root.join("input"), "before")?;
        let snapshot = Snapshot::capture(root)?;
        fs::write(root.join("input"), "after")?;
        for bad in [
            reply(json!([]), 0),
            reply(json!([["input", "read"]]), 1),
            reply(json!([["input", "absent"]]), 1),
            reply(json!([["missing", "write"]]), 1),
            reply(json!([["../state", "absent"]]), 1),
            Reply::Error {
                version: 1,
                error: "lost events".into(),
            },
        ] {
            assert!(snapshot.finish(root, bad).is_err());
        }
        Ok(())
    }

    #[test]
    fn task_04_requires_consistent_cgroup_samples() -> Result<()> {
        let before = Snapshot::default();
        let point = |elapsed_ms, cpu_ms, memory_kib| ResourceSample {
            elapsed_ms,
            cpu_ms,
            memory_kib,
        };
        for invalid in [
            vec![],
            vec![point(0, 0, 0), point(10, 9, 10)],
            vec![point(0, 0, 0), point(10, 11, 90), point(20, 10, 10)],
            vec![point(0, 0, 0), point(10, 8, 101), point(20, 10, 10)],
            vec![point(0, 0, 0), point(30, 8, 90), point(20, 10, 10)],
            vec![point(0, 10, 0); 257],
        ] {
            let mut bad = reply(json!([]), 1);
            let Reply::Success { samples, .. } = &mut bad else {
                unreachable!()
            };
            *samples = invalid;
            assert!(before.finish(Path::new("."), bad).is_err());
        }
        Ok(())
    }

    #[test]
    fn task_04_shared_preimage_checks_only_reported_paths() -> Result<()> {
        let temp = tempfile::tempdir_in(".")?;
        let root = temp.path();
        for name in ["left", "right"] {
            fs::write(root.join(name), "before")?;
        }
        let before = Snapshot::capture(root)?;
        let ready = std::sync::Barrier::new(2);
        std::thread::scope(|scope| -> Result<()> {
            let writer = scope.spawn(|| -> Result<_> {
                let change = fs::write(root.join("right"), "changed");
                ready.wait();
                change?;
                before.finish(root, reply(json!([["right", "write"]]), 1))
            });
            ready.wait();
            let reader = before.finish(root, reply(json!([["left", "read"]]), 1))?;
            assert_eq!(reader.observations, [observe(root, "left", Access::Read)?]);
            let output = writer.join().unwrap()?;
            let old = output
                .observations
                .iter()
                .find(|op| op.kind == Access::Read)
                .unwrap();
            assert_ne!(old, &observe(root, "right", Access::Read)?);
            let stale = before
                .finish(root, reply(json!([["right", "read"]]), 1))
                .unwrap_err();
            assert!(stale.to_string().contains("right"));
            Ok(())
        })
    }
}
