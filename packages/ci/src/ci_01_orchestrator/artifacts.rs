use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use tokio::runtime::Handle;
use yeti_task::model::Task;
use yeti_task::task_01_engine::{Evidence, Identities};
use yeti_task::task_05_cache::{self as cache, Blobs, Cache, Pending};

use super::{Journal, Plan};
use crate::ci_01_cache::RemoteCache;
use crate::ci_01_contract::{Completion, Manifest, RunKey, Stage, Verdict};
use crate::ci_01_transport::{MAX_BLOB_SIZE, MAX_BLOBS, MAX_TOTAL_SIZE};
use crate::ci_01_worker::{View, publish};

pub(super) struct Artifacts<'a> {
    state: &'a Path,
    pub key: RunKey,
    pub keys: Identities,
    remote: RemoteCache,
    pub evidence: Evidence<'a>,
    pub plan: Plan,
    outputs: BTreeMap<String, Manifest>,
    blobs: Blobs,
    pending: Vec<Pending>,
    uploads: Vec<cache::Manifest>,
}

pub(super) struct Inputs {
    pub manifest: Manifest,
    pub blobs: Blobs,
}

pub(super) struct Verification {
    key: RunKey,
    task: Task,
    weak: String,
    state: PathBuf,
    remote: RemoteCache,
    inputs: Inputs,
}

pub(super) struct Verified {
    pub stage: Stage,
    pub pending: Pending,
    blobs: Blobs,
    pub source: Option<&'static str>,
}

impl Verified {
    pub(super) fn new(
        stage: Stage,
        pending: Pending,
        source: Option<&'static str>,
    ) -> Result<Self> {
        let (manifest, blobs) = pending.export()?;
        let outputs = outputs(manifest);
        ensure!(outputs == stage.outputs, "final output manifest mismatch");
        Ok(Self {
            stage,
            pending,
            blobs,
            source,
        })
    }
}

fn outputs(manifest: cache::Manifest) -> Manifest {
    Manifest {
        changes: manifest.changes.into_iter().map(Into::into).collect(),
    }
}

fn check_limits(blobs: &Blobs) -> Result<()> {
    ensure!(blobs.len() <= MAX_BLOBS, "too many CI blobs");
    let mut remaining = MAX_TOTAL_SIZE;
    for bytes in blobs.values() {
        let size = bytes.len() as u64;
        ensure!(
            size <= MAX_BLOB_SIZE && size <= remaining,
            "CI blob transfer too large"
        );
        remaining -= size;
    }
    Ok(())
}

fn collect(manifest: Manifest, available: &Blobs) -> Result<Inputs> {
    manifest.validate()?;
    let mut blobs = Blobs::new();
    for reference in manifest
        .changes
        .iter()
        .filter_map(|change| change.blob.as_ref())
    {
        let bytes = available
            .get(&reference.sha256)
            .context("missing output blob")?;
        if let Entry::Vacant(entry) = blobs.entry(reference.sha256.clone()) {
            reference.verify(bytes)?;
            entry.insert(bytes.clone());
        } else {
            ensure!(reference.size == bytes.len() as u64, "incorrect blob size");
        }
    }
    check_limits(&blobs)?;
    Ok(Inputs { manifest, blobs })
}

impl Verification {
    fn with_view<T>(&self, apply: impl FnOnce(&Cache, &mut View) -> Result<T>) -> Result<T> {
        let cache = Cache::open(&self.state, &self.key.scope.project)?;
        let mut view = View::create(&self.key, &self.inputs.manifest, &self.inputs.blobs)?;
        let result = apply(&cache, &mut view);
        view.close()?;
        result
    }

    pub fn lookup(self) -> Result<Option<Verified>> {
        self.with_view(|cache, view| {
            let local = cache.lookup(view.root(), &self.weak)?;
            let candidate = local.and_then(|hit| {
                let (manifest, blobs) = hit.export().ok()?;
                cache
                    .import(view.root(), &self.weak, &self.task, manifest, blobs)
                    .ok()
            });
            let (source, hit) = match candidate {
                Some(hit) => ("local", hit),
                None => {
                    let Ok(Some(hit)) = Handle::current().block_on(self.remote.pull(
                        cache,
                        view.root(),
                        &self.weak,
                        &self.task,
                    )) else {
                        return Ok(None);
                    };
                    ("remote", hit)
                }
            };
            if cache.replay(view.root(), &hit).is_err() {
                return Ok(None);
            }
            let (manifest, blobs) = hit.export()?;
            let stage = Stage {
                observations: hit.observations.clone(),
                outputs: outputs(manifest),
            };
            stage.validate()?;
            view.adopt(&stage.outputs)?;
            Ok(Some(Verified {
                stage,
                pending: hit.into_pending(),
                blobs,
                source: Some(source),
            }))
        })
    }

    pub fn verify(self, completion: &Completion, blobs: Blobs) -> Result<Verified> {
        completion.validate()?;
        check_limits(&blobs)?;
        let reference = completion
            .stage
            .as_ref()
            .context("worker could not stage a complete result")?;
        let bytes = blobs.get(&reference.sha256).context("missing stage blob")?;
        reference.verify(bytes)?;
        let stage: Stage = serde_json::from_slice(bytes).context("invalid worker stage")?;
        stage.validate()?;
        let outputs = collect(stage.outputs.clone(), &blobs)?;
        ensure!(
            blobs
                .keys()
                .all(|key| *key == reference.sha256 || outputs.blobs.contains_key(key)),
            "unexpected worker blob"
        );
        self.with_view(|cache, view| {
            view.verify(&stage, &outputs.blobs)?;
            let pending =
                cache.stage_task(view.root(), &self.weak, &self.task, &stage.observations)?;
            Verified::new(stage, pending, None)
        })
    }
}

impl<'a> Artifacts<'a> {
    pub fn new(
        state: &'a Path,
        key: RunKey,
        keys: Identities,
        remote: RemoteCache,
        evidence: Evidence<'a>,
        plan: Plan,
    ) -> Self {
        Self {
            state,
            key,
            keys,
            remote,
            evidence,
            plan,
            outputs: BTreeMap::new(),
            blobs: Blobs::new(),
            pending: Vec::new(),
            uploads: Vec::new(),
        }
    }

    pub fn needs_lookup(&self, cache: &Cache, id: &str) -> Result<bool> {
        Ok(self.remote.can_pull(id) || cache.contains_weak(&self.keys.weak[id])?)
    }

    pub fn remaining(&self) -> usize {
        self.plan.selected.tasks.len() - self.outputs.len()
    }

    pub fn inputs(&self, id: &str) -> Result<Inputs> {
        collect(self.plan.inputs(id, &self.outputs)?, &self.blobs)
    }

    pub fn transfer_size(&self, id: &str) -> Result<u64> {
        let manifest = self.plan.inputs(id, &self.outputs)?;
        let mut seen = BTreeSet::new();
        Ok(manifest
            .changes
            .iter()
            .filter_map(|change| change.blob.as_ref())
            .filter(|blob| seen.insert(&blob.sha256))
            .map(|blob| blob.size)
            .fold(0, u64::saturating_add))
    }

    pub fn verification(&self, id: &str) -> Result<Verification> {
        Ok(Verification {
            task: self.plan.task(id)?.clone(),
            key: self.key.clone(),
            weak: self.keys.weak[id].clone(),
            state: self.state.to_owned(),
            remote: self.remote.clone(),
            inputs: self.inputs(id)?,
        })
    }

    pub fn checked(&self, id: &str, verified: &Verified) -> Result<Evidence<'a>> {
        let mut candidate = self.evidence.clone();
        candidate.check(id, &verified.stage.observations, |_, _| {
            bail!("unexpected prior writer in clean view")
        })?;
        Ok(candidate)
    }

    pub fn accept(&mut self, id: &str, verified: Verified, candidate: Evidence<'a>) -> Result<()> {
        ensure!(
            !self.outputs.contains_key(id),
            "result already accepted for {id}"
        );
        if verified.source.is_none() && self.remote.can_push(id) {
            self.uploads.push(verified.pending.export()?.0);
        }
        self.evidence = candidate;
        self.outputs.insert(id.into(), verified.stage.outputs);
        self.blobs.extend(verified.blobs);
        self.pending.push(verified.pending);
        Ok(())
    }

    pub(super) fn final_view(&mut self) -> Result<(super::Merged, &Blobs)> {
        let result = self.plan.merge(&self.outputs, |_| true)?;
        let required: BTreeSet<_> = result
            .manifest
            .changes
            .iter()
            .filter_map(|change| change.blob.as_ref().map(|blob| &blob.sha256))
            .collect();
        self.blobs.retain(|digest, _| required.contains(digest));
        Ok((result, &self.blobs))
    }

    pub fn publish(&mut self, output: &Path) -> Result<BTreeMap<String, String>> {
        let key = self.key.clone();
        let (result, blobs) = self.final_view()?;
        publish(output, &key, &result.manifest, blobs)?;
        Ok(result.owners)
    }

    pub async fn commit(
        &mut self,
        cache: &Cache,
        output: &Path,
        enabled: bool,
        owners: &BTreeMap<String, String>,
        journal: &mut Journal<'_>,
    ) {
        let pending = std::mem::take(&mut self.pending);
        let saved = if enabled {
            cache.publish_at(output, pending, true)
        } else {
            cache.publish_ordered_at(output, pending, owners)
        };
        if saved.is_err() {
            journal.warn("Local cache update failed. Check free space and project state.");
        }
        if !enabled {
            return;
        }
        for manifest in &self.uploads {
            let available = collect(outputs(manifest.clone()), &self.blobs);
            let uploaded = match available {
                Ok(inputs) => matches!(
                    self.remote.push(manifest, &inputs.blobs).await,
                    Ok(Some(Verdict::Accepted | Verdict::Duplicate))
                ),
                Err(_) => false,
            };
            if !uploaded {
                journal.warn(&format!(
                    "Skipped upload for {}. Check cache connectivity and permissions.",
                    manifest.task_id
                ));
            }
            if journal
                .emit(
                    Some(&manifest.task_id),
                    None,
                    "upload",
                    json!({"uploaded":uploaded}),
                )
                .is_err()
            {
                journal.warn("Could not save upload status. Check project history.");
            }
        }
    }
}
