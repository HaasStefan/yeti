use std::collections::BTreeMap;

use serde_json::{Value, json};
use yeti_ci::ci_01_contract::*;
use yeti_ci::ci_01_schedule::Scheduler;
use yeti_task::model::{Config, Graph, History};

pub fn run() -> RunKey {
    RunKey {
        scope: Scope {
            repo: "repo".into(),
            project: "app".into(),
        },
        snapshot: Snapshot {
            commit: "1".repeat(40),
            tree: "2".repeat(40),
        },
        run_id: "run-1".into(),
        graph_digest: "3".repeat(64),
    }
}

pub fn worker(id: &str, cpu: u32, memory_mib: u64, slots: u32) -> WorkerCaps {
    WorkerCaps {
        worker_id: id.into(),
        guest: GuestIdentity {
            image: "a".repeat(64),
            tools: "b".repeat(64),
            fspy: "c".repeat(64),
            kernel: "6.18.0".into(),
            arch: "x86_64".into(),
            workspace: "/workspace".into(),
        },
        capacity: Capacity {
            cpu,
            memory_mib,
            slots,
        },
    }
}

pub struct Fixture {
    pub graph: Graph,
    pub config: Config,
    pub ci: CiConfig,
    pub history: BTreeMap<String, History>,
    pub local: WorkerCaps,
}

impl Fixture {
    pub fn new(tasks: Value) -> Self {
        Self {
            graph: serde_json::from_value(json!({"version":1,"tasks":tasks})).unwrap(),
            config: serde_json::from_value(json!({
                "version":1,"project":"app","cpu":4,"memoryMiB":1024,"maxParallelism":2
            }))
            .unwrap(),
            ci: CiConfig::parse(br#"{"version":1,"reserveCpu":1,"reserveMemoryMiB":128}"#).unwrap(),
            history: BTreeMap::new(),
            local: worker("local", 3, 384, 2),
        }
    }

    pub fn start(self) -> Scheduler {
        Scheduler::new(
            run(),
            self.graph,
            self.config,
            self.ci,
            self.history,
            self.local,
            100,
        )
        .unwrap()
    }
}

pub fn success(key: &AttemptKey) -> Completion {
    Completion {
        key: key.clone(),
        stage: Some(BlobRef::new(b"verified stage")),
        ..Completion::default()
    }
}
