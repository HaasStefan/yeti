mod artifacts;
mod engine;
mod journal;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use fs2::FileExt;
use serde_json::Value;
use yeti_task::model::{Attempt, Graph, Policy, Run, Task};
use yeti_task::task_01_engine::{Evidence, GuestIdentity, Identities};
use yeti_task::task_03_graph::{load_isolated, select, validate};
use yeti_task::task_05_cache::{Blobs, Cache};
use yeti_task::task_05_history::Store;

use crate::ci_01_cache::RemoteCache;
use crate::ci_01_contract::{BlobRef, CiConfig, Manifest, RunKey, Scope, WorkerCaps};
use crate::ci_01_schedule::{Scheduler, capacity};
use crate::ci_01_worker::{View, combine, guest_pin};

use artifacts::Artifacts;
use engine::Engine;
use journal::Journal;

const LEASE_MS: u64 = 30_000;

pub struct Plan {
    graph_digest: String,
    selected: Graph,
    order: Vec<String>,
    double_write: Policy,
}

struct Merged {
    manifest: Manifest,
    owners: BTreeMap<String, String>,
}

impl Plan {
    pub fn resolve(mut graph: Graph, ci: &CiConfig, targets: &[String]) -> Result<Self> {
        validate(&mut graph)?;
        Self::resolved(&graph, ci, targets)
    }

    fn resolved(graph: &Graph, ci: &CiConfig, targets: &[String]) -> Result<Self> {
        ci.validate_tasks(graph)?;
        let selected = select(graph, targets)?;
        let mut seen = BTreeSet::new();
        let mut order = Vec::new();
        let tasks: BTreeMap<_, _> = selected.tasks.iter().map(|task| (&task.id, task)).collect();
        for root in &selected.tasks {
            let mut stack = vec![(root, false)];
            while let Some((task, visited)) = stack.pop() {
                if visited {
                    order.push(task.id.clone());
                } else if seen.insert(&task.id) {
                    stack.push((task, true));
                    stack.extend(task.deps.iter().rev().map(|dep| (tasks[dep], false)));
                }
            }
        }
        Ok(Self {
            graph_digest: BlobRef::new(&serde_json::to_vec(graph)?).sha256,
            selected,
            order,
            double_write: Policy::Error,
        })
    }

    pub fn with_double_write(mut self, policy: Policy) -> Self {
        self.double_write = policy;
        self
    }

    pub fn graph_digest(&self) -> &str {
        &self.graph_digest
    }

    pub fn selected(&self) -> &Graph {
        &self.selected
    }

    fn task(&self, id: &str) -> Result<&Task> {
        self.selected
            .tasks
            .binary_search_by_key(&id, |task| task.id.as_str())
            .map(|index| &self.selected.tasks[index])
            .map_err(|_| anyhow::anyhow!("task {id} is not in this run"))
    }

    fn predecessors(&self, id: &str) -> Result<BTreeSet<&String>> {
        let mut stack: Vec<_> = self.task(id)?.deps.iter().collect();
        let mut seen = BTreeSet::new();
        while let Some(dep) = stack.pop() {
            if seen.insert(dep) {
                stack.extend(&self.task(dep)?.deps);
            }
        }
        Ok(seen)
    }

    pub fn inputs(&self, id: &str, outputs: &BTreeMap<String, Manifest>) -> Result<Manifest> {
        let predecessors = self.predecessors(id)?;
        if predecessors.is_empty() {
            return Ok(Manifest::default());
        }
        Ok(self
            .merge(outputs, |key| predecessors.contains(key))?
            .manifest)
    }

    pub fn critical_chain_ms(&self, attempts: &[Attempt]) -> u64 {
        self.timed_chain(attempts, &BTreeMap::new())
    }

    fn timed_chain(&self, attempts: &[Attempt], misses: &BTreeMap<String, u64>) -> u64 {
        let mut durations = BTreeMap::new();
        for attempt in attempts {
            if let Some(end) = attempt.end_ms {
                let total = durations
                    .entry(attempt.task_id.as_str())
                    .or_insert_with(|| misses.get(&attempt.task_id).copied().unwrap_or_default());
                *total = total.saturating_add(end.saturating_sub(attempt.start_ms));
            }
        }
        let mut chains = BTreeMap::new();
        for id in &self.order {
            let task = self.task(id).expect("validated task");
            let longest = task
                .deps
                .iter()
                .map(|dep| chains[dep])
                .max()
                .unwrap_or_default();
            let duration = durations.get(id.as_str()).copied().unwrap_or_default();
            chains.insert(id, duration.saturating_add(longest));
        }
        chains.into_values().max().unwrap_or_default()
    }

    fn merge(
        &self,
        outputs: &BTreeMap<String, Manifest>,
        include: impl Fn(&String) -> bool,
    ) -> Result<Merged> {
        let mut owners = BTreeMap::new();
        let mut ordered = Vec::new();
        for id in self.order.iter().filter(|id| include(id)) {
            let manifest = outputs
                .get(id)
                .with_context(|| format!("missing result for {id}"))?;
            manifest.validate()?;
            let mut ancestors = None;
            for change in &manifest.changes {
                if let Some(prior) = owners.insert(&change.path, id) {
                    ensure!(
                        self.double_write == Policy::Warn,
                        "double write at {}: {prior} and {id}; assign one writer",
                        change.path
                    );
                    if ancestors.is_none() {
                        ancestors = Some(self.predecessors(id)?);
                    }
                    ensure!(
                        ancestors.as_ref().is_some_and(|deps| deps.contains(prior)),
                        "unordered writers at {}: {prior} and {id}; declare a dependency or assign one writer",
                        change.path
                    );
                }
                ordered.push((id, change));
            }
        }
        let changes = ordered
            .into_iter()
            .filter(|(id, change)| owners[&change.path] == *id)
            .map(|(_, change)| change.clone())
            .collect();
        let manifest = combine(&[&Manifest { changes }]).map_err(|error| {
            let writers = owners
                .values()
                .map(|id| id.as_str())
                .collect::<BTreeSet<_>>();
            anyhow::anyhow!(
                "{error}; writers: {}; use compatible parent directories and unique output paths",
                writers.into_iter().collect::<Vec<_>>().join(", ")
            )
        })?;
        Ok(Merged {
            manifest,
            owners: owners
                .into_iter()
                .map(|(path, task)| (path.clone(), task.clone()))
                .collect(),
        })
    }
}

fn project_lock(state: &Path) -> Result<File> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(state.join("run.lock"))?;
    file.try_lock_exclusive()
        .context("project busy; wait for the active run to finish")?;
    Ok(file)
}

pub async fn orchestrate(
    root: &Path,
    state: &Path,
    scope: Scope,
    ci: CiConfig,
    targets: &[String],
) -> Result<Value> {
    let clock = Instant::now();
    let started_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?;
    scope.validate()?;
    ensure!(
        state.is_absolute() && state.to_str().is_some(),
        "use an absolute UTF-8 CI state directory"
    );
    let guest = GuestIdentity::detect()?;
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce)?;
    let mut key = RunKey {
        snapshot: guest_pin(root, &scope.repo)?,
        scope,
        run_id: format!("ci-{:032x}", u128::from_le_bytes(nonce)),
        graph_digest: "0".repeat(64),
    };
    let store = Store::open(state)?;
    let _guard = project_lock(state)?;
    let destination = state.join("results");
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&destination)?;
    ensure!(
        destination.symlink_metadata()?.is_dir(),
        "expected a private results directory"
    );
    let output = destination.join(&key.run_id);
    let resolver = View::create(&key, &Manifest::default(), &Blobs::new())?;
    let resolved = (|| {
        let path = resolver.root().join(".yeti/ci.json");
        ensure!(
            path.symlink_metadata()?.is_file() && CiConfig::parse(&fs::read(path)?)? == ci,
            "CI settings changed; retry from a clean checkout"
        );
        load_isolated(resolver.root())
    })();
    resolver.close()?;
    let (config, graph) = resolved?;
    ensure!(
        config.project == key.scope.project,
        "project changed; start with a clean checkout"
    );
    let plan = Plan::resolved(&graph, &ci, targets)?.with_double_write(config.double_write);
    key.graph_digest.clone_from(&plan.graph_digest);
    key.validate()?;
    let keys = Identities::for_guest(&graph, &guest)?;
    let run = Run {
        id: key.run_id.clone(),
        project: config.project.clone(),
        revision: key.snapshot.commit.clone(),
        state: "running".into(),
        started_ms,
        finished_ms: None,
        graph,
    };
    let cache = Cache::open(state, &run.project)?;
    let evidence = Evidence::new(&config, &run.graph, BTreeMap::new())?;
    store.recover(&run.project)?;
    let history = store.history_for(&run.project, &keys.weak)?;
    let local = WorkerCaps {
        worker_id: "local".into(),
        guest,
        capacity: capacity(&config)?,
    };
    let scheduler = Scheduler::new(
        key.clone(),
        plan.selected.clone(),
        config.clone(),
        ci.clone(),
        history,
        local.clone(),
        LEASE_MS,
    )?;
    let remote = RemoteCache::from_env(key.scope.clone(), &ci, !config.cache_enabled());
    let artifacts = Artifacts::new(state, key, keys, remote, evidence, plan);
    store.begin_with_signatures(&run, &artifacts.keys.weak)?;
    let mut journal = Journal::new(&store, &run, clock);
    let mut engine = Engine::new(&config, &cache, scheduler, artifacts, &mut journal);
    let outcome = engine.run(local).await;
    let mut results = engine.into_artifacts();
    let outcome = outcome.and_then(|()| {
        ensure!(
            guest_pin(root, &results.key.scope.repo)? == results.key.snapshot,
            "source changed; retry from a clean checkout"
        );
        results.publish(&output)
    });
    if let Ok(owners) = &outcome {
        results
            .commit(
                &cache,
                &output,
                config.cache_enabled(),
                owners,
                &mut journal,
            )
            .await;
    }
    Ok(journal.finish(&results, outcome.map(|_| ()), output))
}
