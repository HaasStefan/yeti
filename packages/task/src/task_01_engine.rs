mod dispatch;
mod evidence;
mod guest;
mod identity;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use fs2::FileExt;
use serde_json::{Value, json};

use crate::model::{Access, Attempt, Config, Event, Graph, Observation, Run, Task};
use crate::task_03_graph::{select, validate};
use crate::task_04_spy::{Execution, capture};
use crate::task_05_cache::{Cache, Pending};
use crate::task_05_history::{Store, redact};
use crate::task_06_schedule::{Reservation, can_retry};
pub use evidence::Evidence;
pub use identity::{GuestIdentity, Identities};

type Worker<'a> = dyn Fn(&Task, u32, u64) -> Result<Execution> + Sync + 'a;
type Capture<'a> = dyn Fn() -> Result<Box<Worker<'a>>> + 'a;

enum Launch {
    Execute,
    Replayed,
}

enum Outcome {
    Succeeded,
    Retry,
}

#[derive(Debug)]
pub struct RunFailure(String);

impl RunFailure {
    fn reason(graph: &Graph, error: &anyhow::Error) -> String {
        match error.downcast_ref::<Self>() {
            Some(failure) => failure.to_string(),
            None => redact(graph, &format!("{error:#}")),
        }
    }

    fn attempt(graph: &Graph, attempt: &Attempt, error: anyhow::Error) -> Self {
        let detail = format!("{error:#}");
        let tag = ["capture task inputs: TASK-04", "TASK-04"]
            .into_iter()
            .find(|tag| detail.starts_with(tag))
            .unwrap_or_default();
        let task = format!("task {} ", attempt.task_id);
        let message = redact(
            graph,
            &format!("{task}attempt {}: {detail}", attempt.attempt),
        );
        let task = redact(graph, &task);
        let label = format!("attempt {}: {tag}", attempt.attempt);
        let masked = format!("{task}{}", redact(graph, &label));
        match message.strip_prefix(&masked) {
            Some(rest) => Self(format!("{task}{label}{rest}")),
            None => Self(format!("{label} {message}")),
        }
    }
}

impl fmt::Display for RunFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RunFailure {}

pub fn run(
    root: &Path,
    state: &Path,
    config: &Config,
    graph: &Graph,
    targets: &[String],
) -> Result<Value> {
    run_batches(root, state, config, graph, targets, &|| {
        let batch = capture(root)?;
        Ok(Box::new(move |task, cpu, memory| {
            batch.execute(task, cpu, memory)
        }))
    })
}

fn revision(root: &Path) -> Result<String> {
    if !root.join(".git").try_exists()? {
        return Ok("unversioned".into());
    }
    let output = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "--verify", "--quiet", "HEAD"])
        .output()
        .context("read checkout revision; install git in the guest")?;
    if output.status.code() == Some(1) {
        return Ok("unborn".into());
    }
    ensure!(
        output.status.success(),
        "cannot read HEAD; check the checkout"
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn run_batches(
    root: &Path,
    state: &Path,
    config: &Config,
    graph: &Graph,
    targets: &[String],
    capture: &Capture<'_>,
) -> Result<Value> {
    run_monitored(root, state, config, graph, targets, capture, guest::detect)
}

fn run_monitored(
    root: &Path,
    state: &Path,
    config: &Config,
    graph: &Graph,
    targets: &[String],
    capture: &Capture<'_>,
    detect: fn() -> Result<Option<guest::Source>>,
) -> Result<Value> {
    ensure!(config.version == 1, "task settings version must be 1");
    config.validate()?;
    let mut graph = graph.clone();
    validate(&mut graph)?;
    let selected = select(&graph, targets)?;
    let keys = Identities::build(&graph)?;
    let store = Store::open(state)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(state.join("run.lock"))?;
    lock.try_lock_exclusive()
        .context("project busy; wait for the active run to finish")?;
    store.recover(&config.project)?;
    let cache = Cache::open_for(state, &config.project, root)?;
    let prior = cache.writers_for(&keys.weak)?;
    let revision = revision(root)?;
    let source = detect();
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    let clock = Instant::now();
    let run = Run {
        id: format!("{}-{}", now.as_nanos(), std::process::id()),
        project: config.project.clone(),
        revision,
        state: "running".into(),
        started_ms: now.as_millis().try_into()?,
        finished_ms: None,
        graph,
    };
    store.begin_with_signatures(&run, &keys.weak)?;
    let ((build, result), measured) = guest::monitor(source, &store, &run.id, clock, || {
        let mut build = Build {
            root,
            config,
            run: &run,
            clock,
            store: &store,
            cache,
            keys,
            evidence: Evidence::resolved(config, &run.graph, prior),
            pending: Vec::new(),
            done: BTreeSet::new(),
            retries: BTreeMap::new(),
        };
        let result = build.schedule(&selected, targets, capture);
        (build, result)
    });
    let (elapsed_ms, unavailable) = match measured {
        Ok(end) => (end, None),
        Err(error) => (
            clock.elapsed().as_millis() as u64,
            Some(redact(
                &run.graph,
                &format!("guest telemetry unavailable: {error:#}"),
            )),
        ),
    };
    let state = if result.is_ok() {
        "succeeded"
    } else {
        "failed"
    };
    let failure = result
        .err()
        .map(|error| RunFailure::reason(&run.graph, &error));
    let terminal = |kind, data| build.emit_at(None, None, elapsed_ms, kind, data);
    let telemetry = unavailable.as_ref().map_or(Ok(()), |reason| {
        terminal("guestResourceUnavailable", json!({"reason":reason}))
    });
    let event = terminal("finished", json!({"state":state,"reason":failure}));
    let finish = store.finish(&run.id, state, run.started_ms + elapsed_ms);
    if let Some(reason) = failure {
        let mut message = format!(
            "run {} failed: {reason}; inspect `yeti task logs {}`",
            run.id, run.id
        );
        for error in [telemetry, event, finish]
            .into_iter()
            .filter_map(Result::err)
        {
            let detail = redact(&run.graph, &format!("{error:#}"));
            message.push_str(&format!("; saving history failed: {detail}"));
        }
        bail!(RunFailure(message));
    }
    telemetry?;
    event?;
    finish?;
    let mut attempts = store.attempts(&run.id)?;
    for attempt in &mut attempts {
        attempt.stdout.clear();
        attempt.stderr.clear();
    }
    let warnings: Vec<_> = build
        .evidence
        .warnings
        .iter()
        .map(|s| redact(&run.graph, s))
        .chain(unavailable)
        .collect();
    let conditional: Vec<_> = build.keys.conditional.intersection(&build.done).collect();
    Ok(
        json!({"runId":run.id,"state":state,"attempts":attempts,"warnings":warnings,"conditional":conditional}),
    )
}

struct Build<'a> {
    root: &'a Path,
    config: &'a Config,
    run: &'a Run,
    clock: Instant,
    store: &'a Store,
    cache: Cache,
    keys: Identities,
    evidence: Evidence<'a>,
    pending: Vec<Pending>,
    done: BTreeSet<String>,
    retries: BTreeMap<String, u32>,
}

impl Build<'_> {
    fn elapsed(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    fn emit(
        &self,
        task: Option<&str>,
        attempt: Option<u32>,
        kind: &str,
        data: Value,
    ) -> Result<()> {
        self.emit_at(task, attempt, self.elapsed(), kind, data)
    }

    fn emit_at(
        &self,
        task: Option<&str>,
        attempt: Option<u32>,
        elapsed_ms: u64,
        kind: &str,
        data: Value,
    ) -> Result<()> {
        self.store.event(&Event {
            sequence: 0,
            run_id: self.run.id.clone(),
            task_id: task.map(String::from),
            attempt,
            elapsed_ms,
            kind: kind.into(),
            data,
        })?;
        Ok(())
    }

    fn event(&self, attempt: &Attempt, kind: &str, data: Value) -> Result<()> {
        self.emit(Some(&attempt.task_id), Some(attempt.attempt), kind, data)
    }

    fn attempt(&self, reservation: &Reservation) -> Attempt {
        Attempt {
            run_id: self.run.id.clone(),
            task_id: reservation.id.clone(),
            attempt: self
                .retries
                .get(&reservation.id)
                .copied()
                .unwrap_or_default()
                + 1,
            state: "running".into(),
            start_ms: self.elapsed(),
            end_ms: None,
            cpu_ms: 0,
            peak_kib: 0,
            cache: if self.config.cache_enabled() {
                "miss"
            } else {
                "bypass"
            }
            .into(),
            reason: None,
            exit_code: None,
            stdout: String::new(),
            stderr: String::new(),
        }
    }

    fn check(&mut self, attempt: &Attempt, observations: &[Observation]) -> Result<()> {
        self.evidence
            .check_local(&attempt.task_id, observations, |path, writer| {
                let key = self
                    .keys
                    .weak
                    .get(writer)
                    .context("producer left the graph")?;
                self.cache.verify_writer(self.root, path, key)
            })
    }

    fn prepare(
        &mut self,
        task: &Task,
        reservation: &Reservation,
        attempt: &mut Attempt,
    ) -> Result<Launch> {
        self.store.record(attempt)?;
        self.event(
            attempt,
            "assigned",
            json!({"cpu":reservation.cpu,"memoryMiB":reservation.memory_mib}),
        )?;
        let key = &self.keys.weak[&attempt.task_id];
        let hit = if self.config.cache_enabled() && attempt.attempt == 1 {
            self.cache.lookup(self.root, key)?
        } else {
            None
        };
        let reason = if hit.is_some() {
            attempt.cache = "hit".into();
            "verified observed inputs"
        } else if !self.config.cache_enabled() {
            "warning policy disables cache lookup and publication"
        } else if attempt.attempt > 1 {
            "retry with a larger reservation"
        } else {
            "no verified entry matches current inputs"
        };
        attempt.reason = Some(reason.into());
        self.store.record(attempt)?;
        self.event(
            attempt,
            "cache",
            json!({
                "decision":attempt.cache,"weak":key,"strong":hit.as_ref().map(|h| &h.strong),
                "reason":reason,"conditional":self.keys.conditional.contains(&attempt.task_id),
                "ignoreEnv":task.ignore_env,"ignorePaths":task.ignore_paths
            }),
        )?;
        if let Some(hit) = hit {
            self.check(attempt, &hit.observations)?;
            self.event(attempt, "replay", json!({"state":"running"}))?;
            self.cache.replay(self.root, &hit)?;
            if hit
                .observations
                .iter()
                .any(|o| matches!(o.kind, Access::Write | Access::Delete))
            {
                self.cache.remember(vec![hit.into_pending()])?;
            }
            self.event(attempt, "replay", json!({"state":"succeeded"}))?;
            return Ok(Launch::Replayed);
        }
        Ok(Launch::Execute)
    }

    fn measure(
        &self,
        reservation: &Reservation,
        attempt: &mut Attempt,
        output: &Execution,
    ) -> Result<()> {
        attempt.cpu_ms = output.cpu_ms;
        attempt.peak_kib = output.peak_kib;
        attempt.exit_code = Some(output.exit_code);
        let end = attempt.end_ms.context("missing task completion time")?;
        let emit = |elapsed, kind, data| {
            self.emit_at(
                Some(&attempt.task_id),
                Some(attempt.attempt),
                elapsed,
                kind,
                data,
            )
        };
        let tx = self.store.connection().unchecked_transaction()?;
        if !output.samples.is_empty() {
            let origin = output
                .sample_origin
                .checked_duration_since(self.clock)
                .context("resource samples precede this run")?
                .as_millis() as u64;
            for point in &output.samples {
                let elapsed = origin
                    .checked_add(point.elapsed_ms)
                    .filter(|ms| (attempt.start_ms..=end).contains(ms))
                    .context("resource sample outside the task attempt")?;
                emit(
                    elapsed,
                    "resource",
                    json!({"cpuMs":point.cpu_ms,"memoryKiB":point.memory_kib}),
                )?;
            }
        }
        emit(
            end,
            "sample",
            json!({"cpuMs":attempt.cpu_ms,"peakKiB":attempt.peak_kib}),
        )?;
        if output.resource_failure {
            emit(
                end,
                "resourceFailure",
                json!({"cpu":reservation.cpu,"memoryMiB":reservation.memory_mib}),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    fn accept(
        &mut self,
        task: &Task,
        reservation: &Reservation,
        attempt: &mut Attempt,
        output: Execution,
        allow_retry: bool,
    ) -> Result<Outcome> {
        attempt.stdout = output.stdout;
        attempt.stderr = output.stderr;
        let changed = output
            .observations
            .iter()
            .any(|obs| matches!(obs.kind, Access::Write | Access::Delete));
        if changed {
            self.cache.mark_stale(&task.id, &output.observations)?;
        }
        if output.resource_failure {
            ensure!(
                !changed,
                "resource limit after partial writes; clean the workspace before retrying"
            );
            ensure!(
                allow_retry && can_retry(self.config, reservation, attempt.attempt),
                "resource limit at {} CPU and {} MiB; increase capacity or maxRetries",
                reservation.cpu,
                reservation.memory_mib
            );
            return Ok(Outcome::Retry);
        }
        ensure!(
            output.exit_code == 0,
            "command failed with exit code {}",
            output.exit_code
        );
        self.check(attempt, &output.observations)?;
        if self.config.cache_enabled() || changed {
            let key = &self.keys.weak[&task.id];
            let entry = self
                .cache
                .stage_task(self.root, key, task, &output.observations)?;
            self.event(attempt, "staged", json!({"weak":key,"strong":entry.strong}))?;
            self.pending.push(entry);
        }
        Ok(Outcome::Succeeded)
    }

    fn complete(&mut self, mut attempt: Attempt, result: Result<Outcome>) -> Result<()> {
        let result = result.and_then(|outcome| {
            if matches!(outcome, Outcome::Succeeded) {
                self.evidence
                    .retire_obsolete(&self.cache, &attempt.task_id)?;
            }
            Ok(outcome)
        });
        attempt.end_ms.get_or_insert_with(|| self.elapsed());
        attempt.state = if matches!(result, Ok(Outcome::Succeeded)) {
            "succeeded"
        } else {
            "failed"
        }
        .into();
        if let Err(error) = &result {
            attempt.reason = Some(format!("{error:#}"));
        } else if matches!(result, Ok(Outcome::Retry)) {
            attempt.reason = Some("resource limit; retry with a larger reservation".into());
        }
        self.store.record(&attempt)?;
        self.event(
            &attempt,
            "completed",
            json!({
                "state":attempt.state,"exitCode":attempt.exit_code,"reason":attempt.reason
            }),
        )?;
        let outcome =
            result.map_err(|error| RunFailure::attempt(&self.run.graph, &attempt, error))?;
        if matches!(outcome, Outcome::Retry) {
            self.event(&attempt, "retry", json!({"reason":attempt.reason}))?;
            self.retries.insert(attempt.task_id, attempt.attempt);
        } else {
            self.done.insert(attempt.task_id);
        }
        Ok(())
    }
}
