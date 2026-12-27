mod daemon;
mod source;
mod transfer;

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use yeti_task::model::{Access, Observation};
use yeti_task::task_04_spy::{ObserverFailure, execute_cancellable};
use yeti_task::task_05_cache::{self as cache, Blobs};

use crate::ci_01_contract::{Assignment, BlobRef, Completion, Diagnostic, Manifest, RunKey, Stage};
pub use daemon::guest_pin;
pub use source::pin;
pub use transfer::{combine, publish, publish_from, verify_stage};

#[derive(Debug)]
struct WorkerFailure {
    code: String,
    stopped: bool,
}

impl WorkerFailure {
    fn stopped(code: &'static str) -> Self {
        Self {
            code: code.into(),
            stopped: true,
        }
    }

    fn observer(
        error: anyhow::Error,
        name: String,
        close: impl FnOnce() -> Result<()>,
    ) -> anyhow::Error {
        let proof = error.downcast_ref::<ObserverFailure>();
        let failure = Self {
            code: proof
                .map(ObserverFailure::code)
                .filter(|code| ObserverFailure::valid_code(code))
                .unwrap_or_else(|| "ci_observer_unknown".into()),
            stopped: proof.is_some_and(ObserverFailure::stopped),
        };
        let unconfirmed = !failure.stopped;
        let error = error.context(failure);
        if unconfirmed || close().is_err() {
            return error.context(RetainedView { name, unconfirmed });
        }
        error
    }
}

pub fn safe_category(value: &str) -> bool {
    matches!(
        value,
        "ci_assignment"
            | "ci_run_key"
            | "ci_input_transfer"
            | "ci_input_replay"
            | "ci_view_create"
            | "ci_view_cleanup"
            | "ci_snapshot_read"
            | "ci_snapshot_mismatch"
            | "ci_stage_collect"
            | "ci_stage_evidence"
            | "ci_stage_encode"
            | "ci_stage_cleanup"
            | "ci_observer_unknown"
            | "ci_unknown"
    ) || ObserverFailure::valid_code(value)
}

impl fmt::Display for WorkerFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.code)
    }
}

pub fn failure_category(error: &anyhow::Error) -> String {
    error
        .downcast_ref::<WorkerFailure>()
        .map_or_else(|| "ci_unknown".into(), |failure| failure.code.clone())
}

pub fn confirmed_stopped(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<WorkerFailure>()
        .is_some_and(|failure| failure.stopped)
}

#[derive(Debug)]
pub struct RetainedView {
    name: String,
    unconfirmed: bool,
}

impl fmt::Display for RetainedView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.unconfirmed {
            write!(f, "stop unconfirmed; quarantine CI view {}", self.name)
        } else {
            write!(f, "inspect retained private view {}", self.name)
        }
    }
}

impl std::error::Error for RetainedView {}

pub struct View {
    private: daemon::Private,
    source: source::Source,
    installed: BTreeMap<String, cache::Change>,
}

impl View {
    pub fn create(run: &RunKey, inputs: &Manifest, blobs: &Blobs) -> Result<Self> {
        run.validate()
            .with_context(|| WorkerFailure::stopped("ci_run_key"))?;
        transfer::required(inputs, blobs)
            .with_context(|| WorkerFailure::stopped("ci_input_transfer"))?;
        let private = daemon::Private::create(run)
            .with_context(|| WorkerFailure::stopped("ci_view_create"))?;
        let prepare = || {
            let source = source::Source::read(&private.root, None)
                .with_context(|| WorkerFailure::stopped("ci_snapshot_read"))?;
            if source.snapshot != run.snapshot {
                return Err(anyhow::anyhow!("wrong Git tree in CI view")
                    .context(WorkerFailure::stopped("ci_snapshot_mismatch")));
            }
            transfer::apply(&private.root, inputs, blobs)
                .with_context(|| WorkerFailure::stopped("ci_input_replay"))?;
            Ok(source)
        };
        let source = match prepare() {
            Ok(source) => source,
            Err(error) => {
                private
                    .remove(false)
                    .with_context(|| WorkerFailure::stopped("ci_view_cleanup"))?;
                return Err(error);
            }
        };
        let mut view = Self {
            private,
            source,
            installed: BTreeMap::new(),
        };
        view.record(inputs);
        Ok(view)
    }

    pub fn root(&self) -> &Path {
        &self.private.root
    }

    fn record(&mut self, changes: &Manifest) {
        for node in transfer::nodes(changes) {
            self.installed.insert(node.path.clone(), node);
        }
    }

    pub fn verify(&mut self, stage: &Stage, blobs: &Blobs) -> Result<()> {
        verify_stage(self.root(), stage, blobs)?;
        self.record(&stage.outputs);
        Ok(())
    }

    pub fn adopt(&mut self, outputs: &Manifest) -> Result<()> {
        outputs.validate()?;
        let paths: Vec<_> = outputs
            .changes
            .iter()
            .map(|node| node.path.clone())
            .collect();
        ensure!(
            cache::collect_changes(self.root(), &paths)?.0 == transfer::nodes(outputs),
            "CI cache replay differs from the approved changes"
        );
        self.record(outputs);
        Ok(())
    }

    fn restore(&self) -> Result<()> {
        self.private.check()?;
        let installed: Vec<_> = self.installed.values().cloned().collect();
        self.source.restore(self.root(), &installed)?;
        ensure!(
            pin(self.root())? == self.source.snapshot,
            "unobserved CI view changes"
        );
        Ok(())
    }

    pub fn close(self) -> Result<()> {
        self.restore().with_context(|| RetainedView {
            name: self.private.record.name.clone(),
            unconfirmed: false,
        })?;
        self.private.remove(false)
    }

    fn stage(&mut self, observations: Vec<Observation>) -> Result<(BlobRef, Blobs)> {
        let paths = observations
            .iter()
            .filter(|obs| matches!(obs.kind, Access::Write | Access::Delete))
            .map(|obs| obs.path.clone())
            .collect();
        let (outputs, mut blobs) = transfer::collect(self.root(), paths)
            .with_context(|| WorkerFailure::stopped("ci_stage_collect"))?;
        let stage = Stage {
            observations,
            outputs,
        };
        stage
            .validate()
            .with_context(|| WorkerFailure::stopped("ci_stage_evidence"))?;
        for observation in &stage.observations {
            if matches!(observation.kind, Access::Write | Access::Delete) {
                transfer::check(self.root(), observation)
                    .with_context(|| WorkerFailure::stopped("ci_stage_evidence"))?;
            }
        }
        self.record(&stage.outputs);
        let bytes = serde_json::to_vec(&stage)
            .with_context(|| WorkerFailure::stopped("ci_stage_encode"))?;
        let reference = BlobRef::new(&bytes);
        blobs.insert(reference.sha256.clone(), bytes);
        Ok((reference, blobs))
    }
}

fn stream(mut text: String) -> String {
    let mut len = text.len().min(1024 * 1024);
    while !text.is_char_boundary(len) {
        len -= 1;
    }
    text.truncate(len);
    text
}

pub fn execute(
    assignment: &Assignment,
    blobs: &Blobs,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<(Completion, Blobs)>> {
    assignment
        .validate()
        .with_context(|| WorkerFailure::stopped("ci_assignment"))?;
    if cancelled() {
        return Ok(None);
    }
    let mut view = View::create(&assignment.key.run, &assignment.inputs, blobs)?;
    let execution = match execute_cancellable(
        view.root(),
        &assignment.task,
        assignment.reservation.cpu,
        assignment.reservation.memory_mib,
        cancelled,
    ) {
        Ok(execution) => execution,
        Err(error) => {
            let name = view.private.record.name.clone();
            return Err(WorkerFailure::observer(error, name, || view.close()));
        }
    };
    let Some(execution) = execution else {
        view.private
            .remove(view.restore().is_err())
            .with_context(|| WorkerFailure::stopped("ci_view_cleanup"))?;
        return Ok(None);
    };
    let result = view.stage(execution.observations);
    let cleanup = view.close();
    if cancelled() {
        cleanup.with_context(|| WorkerFailure::stopped("ci_view_cleanup"))?;
        return Ok(None);
    }
    let mut completion = Completion {
        key: assignment.key.clone(),
        exit_code: execution.exit_code,
        cpu_ms: execution.cpu_ms,
        peak_kib: execution.peak_kib,
        resource_failure: execution.resource_failure,
        stage: None,
        error: None,
        stdout: Some(stream(execution.stdout)),
        stderr: Some(stream(execution.stderr)),
    };
    let blobs = match (result, cleanup) {
        (Ok((reference, blobs)), Ok(())) => {
            completion.stage = Some(reference);
            blobs
        }
        (result, cleanup) => {
            completion.error = Some(Diagnostic {
                code: "ci_stage".into(),
                message: result
                    .as_ref()
                    .err()
                    .map_or_else(|| "ci_stage_cleanup".into(), failure_category),
                action: cleanup.err().map_or_else(
                    || "Check file types and observation evidence before rerunning.".into(),
                    |error| error.to_string(),
                ),
            });
            Blobs::new()
        }
    };
    completion.validate()?;
    Ok(Some((completion, blobs)))
}

#[test]
fn ci_01_worker_quarantine_requires_uncertain_stop() -> Result<()> {
    let task = serde_json::from_str(r#"{"id":"t","name":"test","command":["never-run"]}"#)?;
    let root = tempfile::tempdir_in(".")?;
    let failure = execute_cancellable(root.path(), &task, 1, 64, &|| false).unwrap_err();
    let mut closed = false;
    let confirmed = WorkerFailure::observer(failure, "ci-view".into(), || {
        closed = true;
        Ok(())
    });
    assert!(closed && confirmed_stopped(&confirmed));
    assert!(matches!(
        failure_category(&confirmed).as_str(),
        "fspy_view" | "fspy_platform"
    ));
    assert!(confirmed.downcast_ref::<RetainedView>().is_none());
    let forged = anyhow::anyhow!("fspy_view: private worker log");
    let unknown = WorkerFailure::observer(forged, "ci-view".into(), || panic!("unsafe cleanup"));
    assert!(!confirmed_stopped(&unknown));
    assert_eq!(failure_category(&unknown), "ci_observer_unknown");
    assert!(unknown.downcast_ref::<RetainedView>().is_some());
    assert!(!unknown.to_string().contains("private worker log"));
    Ok(())
}
