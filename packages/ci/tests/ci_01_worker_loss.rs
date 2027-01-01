mod ci_01_schedule;

use std::slice::from_ref;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::json;
use yeti_ci::ci_01_contract::{BlobRef, Capacity, Diagnostic, Verdict};
use yeti_ci::wire::Heartbeat;

use ci_01_schedule::{Fixture, run, success, worker};

fn graph() -> Fixture {
    let mut fixture = Fixture::new(json!([
        {"id":"compile","name":"Compile","command":["cc"],"cpu":1,"memoryMiB":64},
        {"id":"link","name":"Link","command":["ld"],"deps":["compile"]}
    ]));
    fixture.ci.repeatable.push("compile".into());
    fixture
}

#[test]
fn ci_01_worker_loss_reassignment() -> Result<()> {
    let now = Instant::now();
    let tick = |ms| now + Duration::from_millis(ms);
    let mut fixture = graph();
    fixture.local.capacity.cpu = 1;
    let mut schedule = fixture.start();
    for name in ["alpha", "beta"] {
        schedule.register(&worker(name, 2, 256, 1).register(run().scope, run().snapshot)?)?;
    }
    let first = schedule.next(now)?.unwrap();
    assert_eq!(first.key.worker_id, "alpha");
    let old = success(&first.key);
    assert_eq!(
        schedule.check(&old, now).unwrap().verdict(),
        Verdict::Rejected
    );
    assert!(schedule.started(&first.key, now));
    let mut heartbeat = Heartbeat {
        key: first.key.clone(),
        free: Capacity::default(),
        elapsed_ms: u64::MAX,
    };
    assert_eq!(
        schedule.heartbeat(&heartbeat, tick(50)).unwrap().lease_ms,
        100
    );
    heartbeat.key.run.snapshot.commit = "f".repeat(40);
    assert!(schedule.heartbeat(&heartbeat, tick(98)).is_none());
    schedule.disconnect("alpha");
    assert!(schedule.expire(tick(149)).is_empty());
    assert!(schedule.check(&old, tick(149)).is_none());
    assert!(schedule.ready().is_empty());
    assert_eq!(
        schedule.complete_verified(&old, tick(150), false).verdict(),
        Verdict::Stale
    );
    assert_eq!(schedule.expire(tick(150)), from_ref(&first.key));
    assert!(schedule.expire(tick(150)).is_empty());
    assert!(
        schedule
            .register(&worker("alpha", 2, 256, 1).register(run().scope, run().snapshot)?)
            .is_err()
    );
    let second = schedule.next(tick(151))?.unwrap();
    assert_eq!(second.key.attempt, 2);
    assert_eq!(second.key.worker_id, "beta");
    assert_ne!(second.key.lease_id, first.key.lease_id);
    assert_eq!(first.reservation, second.reservation);
    assert!(schedule.started(&second.key, tick(152)));
    let winner = success(&second.key);
    assert!(schedule.check(&winner, tick(153)).is_none());
    assert!(schedule.next(tick(153))?.is_none());
    for (reply, verdict) in [
        (&old, Verdict::Stale),
        (&winner, Verdict::Accepted),
        (&old, Verdict::Stale),
        (&winner, Verdict::Duplicate),
    ] {
        assert_eq!(
            schedule
                .complete_verified(reply, tick(154), false)
                .verdict(),
            verdict
        );
    }
    let mut conflict = winner.clone();
    conflict.stage = Some(BlobRef::new(b"different result"));
    assert_eq!(
        schedule
            .complete_verified(&conflict, tick(155), false)
            .verdict(),
        Verdict::Rejected
    );
    assert_eq!(schedule.ready(), ["link"]);
    let link = schedule.next(tick(156))?.unwrap();
    assert_eq!(link.key.worker_id, "beta");
    assert!(schedule.started(&link.key, tick(157)));
    assert_eq!(
        schedule
            .complete_verified(&success(&link.key), tick(158), false)
            .verdict(),
        Verdict::Accepted
    );
    assert!(schedule.succeeded());
    assert!(schedule.stopped(&first.key));
    assert!(!schedule.stopped(&first.key));
    assert_eq!(
        schedule.check(&winner, tick(300)).unwrap().verdict(),
        Verdict::Duplicate
    );
    Ok(())
}

#[test]
fn ci_01_worker_loss_revocation() -> Result<()> {
    let now = Instant::now();
    let later = now + Duration::from_millis(100);
    for parallelism in [1, 2] {
        let mut fixture = graph();
        fixture.config.max_parallelism = parallelism;
        fixture.local.capacity.cpu = 2;
        let mut schedule = fixture.start();
        if parallelism == 1 {
            schedule.register(&worker("peer", 1, 256, 1).register(run().scope, run().snapshot)?)?;
        }
        let first = schedule.next(now)?.unwrap();
        assert!(!schedule.stopped(&first.key));
        assert_eq!(schedule.expire(later), from_ref(&first.key));
        assert!(!schedule.renew_local(&first.key, later));
        assert_eq!(schedule.ready(), ["compile"]);
        assert!(schedule.next(later)?.is_none());
        let mut wrong = first.key.clone();
        wrong.attempt += 1;
        assert!(!schedule.stopped(&wrong));
        assert!(schedule.next(later)?.is_none());
        assert!(schedule.stopped(&first.key));
        let second = schedule.next(later)?.unwrap();
        assert!(schedule.started(&second.key, later));
        assert_eq!(schedule.cancel(), from_ref(&second.key));
        assert!(schedule.cancel().is_empty());
        assert_eq!(
            schedule
                .complete_verified(&success(&second.key), later, false)
                .verdict(),
            Verdict::Stale
        );
        assert!(schedule.stopped(&second.key));
        assert!(!schedule.stopped(&second.key));
        assert!(schedule.ready().is_empty());
        assert!(schedule.next(later)?.is_none());
        assert!(!schedule.succeeded());
    }
    let mut fixture = graph();
    fixture.config.max_parallelism = 1;
    let mut schedule = fixture.start();
    let first = schedule.next(now)?.unwrap();
    assert!(schedule.started(&first.key, now));
    assert!(schedule.confirm_stopped(&first.key));
    assert!(!schedule.confirm_stopped(&first.key));
    assert!(!schedule.renew_local(&first.key, now));
    assert!(schedule.next(now)?.is_none());
    assert_eq!(schedule.expire(later), [first.key]);
    assert_eq!(schedule.next(later)?.unwrap().key.attempt, 2);
    Ok(())
}

#[test]
fn ci_01_worker_loss_retry_policy() -> Result<()> {
    let now = Instant::now();
    let later = now + Duration::from_millis(100);
    for (repeatable, retries) in [(false, 1), (true, 0)] {
        let mut fixture = graph();
        if !repeatable {
            fixture.ci.repeatable.clear();
        }
        fixture.config.max_retries = retries;
        let mut schedule = fixture.start();
        let lease = schedule.next(now)?.unwrap();
        assert_eq!(schedule.expire(later), from_ref(&lease.key));
        assert!(schedule.failure().unwrap().contains("compile, link"));
        assert!(schedule.stopped(&lease.key));
        assert!(schedule.next(later)?.is_none());
        assert!(schedule.hit("link").is_err());
    }
    for (exit_code, resource_failure) in [(0, false), (137, true)] {
        let mut schedule = graph().start();
        let lease = schedule.next(now)?.unwrap();
        assert!(schedule.started(&lease.key, now));
        let mut reply = success(&lease.key);
        reply.stage = None;
        reply.error = Some(Diagnostic {
            code: "ci_stage".into(),
            message: "private task text".into(),
            action: "check the view".into(),
        });
        reply.exit_code = exit_code;
        reply.resource_failure = resource_failure;
        schedule.complete_verified(&reply, now, true);
        let cause = schedule.failure().unwrap();
        assert!(cause.contains("output verification failed"));
        assert!(!cause.contains("private task text"));
        assert!(schedule.next(now)?.is_none());
    }
    for (resource, safe, retries, memory) in [
        (true, true, 1, 128),
        (true, true, 1, 64),
        (true, false, 1, 128),
        (true, true, 0, 128),
        (false, true, 1, 128),
    ] {
        let mut fixture = graph();
        fixture.ci.repeatable.clear();
        fixture.config.max_retries = retries;
        fixture.local.capacity.memory_mib = fixture.ci.reserve_memory_mib + memory;
        let mut schedule = fixture.start();
        let first = schedule.next(now)?.unwrap();
        assert!(schedule.started(&first.key, now));
        let mut failed = success(&first.key);
        failed.exit_code = 137;
        failed.resource_failure = resource;
        assert_eq!(
            schedule.complete_verified(&failed, now, safe).verdict(),
            Verdict::Accepted
        );
        assert_eq!(
            schedule.complete_verified(&failed, now, true).verdict(),
            Verdict::Duplicate
        );
        if resource && safe && retries > 0 && memory > 64 {
            let second = schedule.next(now)?.unwrap();
            assert_eq!(second.key.task_id, "compile");
            assert_eq!(second.key.attempt, 2);
            assert_eq!(second.reservation.memory_mib, 128);
            assert_eq!(second.reservation.cpu, 2);
            assert!(schedule.started(&second.key, now));
            failed.key = second.key;
            schedule.complete_verified(&failed, now, true);
        }
        assert!(schedule.failure().is_some());
        assert!(schedule.next(now)?.is_none());
        assert!(!schedule.succeeded());
    }
    Ok(())
}
