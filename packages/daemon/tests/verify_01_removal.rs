use std::collections::{BTreeSet, HashMap, VecDeque};

use anyhow::{Result, anyhow};
use yeti_daemon::d_01_registry::{Phase, Record};
use yeti_daemon::verify_01_removal::{Decision, Inspection, Recovery, RemoveAction, pinned};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Access {
    Writable,
    Exclusive,
    Unmounted,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum CopyState {
    Absent,
    Current,
    Stale,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Workspace {
    disk: Option<Record>,
    layers: bool,
    access: Access,
    modified: bool,
    copy: CopyState,
    promised: bool,
}

impl Workspace {
    fn ready(uid: u32) -> Self {
        Self {
            disk: Some(Record {
                id: format!("workspace-{uid}"),
                uid,
                gid: 100,
                name: "task".into(),
                repo: "demo".into(),
                commit: "a".repeat(40),
                created_ms: None,
                phase: Phase::Ready,
                baseline: Some("b".repeat(64)),
                retain: false,
                saved: None,
                failed_step: None,
            }),
            layers: true,
            access: Access::Writable,
            modified: false,
            copy: CopyState::Absent,
            promised: false,
        }
    }

    fn released(&self) -> bool {
        self.disk
            .as_ref()
            .is_some_and(|r| r.phase == Phase::Released)
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Step {
    Idle,
    Reconcile(usize),
    Quiesce(usize),
    Copying(usize),
    Unmount(usize, Option<String>),
    SaveRelease(usize, Record),
    Delete(usize),
    Retire(usize),
    Reply(usize),
    Removed(usize),
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct State {
    work: [Workspace; 2],
    base: bool,
    step: Step,
}

type Label = &'static str;
type Edge = (usize, Label, State);
type Policy = fn(&Record, Result<Inspection>) -> Result<Decision>;

impl State {
    fn at(&self, step: Step) -> Self {
        Self {
            step,
            ..self.clone()
        }
    }

    fn persist(
        &self,
        i: usize,
        updated: Workspace,
        success: Step,
        label: Label,
        edges: &mut Vec<Edge>,
    ) {
        let mut next = self.at(success);
        next.work[i] = updated;
        let failed = next.at(Step::Reply(i));
        edges.push((i, label, next));
        edges.push((i, "write failed before rename", self.at(Step::Reply(i))));
        edges.push((i, "write failed after rename", failed));
    }

    fn reconcile(&self, i: usize, edges: &mut Vec<Edge>) {
        let mut w = self.work[i].clone();
        let record = w.disk.as_mut().unwrap();
        match record.recovery() {
            Recovery::Restore => {
                if record.mark_ready().is_ok() {
                    w.access = Access::Writable;
                    self.persist(i, w, Step::Idle, "restore access", edges);
                }
            }
            Recovery::Cleanup => edges.push((i, "resume cleanup", self.at(Step::Delete(i)))),
            Recovery::Rollback => {
                edges.push((i, "rollback published workspace", self.at(Step::Delete(i))))
            }
        }
        let mut failed = self.at(Step::Idle);
        failed.work[i].disk.as_mut().unwrap().failed_step = Some("restart".into());
        edges.push((i, "restore or cleanup blocked", failed));
    }

    fn idle(&self, edges: &mut Vec<Edge>) {
        let records = self.work.iter().filter_map(|w| w.disk.as_ref());
        if self.base && !pinned("demo", &"a".repeat(40), records) {
            let mut next = self.clone();
            next.base = false;
            edges.push((0, "collect base", next));
        }
        for (i, w) in self.work.iter().enumerate() {
            if w.disk.is_none() {
                edges.push((i, "retry not found", self.clone()));
                continue;
            }
            edges.push((i, "restart recovery", self.at(Step::Reconcile(i))));
            for retain in [false, true] {
                let mut updated = w.clone();
                let request = if retain {
                    "remove with retention"
                } else {
                    "remove"
                };
                match updated.disk.as_mut().unwrap().remove_action(retain) {
                    Err(_) => edges.push((i, "reject choice", self.clone())),
                    Ok(RemoveAction::Reconcile) => {
                        edges.push((i, request, self.at(Step::Reconcile(i))))
                    }
                    Ok(RemoveAction::Inspect) => {
                        updated.promised |= retain;
                        self.persist(i, updated, Step::Quiesce(i), request, edges);
                    }
                }
            }
        }
    }

    fn inspect(
        &self,
        i: usize,
        policy: Policy,
        result: Result<Inspection>,
        label: Label,
        edges: &mut Vec<Edge>,
    ) {
        let record = self.work[i].disk.as_ref().unwrap();
        let step = match policy(record, result) {
            Ok(Decision::Unmount(saved)) => Step::Unmount(i, saved),
            Err(_) | Ok(Decision::NeedsRetention) => Step::Reply(i),
        };
        edges.push((i, label, self.at(step)));
    }

    fn successors(&self, policy: Policy) -> Vec<Edge> {
        let mut edges = Vec::new();
        for (i, w) in self.work.iter().enumerate() {
            if w.access == Access::Writable {
                for modified in [true, false] {
                    let mut next = self.clone();
                    let edited = &mut next.work[i];
                    edited.modified = modified;
                    if edited.copy == CopyState::Current {
                        edited.copy = CopyState::Stale;
                    }
                    edges.push((i, if modified { "edit" } else { "revert" }, next));
                }
            }
        }
        if self.step != Step::Idle {
            edges.push((0, "crash and restart", self.at(Step::Idle)));
        }
        match self.step {
            Step::Idle => self.idle(&mut edges),
            Step::Reconcile(i) => self.reconcile(i, &mut edges),
            Step::Quiesce(i) => {
                for (label, error) in [
                    (
                        "busy mount",
                        std::io::Error::from_raw_os_error(libc::EBUSY).into(),
                    ),
                    ("unknown mount", anyhow!("unknown mount")),
                ] {
                    self.inspect(i, policy, Err(error), label, &mut edges);
                }
                let mut frozen = self.clone();
                frozen.work[i].access = Access::Exclusive;
                if self.work[i].disk.as_ref().unwrap().retain {
                    edges.push((i, "start private copy", frozen.at(Step::Copying(i))));
                } else {
                    let hash = if self.work[i].modified { "c" } else { "b" };
                    frozen.inspect(
                        i,
                        policy,
                        Ok(Inspection::Fingerprint(hash.repeat(64))),
                        "compare",
                        &mut edges,
                    );
                    frozen.inspect(
                        i,
                        policy,
                        Err(anyhow!("read")),
                        "inspection failed",
                        &mut edges,
                    );
                }
            }
            Step::Copying(i) => {
                self.inspect(i, policy, Err(anyhow!("copy")), "copy failed", &mut edges);
                self.inspect(
                    i,
                    policy,
                    Err(anyhow!("sync")),
                    "publication sync failed",
                    &mut edges,
                );
                let mut published = self.clone();
                published.work[i].copy = CopyState::Current;
                published.inspect(
                    i,
                    policy,
                    Ok(Inspection::Saved("verified".into())),
                    "publish verified copy",
                    &mut edges,
                );
            }
            Step::Unmount(i, ref saved) => {
                for error in [Some("unmount busy"), Some("unmount unknown"), None] {
                    let mut next = self.clone();
                    let mut record = self.work[i].disk.clone().unwrap();
                    let result = match error {
                        Some("unmount busy") => {
                            Err(std::io::Error::from_raw_os_error(libc::EBUSY).into())
                        }
                        Some(reason) => Err(anyhow!(reason)),
                        None => {
                            next.work[i].access = Access::Unmounted;
                            Ok(())
                        }
                    };
                    next.step = match record.mark_released(saved.clone(), result) {
                        Ok(()) => Step::SaveRelease(i, record),
                        Err(_) if record.phase == Phase::Released => Step::SaveRelease(i, record),
                        Err(_) => Step::Reply(i),
                    };
                    edges.push((i, error.unwrap_or("unmount"), next));
                }
            }
            Step::SaveRelease(i, ref record) => {
                let mut updated = self.work[i].clone();
                updated.disk = Some(record.clone());
                self.persist(i, updated, Step::Delete(i), "record release", &mut edges);
            }
            Step::Delete(i) => {
                edges.push((i, "cleanup failed", self.at(Step::Reply(i))));
                let mut next = self.at(Step::Retire(i));
                next.work[i].layers = false;
                edges.push((i, "delete layers", next));
            }
            Step::Retire(i) => {
                let mut updated = self.work[i].clone();
                updated.disk = None;
                self.persist(i, updated, Step::Removed(i), "retire", &mut edges);
            }
            Step::Reply(i) | Step::Removed(i) => {
                edges.push((i, "reply delivered", self.at(Step::Idle)));
                edges.push((i, "reply lost", self.at(Step::Idle)));
            }
        }
        edges
    }
}

fn violation(before: &State, (i, label, after): &Edge) -> Option<Label> {
    if !after.base && after.work.iter().any(|w| w.disk.is_some()) {
        return Some("collected a pinned base");
    }
    let old = &before.work[*i];
    let w = &after.work[*i];
    if (old.promised && *label == "remove")
        || w.disk.as_ref().is_some_and(|r| w.promised && !r.retain)
    {
        return Some("retention downgraded");
    }
    if old.released() && !old.promised && *label == "remove with retention" {
        return Some("retention promised after release");
    }
    if old.released() && w.disk.is_some() && !w.released() {
        return Some("released workspace reopened");
    }
    if matches!(after.step, Step::Delete(owner) if owner == *i) && !w.released()
        || !w.layers && w.disk.is_some() && !w.released()
        || w.disk.is_none() && w.layers
    {
        return Some("cleanup out of order");
    }
    if matches!(after.step, Step::Unmount(_, _))
        && !matches!(before.step, Step::Unmount(_, _))
        && !matches!(*label, "compare" | "publish verified copy")
    {
        return Some("failed inspection authorized unmount");
    }
    if w.released() || w.disk.is_none() {
        if w.access != Access::Unmounted {
            return Some("release without verified unmount");
        }
        if (w.modified || w.promised) && w.copy != CopyState::Current {
            return Some("release without a verified copy of this revision");
        }
        if w.promised
            && w.disk
                .as_ref()
                .is_some_and(|r| r.saved.as_deref() != Some("verified"))
        {
            return Some("release lost the saved path");
        }
    }
    None
}

fn witnesses(before: &State, (i, event, after): &Edge, seen: &mut BTreeSet<Label>) {
    let w = &after.work[*i];
    match (*event, &before.step) {
        ("crash and restart", Step::Copying(_)) => {
            seen.insert("interrupted copy");
        }
        ("crash and restart", Step::Retire(_)) => {
            seen.insert("partial cleanup");
        }
        ("write failed before rename", Step::SaveRelease(..)) => {
            seen.insert("failed release write");
        }
        ("reply lost", Step::Removed(_)) => {
            seen.insert("lost success");
        }
        ("edit", _) if w.copy == CopyState::Stale && w.promised => {
            seen.insert("edit after recovery");
        }
        ("reject choice", _) if w.promised && w.copy == CopyState::Stale && !w.released() => {
            seen.insert("downgrade refused");
        }
        ("publish verified copy", _) if before.work[*i].copy == CopyState::Stale => {
            seen.insert("fresh copy after edits");
        }
        ("resume cleanup", _) if !w.layers => {
            seen.insert("resume partial cleanup");
        }
        ("retire", _) if w.modified && after.work[1 - i].disk.is_some() => {
            seen.insert("retained first");
        }
        ("retire", _) if !w.modified && !w.promised => {
            seen.insert("clean removal");
        }
        ("collect base", _) => {
            seen.insert("last pin gone");
        }
        _ => {}
    }
}

fn explore(policy: Policy) -> Result<(), (Label, Vec<(usize, Label)>)> {
    let seed = State {
        work: [Workspace::ready(1001), Workspace::ready(1002)],
        base: true,
        step: Step::Idle,
    };
    let mut queue = VecDeque::from([seed.clone()]);
    let mut visited = HashMap::from([(seed, 0)]);
    let mut parent = vec![None];
    let mut seen = BTreeSet::new();
    let mut transitions = 0;
    while let Some(state) = queue.pop_front() {
        let index = visited[&state];
        for edge in state.successors(policy) {
            transitions += 1;
            if let Some(reason) = violation(&state, &edge) {
                let mut trace = vec![(edge.0, edge.1)];
                let mut cursor = index;
                while let Some((previous, event)) = parent[cursor] {
                    trace.push(event);
                    cursor = previous;
                }
                trace.reverse();
                return Err((reason, trace));
            }
            witnesses(&state, &edge, &mut seen);
            let (i, label, next) = edge;
            visited.entry(next).or_insert_with_key(|state| {
                let id = parent.len();
                parent.push(Some((index, (i, label))));
                queue.push_back(state.clone());
                id
            });
        }
    }
    println!(
        "{} states, {transitions} transitions, witnesses: {seen:?}",
        visited.len()
    );
    for witness in [
        "interrupted copy",
        "partial cleanup",
        "failed release write",
        "lost success",
        "edit after recovery",
        "downgrade refused",
        "fresh copy after edits",
        "resume partial cleanup",
        "retained first",
        "clean removal",
        "last pin gone",
    ] {
        assert!(seen.contains(witness), "unreachable: {witness}");
    }
    Ok(())
}

#[test]
fn verify_01_removal_fixed_point() {
    explore(Record::after_inspection).unwrap();
}

#[test]
fn verify_01_detects_discarding_changes() {
    let (reason, trace) = explore(|record, result| {
        Ok(match record.after_inspection(result)? {
            Decision::NeedsRetention => Decision::Unmount(None),
            other => other,
        })
    })
    .unwrap_err();
    println!("mutation: {reason}: {trace:?}");
    assert_eq!(reason, "release without a verified copy of this revision");
}
