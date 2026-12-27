use std::collections::{BTreeMap, BTreeSet};

use yeti_task::model::{Config, Graph, History, Policy, Task};
use yeti_task::task_06_schedule::{Reservation, can_retry, choose, release};

fn config() -> Config {
    Config {
        version: 1,
        project: "test".into(),
        cpu: 2,
        memory_mib: 2,
        max_parallelism: 2,
        max_retries: 1,
        missing_dependency: Policy::Error,
        double_write: Policy::Error,
    }
}

fn graph(n: usize) -> Graph {
    let tasks = (0..n)
        .map(|i| Task {
            id: i.to_string(),
            name: "test".into(),
            command: vec!["true".into()],
            cwd: ".".into(),
            env: BTreeMap::new(),
            deps: Vec::new(),
            package: None,
            kind: None,
            tags: Vec::new(),
            labels: BTreeMap::new(),
            cpu: Some(1),
            memory_mib: Some(1),
            weight: 1,
            priority: 0,
            ignore_env: Vec::new(),
            ignore_paths: Vec::new(),
        })
        .collect();
    Graph { version: 1, tasks }
}

fn run(
    graph: &Graph,
    config: &Config,
    history: &BTreeMap<String, History>,
) -> anyhow::Result<Vec<Reservation>> {
    choose(
        graph,
        config,
        &BTreeSet::new(),
        &[],
        history,
        &BTreeMap::new(),
    )
}

fn reservation(id: &str, cpu: u32, memory_mib: u64) -> Reservation {
    Reservation {
        id: id.into(),
        cpu,
        memory_mib,
    }
}

#[test]
fn task_06_history_weights_overrides_and_limits() {
    let mut g = graph(1);
    let mut cfg = config();
    cfg.cpu = 7;
    cfg.memory_mib = 17;
    g.tasks[0].cpu = None;
    g.tasks[0].memory_mib = None;
    assert_eq!(
        run(&g, &cfg, &BTreeMap::new()).unwrap(),
        [reservation("0", 4, 9)]
    );
    let short = History {
        cpu_ms: 3,
        ..History::default()
    };
    let samples = BTreeMap::from([("0".into(), short)]);
    assert_eq!(run(&g, &cfg, &samples).unwrap(), [reservation("0", 3, 9)]);
    let history = BTreeMap::from([(
        "0".into(),
        History {
            duration_ms: 10,
            cpu_ms: 11,
            peak_kib: 2049,
            failures: 0,
            pressure_mib: 0,
        },
    )]);
    g.tasks[0].weight = 2;
    assert_eq!(run(&g, &cfg, &history).unwrap(), [reservation("0", 4, 6)]);
    g.tasks[0].cpu = Some(1);
    g.tasks[0].memory_mib = Some(8);
    assert_eq!(run(&g, &cfg, &history).unwrap(), [reservation("0", 2, 16)]);
    g.tasks[0].memory_mib = Some(9);
    let error = run(&g, &cfg, &history).unwrap_err().to_string();
    assert!(error.contains("2 CPU and 18 MiB") && error.contains("7 CPU and 17 MiB"));
    g.tasks[0].memory_mib = Some(u64::MAX);
    g.tasks[0].weight = u32::MAX;
    assert!(run(&g, &cfg, &history).is_err());
    g.tasks[0].weight = 0;
    assert!(run(&g, &cfg, &history).is_err());
    cfg.max_parallelism = 0;
    assert!(run(&graph(1), &cfg, &history).is_err());
}

#[test]
fn task_06_only_inferred_demand_is_capped_after_weighting() {
    let mut g = graph(1);
    let mut cfg = config();
    cfg.cpu = 3;
    cfg.memory_mib = 513;
    g.tasks[0].cpu = None;
    g.tasks[0].memory_mib = None;
    g.tasks[0].weight = 2;
    assert_eq!(
        run(&g, &cfg, &BTreeMap::new()).unwrap(),
        [reservation("0", 3, 513)]
    );
    let samples = BTreeMap::from([(
        "0".into(),
        History {
            duration_ms: 100,
            cpu_ms: 240,
            peak_kib: 400 * 1024,
            ..History::default()
        },
    )]);
    assert_eq!(run(&g, &cfg, &samples).unwrap(), [reservation("0", 3, 513)]);
    cfg.cpu = 1;
    cfg.memory_mib = 128;
    g.tasks[0].weight = 1;
    assert_eq!(run(&g, &cfg, &samples).unwrap(), [reservation("0", 1, 128)]);
    g.tasks[0].cpu = Some(2);
    assert!(
        run(&g, &cfg, &samples)
            .unwrap_err()
            .to_string()
            .contains("requires 2 CPU")
    );
    g.tasks[0].cpu = None;
    g.tasks[0].memory_mib = Some(129);
    assert!(
        run(&g, &cfg, &samples)
            .unwrap_err()
            .to_string()
            .contains("129 MiB")
    );
}

#[test]
fn task_06_memory_headroom_and_learning_from_pressure() {
    let mut g = graph(1);
    let mut cfg = config();
    cfg.memory_mib = 1024;
    g.tasks[0].memory_mib = None;
    let sample = |pressure_mib| {
        BTreeMap::from([(
            "0".into(),
            History {
                peak_kib: 256 * 1024,
                failures: 1,
                pressure_mib,
                ..History::default()
            },
        )])
    };
    let first = run(&g, &cfg, &sample(0)).unwrap();
    assert_eq!(first, [reservation("0", 1, 320)]);
    assert!(can_retry(&cfg, &first[0], 1));
    let retry = choose(
        &g,
        &cfg,
        &BTreeSet::new(),
        &[],
        &sample(0),
        &BTreeMap::from([("0".into(), 1)]),
    )
    .unwrap();
    assert_eq!(retry, [reservation("0", 2, 640)]);
    assert_eq!(
        run(&g, &cfg, &sample(320)).unwrap(),
        [reservation("0", 1, 640)]
    );
    let capped = run(&g, &cfg, &sample(640)).unwrap();
    assert_eq!(capped, [reservation("0", 1, 1024)]);
    assert!(!can_retry(&cfg, &capped[0], 1));
    g.tasks[0].weight = 2;
    assert_eq!(
        run(&g, &cfg, &sample(320)).unwrap(),
        [reservation("0", 2, 640)]
    );
    g.tasks[0].memory_mib = Some(200);
    assert_eq!(
        run(&g, &cfg, &sample(320)).unwrap(),
        [reservation("0", 2, 400)]
    );
}

#[test]
fn task_06_ties_prefer_less_risk_then_priority_then_id() {
    let mut g = graph(4);
    g.tasks[0].priority = i32::MAX;
    g.tasks[1].priority = i32::MIN;
    let history = BTreeMap::from([(
        "0".into(),
        History {
            failures: 1,
            ..History::default()
        },
    )]);
    let expected = [reservation("2", 1, 1), reservation("3", 1, 1)];
    assert_eq!(run(&g, &config(), &history).unwrap(), expected);
    g.tasks.reverse();
    g.tasks[0].tags.push("ts".into());
    g.tasks[0].name = "renamed".into();
    assert_eq!(run(&g, &config(), &history).unwrap(), expected);
    let mut cfg = config();
    cfg.max_parallelism = 1;
    assert_eq!(run(&g, &cfg, &history).unwrap(), [reservation("2", 1, 1)]);
    assert_eq!(
        run(&g, &cfg, &BTreeMap::new()).unwrap(),
        [reservation("0", 1, 1)]
    );
}

#[test]
fn task_06_makespan_overrides_priority_and_replans() {
    let mut g = graph(4);
    g.tasks[0].priority = i32::MAX;
    g.tasks[3].deps.push("2".into());
    let history = BTreeMap::from([(
        "3".into(),
        History {
            duration_ms: 2,
            ..History::default()
        },
    )]);
    let starts = run(&g, &config(), &history).unwrap();
    assert_eq!(starts, [reservation("0", 1, 1), reservation("2", 1, 1)]);
    let done = BTreeSet::from(["0".into(), "2".into()]);
    assert_eq!(
        choose(&g, &config(), &done, &[], &history, &BTreeMap::new()).unwrap(),
        [reservation("1", 1, 1), reservation("3", 1, 1)]
    );
}

#[test]
fn task_06_retries_must_grow_without_overcommit() {
    let g = graph(2);
    let mut cfg = config();
    let done = BTreeSet::new();
    let history = BTreeMap::new();
    let retry = BTreeMap::from([("0".into(), 1)]);
    let active = [reservation("1", 1, 1)];
    assert!(
        choose(&g, &cfg, &done, &active, &history, &retry)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        choose(
            &g,
            &cfg,
            &BTreeSet::from(["1".into()]),
            &[],
            &history,
            &retry
        )
        .unwrap(),
        [reservation("0", 2, 2)]
    );
    let exhausted = BTreeMap::from([("0".into(), 2)]);
    assert!(
        choose(&g, &cfg, &done, &[], &history, &exhausted)
            .unwrap_err()
            .to_string()
            .contains("maxRetries")
    );
    cfg.max_retries = u32::MAX;
    let too_large = BTreeMap::from([("0".into(), u32::MAX)]);
    assert!(
        choose(&g, &cfg, &done, &[], &history, &too_large)
            .unwrap_err()
            .to_string()
            .contains("increase capacity")
    );
}

#[test]
fn task_06_rejects_inconsistent_state_and_cycles() {
    let mut g = graph(2);
    g.tasks[1].deps.push("0".into());
    let attempt = |active: &[Reservation]| {
        choose(
            &g,
            &config(),
            &BTreeSet::new(),
            active,
            &BTreeMap::new(),
            &BTreeMap::new(),
        )
    };
    assert!(attempt(&[reservation("1", 1, 1)]).is_err());
    assert!(attempt(&[reservation("0", 1, 1), reservation("0", 1, 1)]).is_err());
    assert!(attempt(&[reservation("0", 1, 3)]).is_err());
    assert!(attempt(&[reservation("missing", 1, 1)]).is_err());
    let mut running = vec![reservation("0", 1, 1)];
    assert!(release(&mut running, "missing").is_err());
    assert_eq!(release(&mut running, "0").unwrap(), reservation("0", 1, 1));
    assert!(release(&mut running, "0").is_err());
    g.tasks[0].deps.push("1".into());
    assert!(run(&g, &config(), &BTreeMap::new()).is_err());
}

#[test]
fn task_06_critical_path_heuristic_backfills_and_respects_active() {
    let mut g = graph(6);
    g.tasks[0].cpu = Some(2);
    g.tasks[1].memory_mib = Some(2);
    g.tasks[5].deps.push("4".into());
    g.tasks[3].deps.push("5".into());
    let initial = run(&g, &config(), &BTreeMap::new()).unwrap();
    assert_eq!(initial, [reservation("4", 1, 1), reservation("2", 1, 1)]);
    let active = &initial[..1];
    assert_eq!(
        choose(
            &g,
            &config(),
            &BTreeSet::new(),
            active,
            &BTreeMap::new(),
            &BTreeMap::new()
        )
        .unwrap(),
        initial[1..]
    );
    g.tasks[4].deps.push("3".into());
    assert!(run(&g, &config(), &BTreeMap::new()).is_err());
}

#[derive(Clone, Copy, Debug)]
struct Case {
    n: usize,
    deps: [u8; 4],
    cpu: [u8; 4],
    memory: [u8; 4],
    duration: [u8; 4],
}

impl Case {
    fn dag(n: usize, mut edges: usize) -> Option<(Self, Vec<usize>)> {
        let mut case = Self {
            n,
            deps: [0; 4],
            cpu: [1; 4],
            memory: [1; 4],
            duration: [1; 4],
        };
        for i in 0..n {
            for j in 0..n {
                if i != j {
                    case.deps[i] |= ((edges & 1) as u8) << j;
                    edges >>= 1;
                }
            }
        }
        let mut order = Vec::new();
        let mut remaining = (1u8 << n) - 1;
        while remaining != 0 {
            let i = (0..n).find(|&i| remaining & (1 << i) != 0 && case.deps[i] & remaining == 0)?;
            order.push(i);
            remaining &= !(1 << i);
        }
        Some((case, order))
    }

    fn build(&mut self, assignment: usize) -> Graph {
        let mut g = graph(self.n);
        for (i, task) in g.tasks.iter_mut().enumerate() {
            self.cpu[i] = 1 + ((assignment >> (2 * i)) & 1) as u8;
            self.memory[i] = 1 + ((assignment >> (2 * i + 1)) & 1) as u8;
            task.cpu = Some(self.cpu[i].into());
            task.memory_mib = Some(self.memory[i].into());
            task.deps = (0..self.n)
                .filter(|&j| self.deps[i] & (1 << j) != 0)
                .map(|j| j.to_string())
                .collect();
        }
        g
    }

    fn oracle(&self, order: &[usize], mut ends: [u8; 4], usage: [[u8; 3]; 8], best: &mut u8) {
        let Some((&i, tail)) = order.split_first() else {
            *best = (*best).min(*ends.iter().max().unwrap());
            return;
        };
        let earliest = (0..self.n)
            .filter(|&j| self.deps[i] & (1 << j) != 0)
            .map(|j| ends[j])
            .max()
            .unwrap_or_default();
        let duration = self.duration[i];
        for start in earliest..best.saturating_sub(duration) {
            let mut calendar = usage;
            ends[i] = start + duration;
            let interval = &mut calendar[usize::from(start)..usize::from(ends[i])];
            for [cpu, memory, slots] in &mut *interval {
                *cpu += self.cpu[i];
                *memory += self.memory[i];
                *slots += 1;
            }
            if interval.iter().flatten().all(|&used| used <= 2) {
                self.oracle(tail, ends, calendar, best);
            }
        }
    }

    fn check(&self, active: &[Reservation], state: State, trace: &dyn std::fmt::Debug) -> u8 {
        let mut held = 0;
        let mut cpu = 0;
        let mut memory = 0;
        for r in active {
            let i: usize = r.id.parse().unwrap();
            assert!(i < self.n, "{self:?} {trace:?} {active:?}");
            let bit = 1 << i;
            assert_eq!(
                (state.done | held) & bit,
                0,
                "{self:?} {trace:?} {active:?}"
            );
            assert_eq!(
                self.deps[i] & !state.done,
                0,
                "{self:?} {trace:?} {active:?}"
            );
            let expected = if state.retried & bit == 0 {
                (u32::from(self.cpu[i]), u64::from(self.memory[i]))
            } else {
                (2, 2)
            };
            assert_eq!(
                (r.cpu, r.memory_mib),
                expected,
                "{self:?} {trace:?} {active:?}"
            );
            cpu += r.cpu;
            memory += r.memory_mib;
            held |= bit;
        }
        assert!(
            active.len() <= 2 && cpu <= 2 && memory <= 2,
            "{self:?} {trace:?} {active:?}"
        );
        held
    }

    fn simulate(&self, graph: &Graph, history: &BTreeMap<String, History>) -> u8 {
        let mut done = BTreeSet::new();
        let mut active = Vec::new();
        let mut ends = [0; 4];
        let mut clock = 0;
        let mut state = State::default();
        while done.len() < self.n {
            let dispatch = || {
                choose(graph, &config(), &done, &active, history, &BTreeMap::new())
                    .unwrap_or_else(|err| panic!("{self:?} {ends:?}: {err}"))
            };
            let starts = dispatch();
            assert_eq!(starts, dispatch(), "{self:?} {ends:?}");
            for r in &starts {
                let i: usize = r.id.parse().unwrap();
                ends[i] = clock + self.duration[i];
            }
            active.extend(starts);
            self.check(&active, state, &ends);
            assert!(!active.is_empty(), "{self:?} {ends:?}");
            clock = ends
                .iter()
                .copied()
                .filter(|&end| end > clock)
                .min()
                .unwrap();
            for (i, task) in graph.tasks.iter().enumerate() {
                if ends[i] == clock {
                    release(&mut active, &task.id)
                        .unwrap_or_else(|err| panic!("{self:?} {ends:?}: {err}"));
                    done.insert(task.id.clone());
                    state.done |= 1 << i;
                }
            }
        }
        assert!(active.is_empty(), "{self:?} {ends:?}");
        clock
    }

    fn explore(
        &self,
        graph: &Graph,
        state: State,
        visited: &mut [bool; 4096],
        trace: &mut Vec<State>,
    ) {
        let index = usize::from(state.done)
            | (usize::from(state.active) << 4)
            | (usize::from(state.retried) << 8);
        if visited[index] {
            return;
        }
        visited[index] = true;
        trace.push(state);
        let mut done = BTreeSet::new();
        let mut retries = BTreeMap::new();
        let mut active = Vec::new();
        for (i, task) in graph.tasks.iter().enumerate() {
            let bit = 1 << i;
            if state.done & bit != 0 {
                done.insert(task.id.clone());
            }
            if state.retried & bit != 0 {
                retries.insert(task.id.clone(), 1);
            }
            if state.active & bit != 0 {
                let demand = if state.retried & bit == 0 {
                    (self.cpu[i], self.memory[i])
                } else {
                    (2, 2)
                };
                active.push(reservation(&task.id, demand.0.into(), demand.1.into()));
            }
        }
        let starts = choose(graph, &config(), &done, &active, &BTreeMap::new(), &retries)
            .unwrap_or_else(|err| panic!("{self:?} {trace:?}: {err}"));
        active.extend(starts);
        let held = self.check(&active, state, trace);
        assert!(held != 0 || done.len() == self.n, "{self:?} {trace:?}");
        let launched = held & !state.active;
        let mut hits = launched;
        while hits != 0 {
            let replayed = State {
                active: held & !hits,
                done: state.done | hits,
                ..state
            };
            self.explore(graph, replayed, visited, trace);
            hits = (hits - 1) & launched;
        }
        for r in &active {
            let i: usize = r.id.parse().unwrap();
            let bit = 1 << i;
            let mut remaining = active.clone();
            let finished = release(&mut remaining, &r.id)
                .unwrap_or_else(|err| panic!("{self:?} {trace:?}: {err}"));
            assert_eq!(finished, *r, "{self:?} {trace:?}");
            assert_eq!(
                self.check(&remaining, state, trace),
                held & !bit,
                "{self:?} {trace:?}"
            );
            let released = State {
                active: held & !bit,
                ..state
            };
            let success = State {
                done: state.done | bit,
                ..released
            };
            self.explore(graph, success, visited, trace);
            let may_grow = self.memory[i] < 2;
            let attempt = if state.retried & bit == 0 { 1 } else { 2 };
            let retryable = can_retry(&config(), &finished, attempt);
            assert_eq!(retryable, attempt == 1 && may_grow, "{self:?} {trace:?}");
            if retryable {
                let retry = State {
                    retried: state.retried | bit,
                    ..released
                };
                self.explore(graph, retry, visited, trace);
            } else {
                let mut invalid = retries.clone();
                invalid.insert(r.id.clone(), attempt);
                assert!(
                    choose(
                        graph,
                        &config(),
                        &done,
                        &remaining,
                        &BTreeMap::new(),
                        &invalid
                    )
                    .is_err(),
                    "{self:?} {trace:?}"
                );
            }
            for worker in active.iter().filter(|worker| worker.id != r.id) {
                assert_eq!(
                    release(&mut remaining, &worker.id).unwrap(),
                    *worker,
                    "{self:?} {trace:?}"
                );
            }
            assert!(
                remaining.is_empty(),
                "failed run held reservations: {self:?} {trace:?}"
            );
        }
        trace.pop();
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct State {
    done: u8,
    active: u8,
    retried: u8,
}

fn verify(n: usize) {
    let mut graphs = 0;
    let mut states = 0;
    let mut schedules = 0;
    for edges in 0..1 << (n * n.saturating_sub(1)) {
        let Some((mut case, order)) = Case::dag(n, edges) else {
            continue;
        };
        graphs += 1;
        for assignment in 0..1 << (2 * n) {
            let g = case.build(assignment);
            let mut visited = [false; 4096];
            case.explore(&g, State::default(), &mut visited, &mut Vec::new());
            states += visited.iter().filter(|&&v| v).count();
            let mut history = BTreeMap::new();
            for durations in 0..1 << n {
                for (i, task) in g.tasks.iter().enumerate() {
                    case.duration[i] = 1 + ((durations >> i) & 1) as u8;
                    history.insert(
                        task.id.clone(),
                        History {
                            duration_ms: case.duration[i].into(),
                            ..History::default()
                        },
                    );
                }
                let mut optimum = case.duration[..n].iter().sum();
                case.oracle(&order, [0; 4], [[0; 3]; 8], &mut optimum);
                assert_eq!(case.simulate(&g, &history), optimum, "{case:?}");
                schedules += 1;
            }
        }
    }
    assert_eq!(graphs, [1, 1, 3, 25, 543][n]);
    assert_eq!(schedules, graphs * 8usize.pow(n as u32));
    eprintln!(
        "TASK-06: {n} tasks, {graphs} labeled DAGs, {states} safety states, {schedules} optimal schedules"
    );
}

#[test]
fn task_06_exhaustive_small() {
    for n in 0..=3 {
        verify(n);
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "run task_06_exhaustive in release mode")]
fn task_06_exhaustive_four() {
    verify(4);
}
