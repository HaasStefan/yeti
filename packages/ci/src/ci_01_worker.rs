mod daemon;
mod source;
mod transfer;

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use yeti_task::model::{Access, Observation};
use yeti_task::task_04_spy::execute_cancellable;
use yeti_task::task_05_cache::{self as cache, Blobs};

use crate::ci_01_contract::{Assignment, BlobRef, Completion, Diagnostic, Manifest, RunKey, Stage};
pub use daemon::guest_pin;
pub use source::pin;
pub use transfer::{combine, publish, publish_from, verify_stage};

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
        run.validate()?;
        transfer::required(inputs, blobs)?;
        let private = daemon::Private::create(run)?;
        let prepare = || {
            let source = source::Source::read(&private.root, None)?;
            ensure!(source.snapshot == run.snapshot, "wrong Git tree in CI view");
            transfer::apply(&private.root, inputs, blobs)?;
            Ok(source)
        };
        let source = match prepare() {
            Ok(source) => source,
            Err(error) => {
                private.remove(false)?;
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
        let (outputs, mut blobs) = transfer::collect(self.root(), paths)?;
        let stage = Stage {
            observations,
            outputs,
        };
        stage.validate()?;
        for observation in &stage.observations {
            if matches!(observation.kind, Access::Write | Access::Delete) {
                transfer::check(self.root(), observation)?;
            }
        }
        self.record(&stage.outputs);
        let bytes = serde_json::to_vec(&stage)?;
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
    assignment.validate()?;
    if cancelled() {
        return Ok(None);
    }
    let mut view = View::create(&assignment.key.run, &assignment.inputs, blobs)?;
    let execution = execute_cancellable(
        view.root(),
        &assignment.task,
        assignment.reservation.cpu,
        assignment.reservation.memory_mib,
        cancelled,
    )
    .with_context(|| RetainedView {
        name: view.private.record.name.clone(),
        unconfirmed: true,
    })?;
    let Some(execution) = execution else {
        view.private.remove(view.restore().is_err())?;
        return Ok(None);
    };
    let result = view.stage(execution.observations);
    let cleanup = view.close();
    if cancelled() {
        cleanup?;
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
        (_, cleanup) => {
            completion.error = Some(Diagnostic {
                code: "ci_stage".into(),
                message: "Cannot verify CI outputs or restore the private view.".into(),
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
