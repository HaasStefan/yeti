mod disk;
mod report;

use anyhow::{Context, Result, bail, ensure};
use disk::{FIXTURE, Layout, SERVICE};
use report::{Conditions, Record, Sample, summarize, valid_revision};
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use yeti_bench::{Action, Fixture, Method, Profile, STAGES, Stage, Timing, output, verify_source};

const USAGE: &str = "yeti-bench run full|smoke git|yeti COUNT TRIAL REVISION\n\
                     yeti-bench summary full|smoke REVISION RECORD.json...";
const SOCKET: &str = "/run/yeti/daemon.sock";

fn profile(value: &str) -> Result<Profile> {
    match value {
        "full" => Ok(Profile::Full),
        "smoke" => Ok(Profile::Smoke),
        _ => bail!(USAGE),
    }
}

fn vm(user: &str) -> Result<()> {
    let marker = Path::new("/run/perf-01");
    let meta = marker
        .symlink_metadata()
        .context("disposable VM marker missing")?;
    ensure!(meta.is_file() && meta.uid() == 0 && meta.mode() & 0o022 == 0);
    ensure!(fs::read_to_string(marker)? == "disposable PERF-01\n");
    ensure!(output(Command::new("id").arg("-un"))?.trim() == user);
    ensure!(env::consts::OS == "linux" && Path::new("/run/current-system").is_symlink());
    let meta = fs::symlink_metadata(SERVICE)?;
    ensure!(meta.is_dir() && meta.uid() == 0 && meta.mode() & 0o022 == 0);
    ensure!(
        meta.dev() == fs::metadata("/dev/disk/by-id/virtio-yeti-data")?.rdev(),
        "wrong VM disk"
    );
    Ok(())
}

fn as_agent() -> Command {
    let mut cmd = Command::new("runuser");
    cmd.args(["-u", "bench", "--"]);
    cmd
}

#[cfg(target_os = "linux")]
fn flush() -> Result<()> {
    rustix::fs::syncfs(fs::File::open(FIXTURE)?).context("flush benchmark filesystem")
}

#[cfg(not(target_os = "linux"))]
fn flush() -> Result<()> {
    bail!("PERF-01 measurements require a Linux VM")
}

fn verify_registration(repo: &Path) -> Result<()> {
    for dir in repo.join(".git/objects").ancestors() {
        let meta = dir.symlink_metadata()?;
        ensure!(
            meta.is_dir() && meta.uid() == 0 && meta.mode() & 0o022 == 0,
            "invalid registered repository directory: {}",
            dir.display()
        );
    }
    let config = repo.join(".git/config").symlink_metadata()?;
    ensure!(
        config.is_file() && config.uid() == 0 && config.mode() & 0o022 == 0,
        "invalid registered repository configuration"
    );
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Request {
    profile: Profile,
    method: Method,
    count: usize,
    stage: Stage,
    previous: Vec<PathBuf>,
}

fn worker(request: Request) -> Result<Action> {
    vm("bench")?;
    ensure!(output(Command::new("id").arg("-u"))?.trim() != "0");
    Fixture {
        root: FIXTURE.into(),
        profile: request.profile,
        method: request.method,
        count: request.count,
    }
    .run(request.stage, &request.previous, flush)
}

fn run(
    profile: Profile,
    method: Method,
    count: usize,
    trial: usize,
    revision: &str,
) -> Result<Record> {
    ensure!(
        valid_revision(revision)
            && profile.counts().contains(&count)
            && (1..=profile.trials()).contains(&trial),
        USAGE
    );
    vm("root")?;
    let options = Layout::read(method, &[])?.options;
    ensure!(
        !Path::new(SOCKET).try_exists()?,
        "stop the service before the trial"
    );
    for entry in fs::read_dir(SERVICE)? {
        let entry = entry?;
        ensure!(
            entry.file_name() == "lost+found"
                && entry.file_type()?.is_dir()
                && fs::read_dir(entry.path())?.next().is_none(),
            "nonempty VM disk"
        );
    }
    fs::create_dir(FIXTURE)?;
    fs::set_permissions(FIXTURE, fs::Permissions::from_mode(0o755))?;
    let repo = Path::new(FIXTURE).join("repo");
    for dir in [&repo, &Path::new(FIXTURE).join("worktrees")] {
        fs::create_dir(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755))?;
        output(Command::new("chown").arg("bench").arg(dir))?;
    }
    let (modules, binary_bytes) = profile.dimensions();
    let mut conditions = Conditions {
        revision: revision.into(),
        image: fs::canonicalize("/run/current-system")?
            .display()
            .to_string(),
        kernel: output(Command::new("uname").args(["-rm"]))?.trim().into(),
        git: output(as_agent().args(["git", "--version"]))?.trim().into(),
        rustc: output(as_agent().args(["rustc", "-vV"]))?.trim().into(),
        agent: output(as_agent().arg("id"))?.trim().into(),
        geometry: output(Command::new("stat").args(["-f", "-c", "%S:%c", SERVICE]))?
            .trim()
            .into(),
        ext4: options,
        capacity: 0,
        profile,
        modules,
        binary_bytes,
        commit: String::new(),
    };
    let mut samples = Vec::new();
    let mut views = Vec::new();
    for stage in STAGES {
        let mut timing = Timing::default();
        if stage == Stage::Create && method == Method::Yeti {
            verify_registration(&repo)?;
            let start = Instant::now();
            output(Command::new("systemctl").args(["start", "yetid.service"]))?;
            while !Path::new(SOCKET).try_exists()? {
                ensure!(
                    start.elapsed() < Duration::from_secs(60),
                    "service startup timed out"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            timing.finish(start, flush)?;
            ensure!(fs::symlink_metadata(SOCKET)?.file_type().is_socket());
        }
        let request = Request {
            profile,
            method,
            count,
            stage,
            previous: views.clone(),
        };
        let action: Action = serde_json::from_str(
            &output(
                as_agent()
                    .arg(env::current_exe()?)
                    .arg("worker")
                    .arg(serde_json::to_string(&request)?),
            )
            .with_context(|| format!("{stage:?}"))?,
        )?;
        timing.operation_ns += action.timing.operation_ns;
        timing.flush_ns += action.timing.flush_ns;
        match stage {
            Stage::Initial => {
                ensure!(valid_revision(&action.commit));
                conditions.commit = action.commit.clone();
                if method == Method::Yeti {
                    let start = Instant::now();
                    output(Command::new("chown").args(["-hR", "root:root"]).arg(&repo))?;
                    timing.finish(start, flush)?;
                }
            }
            Stage::Create => {
                ensure!(action.views.len() == count);
                views = action.views.clone();
            }
            Stage::Cleanup => views.clear(),
            _ => {}
        }
        ensure!(
            action.views == views && action.commit == conditions.commit,
            "changed workspace identity"
        );
        let layout = Layout::read(method, &views)?;
        ensure!(layout.options == conditions.ext4);
        let base = Path::new(SERVICE)
            .join("bases/bench")
            .join(&conditions.commit);
        if method == Method::Yeti && !views.is_empty() {
            verify_source(&base.join("tree"), profile)?;
        }
        let (bytes, capacity, used) = layout.measure(&base, &views)?;
        if stage == Stage::Initial {
            conditions.capacity = capacity;
        }
        ensure!(conditions.capacity == capacity);
        samples.push(Sample::new(stage, timing, bytes, used, samples.first())?);
    }
    let record = Record {
        conditions,
        boot_id: fs::read_to_string("/proc/sys/kernel/random/boot_id")?
            .trim()
            .into(),
        method,
        count,
        trial,
        peak_bytes: samples.iter().map(|s| s.total_bytes).max().unwrap(),
        samples,
    };
    record.validate()?;
    Ok(record)
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [op, mode, method, count, trial, revision] if op == "run" => {
            let method = match method.as_str() {
                "git" => Method::Git,
                "yeti" => Method::Yeti,
                _ => bail!(USAGE),
            };
            let record = run(
                profile(mode)?,
                method,
                count.parse()?,
                trial.parse()?,
                revision,
            )?;
            println!("{}", serde_json::to_string(&record)?);
        }
        [op, request] if op == "worker" => {
            let action = worker(serde_json::from_str(request)?)?;
            println!("{}", serde_json::to_string(&action)?);
        }
        [op, mode, revision, files @ ..] if op == "summary" => {
            let mut records = Vec::new();
            for path in files {
                records
                    .push(serde_json::from_slice(&fs::read(path)?).with_context(|| path.clone())?);
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&summarize(profile(mode)?, revision, &records)?)?
            );
        }
        _ => bail!(USAGE),
    }
    Ok(())
}
