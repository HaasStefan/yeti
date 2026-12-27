use anyhow::Result;
use std::fs;
use std::process::Command;
use yeti_bench::{Fixture, Method, Profile, STAGES, Stage};

struct TestRepo(Fixture);

impl TestRepo {
    fn new(profile: Profile) -> Result<Self> {
        let root = std::env::current_exe()?
            .with_file_name(format!("perf-01-{profile:?}-{}", std::process::id()));
        fs::create_dir(&root)?;
        let repo = Self(Fixture {
            root,
            method: Method::Git,
            profile,
            count: profile.counts()[0],
        });
        fs::create_dir(repo.0.root.join("repo"))?;
        fs::create_dir(repo.0.root.join("worktrees"))?;
        Ok(repo)
    }
}

impl Drop for TestRepo {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0.root).unwrap();
    }
}

#[test]
fn perf_01_linked_worktrees() -> Result<()> {
    let repo = TestRepo::new(Profile::Smoke)?;
    let fixture = &repo.0;
    let mut views = Vec::new();
    for stage in STAGES {
        let mut flushes = 0;
        let action = fixture.run(stage, &views, || {
            flushes += 1;
            if stage == Stage::Edit && flushes == 1 {
                assert_eq!(fs::read(views[0].join("input"))?, b"a");
                assert_eq!(fs::read(views[1].join("input"))?, b"0");
            }
            Ok(())
        })?;
        if stage == Stage::Initial {
            assert_eq!(flushes, 1);
            assert!(fixture.run(Stage::Initial, &[], || Ok(())).is_err());
        } else if stage == Stage::Cleanup {
            assert_eq!(flushes, 2);
            assert!(
                fs::read_dir(fixture.root.join("worktrees"))?
                    .next()
                    .is_none()
            );
        } else {
            assert_eq!(flushes, 2);
            assert_eq!(action.views.len(), 2);
            for view in &action.views {
                assert!(view.join(".git").is_file());
            }
            if stage == Stage::Build {
                assert_eq!(fs::read(action.views[0].join("input"))?, b"a");
                assert_eq!(fs::read(action.views[1].join("input"))?, b"b");
                assert_eq!(fs::read(fixture.root.join("repo/input"))?, b"0");
            }
        }
        views = action.views;
    }
    Ok(())
}

#[test]
#[ignore = "creates the full release fixture"]
fn perf_01_full_source() -> Result<()> {
    let repo = TestRepo::new(Profile::Full)?;
    repo.0.run(Stage::Initial, &[], || Ok(()))?;
    Ok(())
}

#[test]
fn perf_01_rejects_incomplete_release() -> Result<()> {
    let result = Command::new(env!("CARGO_BIN_EXE_yeti-bench"))
        .args(["summary", "full", &"1".repeat(40)])
        .output()?;
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8(result.stderr)?.contains("incomplete trial matrix"));
    Ok(())
}
