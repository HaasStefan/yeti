mod ci_01_schedule;

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::json;
use yeti_ci::ci_01_contract::{Capacity, Reservation, Verdict};
use yeti_ci::wire::Heartbeat;
use yeti_task::model::History;

use ci_01_schedule::{Fixture, run, success, worker};

#[test]
fn ci_01_placement_critical_path_and_spare_capacity() -> Result<()> {
    let mut fixture = Fixture::new(json!([
        {"id":"z","name":"Z","command":["z"],"weight":2},
        {"id":"end","name":"End","command":["end"],"deps":["z"]},
        {"id":"a","name":"A","command":["a"],"priority":5,"cpu":1,"memoryMiB":64},
        {"id":"b","name":"B","command":["b"],"priority":5,"cpu":1,"memoryMiB":64},
        {"id":"c","name":"C","command":["c"],"priority":99,"cpu":1,"memoryMiB":64}
    ]));
    fixture.history.insert(
        "z".into(),
        History {
            duration_ms: 1,
            cpu_ms: 1,
            peak_kib: 64 * 1024,
            ..History::default()
        },
    );
    fixture.history.insert(
        "end".into(),
        History {
            duration_ms: 300,
            ..History::default()
        },
    );
    fixture.history.insert(
        "c".into(),
        History {
            failures: 1,
            ..History::default()
        },
    );
    fixture.config.max_parallelism = 3;
    let mut schedule = fixture.start();
    for name in ["beta", "alpha"] {
        schedule.register(&worker(name, 4, 1024, 1).register(run().scope, run().snapshot)?)?;
    }
    let now = Instant::now();
    let critical = schedule.next(now)?.unwrap();
    assert_eq!(critical.key.task_id, "z");
    assert_eq!(critical.key.worker_id, "local");
    assert_eq!(
        critical.reservation,
        Reservation {
            cpu: 2,
            memory_mib: 160
        }
    );
    let a = schedule.next(now)?.unwrap();
    assert_eq!(a.key.task_id, "a");
    assert_eq!(a.key.worker_id, "alpha");
    let b = schedule.next(now)?.unwrap();
    assert_eq!(b.key.task_id, "b");
    assert_eq!(b.key.worker_id, "beta");
    assert!(schedule.next(now)?.is_none());
    assert!(schedule.started(&critical.key, now));
    assert_eq!(
        schedule
            .complete_verified(&success(&critical.key), now, false)
            .verdict(),
        Verdict::Accepted
    );
    let end = schedule.next(now)?.unwrap();
    assert_eq!(end.key.task_id, "end");
    assert_eq!(end.key.worker_id, "local");
    assert!(schedule.next(now)?.is_none());
    Ok(())
}

#[test]
fn ci_01_placement_budget_matrix() -> Result<()> {
    let now = Instant::now();
    for mask in 0u32..64 {
        let units = |bit: u32| 1u32 + ((mask >> bit) & 1u32);
        let local = units(0).min(units(1)).min(units(2));
        let remote = units(3).min(units(4)).min(units(5));
        for parallelism in 1..=4 {
            let mut fixture = Fixture::new(json!([
                {"id":"a","name":"A","command":["a"],"cpu":1,"memoryMiB":64},
                {"id":"b","name":"B","command":["b"],"cpu":1,"memoryMiB":64},
                {"id":"c","name":"C","command":["c"],"cpu":1,"memoryMiB":64},
                {"id":"d","name":"D","command":["d"],"cpu":1,"memoryMiB":64}
            ]));
            fixture.local = worker(
                "local",
                1 + units(0),
                128 + 64 * u64::from(units(1)),
                units(2),
            );
            fixture.config.max_parallelism = parallelism;
            let mut schedule = fixture.start();
            let peer = worker("peer", units(3), 64 * u64::from(units(4)), units(5));
            schedule.register(&peer.register(run().scope, run().snapshot)?)?;
            let mut live = Vec::new();
            for remaining in (1usize..=4).rev() {
                while let Some(lease) = schedule.next(now)? {
                    assert!(schedule.started(&lease.key, now));
                    live.push(lease.key);
                }
                let here = live.iter().filter(|key| key.worker_id == "local").count();
                assert!(here <= local as usize && live.len() - here <= remote as usize);
                assert_eq!(
                    live.len(),
                    remaining.min(parallelism).min((local + remote) as usize)
                );
                let reply = success(&live.remove(0));
                assert_eq!(
                    schedule.complete_verified(&reply, now, false).verdict(),
                    Verdict::Accepted
                );
                assert_eq!(
                    schedule.complete_verified(&reply, now, false).verdict(),
                    Verdict::Duplicate
                );
            }
            assert!(schedule.succeeded());
        }
    }
    Ok(())
}

#[test]
fn ci_01_placement_transfer_time_and_pressure() -> Result<()> {
    let now = Instant::now();
    for (bytes, expected) in [(0, "peer"), (20 * 1024 * 1024, "local")] {
        let mut fixture = Fixture::new(json!([{"id":"a","name":"A","command":["a"]}]));
        fixture.local.capacity.cpu = 2;
        fixture.history.insert(
            "a".into(),
            History {
                duration_ms: 100,
                cpu_ms: 200,
                ..History::default()
            },
        );
        let mut schedule = fixture.start();
        schedule.set_transfer_bytes("a", bytes);
        schedule.register(&worker("peer", 4, 1024, 2).register(run().scope, run().snapshot)?)?;
        assert_eq!(schedule.next(now)?.unwrap().key.worker_id, expected);
    }
    let mut fixture = Fixture::new(json!([
        {"id":"a","name":"A","command":["a"],"cpu":2,"memoryMiB":128},
        {"id":"b","name":"B","command":["b"],"cpu":2,"memoryMiB":128},
        {"id":"c","name":"C","command":["c"],"cpu":2,"memoryMiB":128}
    ]));
    fixture.local.capacity.cpu = 2;
    fixture.config.max_parallelism = 3;
    let mut schedule = fixture.start();
    let peer = worker("peer", 8, 1024, 3).register(run().scope, run().snapshot)?;
    schedule.register(&peer)?;
    let first = schedule.next(now)?.unwrap();
    let mut heartbeat = Heartbeat {
        key: first.key,
        free: Capacity::default(),
        elapsed_ms: 0,
    };
    assert!(schedule.heartbeat(&heartbeat, now).is_some());
    assert!(schedule.next(now)?.is_none());
    heartbeat.free = peer.capacity;
    assert!(schedule.heartbeat(&heartbeat, now).is_some());
    schedule.register(&worker("alpha", 2, 512, 1).register(run().scope, run().snapshot)?)?;
    let second = schedule.next(now)?.unwrap();
    assert_eq!(second.key.task_id, "b");
    assert_eq!(second.key.worker_id, "peer");
    assert_eq!(schedule.next(now)?.unwrap().key.worker_id, "alpha");
    Ok(())
}

#[test]
fn ci_01_placement_expires_pressure_only_when_idle() -> Result<()> {
    let now = Instant::now();
    let peer = worker("peer", 8, 1024, 3).register(run().scope, run().snapshot)?;
    for (outstanding, disconnected) in [(false, false), (true, false), (false, true)] {
        let mut fixture = Fixture::new(json!([
            {"id":"prepare","name":"Prepare","command":["prepare"],"cpu":2,"memoryMiB":128},
            {"id":"build","name":"Build","command":["build"],"cpu":4,"memoryMiB":1024,"deps":["prepare"]}
        ]));
        fixture.local.capacity.cpu = 2;
        if outstanding {
            fixture.graph.tasks.push(serde_json::from_value(json!({
                "id":"other","name":"Other","command":["other"],"cpu":2,"memoryMiB":128
            }))?);
            fixture.ci.repeatable.push("other".into());
        }
        let mut schedule = fixture.start();
        schedule.register(&peer)?;
        let first = schedule.next(now)?.unwrap();
        assert_eq!(first.key.worker_id, "peer");
        assert!(schedule.started(&first.key, now));
        let other = schedule.next(now)?;
        let heartbeat = Heartbeat {
            key: first.key.clone(),
            free: Capacity::default(),
            elapsed_ms: 50,
        };
        let middle = now + Duration::from_millis(50);
        assert!(schedule.heartbeat(&heartbeat, middle).is_some());
        if disconnected {
            schedule.disconnect("peer");
        }
        let later = now + Duration::from_millis(100);
        let expired = schedule.expire(later);
        assert_eq!(
            schedule
                .complete_verified(&success(&first.key), later, false)
                .verdict(),
            Verdict::Accepted
        );
        let ready = BTreeSet::from(["build".into()]);
        if disconnected {
            assert!(schedule.next_filtered(later, &ready).is_err());
            continue;
        }
        if outstanding {
            let key = other.unwrap().key;
            assert_eq!(expired, std::slice::from_ref(&key));
            assert!(schedule.next_filtered(later, &ready)?.is_none());
            assert!(schedule.stopped(&key));
        }
        let build = schedule
            .next_filtered(later, &ready)?
            .expect("idle peer must regain its budget");
        assert_eq!(build.key.worker_id, "peer");
        assert_eq!(build.key.task_id, "build");
    }
    Ok(())
}

#[test]
fn ci_01_placement_rejects_incompatible_or_pooled_capacity() -> Result<()> {
    let mut schedule = Fixture::new(json!([
        {"id":"large","name":"Large","command":["large"],"cpu":2,"memoryMiB":160,"weight":2},
        {"id":"cheap","name":"Cheap","command":["cheap"]},
        {"id":"end","name":"End","command":["end"],"deps":["large"]}
    ]))
    .start();
    let mut peer = worker("peer", 3, 1024, 2);
    peer.guest.kernel = "other".into();
    assert!(
        schedule
            .register(&peer.register(run().scope, run().snapshot)?)
            .is_err()
    );
    let registration = worker("peer", 3, 1024, 2).register(run().scope, run().snapshot)?;
    schedule.register(&registration)?;
    assert!(schedule.register(&registration).is_err());
    let now = Instant::now();
    let message = schedule.next(now).unwrap_err().to_string();
    assert!(message.contains("requires 4 CPU and 320 MiB"), "{message}");
    assert!(message.contains("available 2 CPU and 256 MiB"), "{message}");
    assert!(
        message.contains("available 3 CPU and 1024 MiB"),
        "{message}"
    );
    assert_eq!(schedule.active(), 0);
    let cheap = schedule
        .next_filtered(now, &BTreeSet::from(["cheap".into()]))?
        .unwrap();
    assert_eq!(cheap.key.task_id, "cheap");
    assert!(schedule.hit("cheap").is_err());
    assert!(schedule.hit("end").is_err());
    schedule.hit("large")?;
    assert_eq!(schedule.ready(), ["end"]);
    Ok(())
}
