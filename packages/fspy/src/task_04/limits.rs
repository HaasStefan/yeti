use std::cell::Cell;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use super::{Request, check};

const INTERVAL: Duration = Duration::from_millis(150);
const MAX_SAMPLES: usize = 256;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ResourceSample {
    elapsed_ms: u64,
    pub cpu_ms: u64,
    #[serde(rename = "memoryKiB")]
    memory_kib: u64,
}

struct Timeline {
    samples: Vec<ResourceSample>,
    ticks: u64,
    stride: u64,
}

impl Timeline {
    fn new(first: ResourceSample) -> Self {
        Self {
            samples: vec![first],
            ticks: 0,
            stride: 1,
        }
    }

    fn record(&mut self, sample: ResourceSample) {
        self.ticks += 1;
        if self.samples.len() == MAX_SAMPLES {
            let mut retain = false;
            self.samples.retain(|_| {
                retain = !retain;
                retain
            });
            self.stride *= 2;
        }
        if self.ticks.is_multiple_of(self.stride) {
            self.samples.push(sample);
        }
    }

    fn finish(mut self, last: ResourceSample) -> Vec<ResourceSample> {
        self.samples.truncate(MAX_SAMPLES - 1);
        self.samples.push(last);
        self.samples
    }
}

fn counter(path: &Path, file: &str, label: &str) -> Result<u64> {
    Ok(fs::read_to_string(path.join(file))?
        .lines()
        .find_map(|line| line.strip_prefix(label))
        .context("missing cgroup counter")?
        .parse()?)
}

fn sample(path: &Path, elapsed_ms: u64) -> Result<ResourceSample> {
    Ok(ResourceSample {
        elapsed_ms,
        cpu_ms: counter(path, "cpu.stat", "usage_usec ")? / 1000,
        memory_kib: counter(path, "memory.current", "")? / 1024,
    })
}

fn monotonic_ns() -> Result<u64> {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    check(unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) })?;
    Ok(u64::try_from(now.tv_sec)? * 1_000_000_000 + u64::try_from(now.tv_nsec)?)
}

pub(super) fn delegate() -> Result<PathBuf> {
    let current = fs::read_to_string("/proc/self/cgroup")?;
    let relative = current
        .trim()
        .strip_prefix("0::/")
        .context("require cgroup v2")?;
    ensure!(
        relative.ends_with("/yeti-fspyd.service") && !relative.contains(".."),
        "require delegated yeti-fspyd.service"
    );
    let base = Path::new("/sys/fs/cgroup").join(relative);
    let manager = base.join("manager");
    fs::create_dir_all(&manager)?;
    fs::write(manager.join("cgroup.procs"), "0")?;
    fs::write(base.join("cgroup.subtree_control"), "+cpu +memory +pids")?;
    Ok(base)
}

pub(super) struct Group(PathBuf, Cell<bool>);

impl Group {
    pub fn new(base: &Path, request: &Request) -> Result<Self> {
        let cpus = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
        let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        ensure!(
            cpus >= i64::from(request.cpu)
                && pages > 0
                && size > 0
                && pages as u64 * size as u64 >= request.memory_mib * 1024 * 1024,
            "reservation exceeds guest capacity"
        );
        let path = base.join(format!("task-{}", std::process::id()));
        fs::create_dir(&path)?;
        let group = Self(path, Cell::new(false));
        for (file, value) in [
            ("cpu.max", format!("{} 100000", request.cpu as u64 * 100000)),
            ("memory.max", (request.memory_mib * 1024 * 1024).to_string()),
            ("memory.swap.max", "0".into()),
            ("memory.oom.group", "1".into()),
            ("pids.max", "512".into()),
        ] {
            fs::write(group.0.join(file), value)?;
        }
        Ok(group)
    }

    pub fn id(&self) -> Result<u64> {
        Ok(self.0.metadata()?.ino())
    }

    pub fn add(&self, child: i32) -> Result<()> {
        fs::write(self.0.join("cgroup.procs"), child.to_string())?;
        self.1.set(true);
        Ok(())
    }

    pub fn kill_file(&self) -> PathBuf {
        self.0.join("cgroup.kill")
    }

    pub fn confirm_stop(&self) -> bool {
        self.1.get() && self.stop().is_ok()
    }

    pub fn stop(&self) -> Result<()> {
        if self.1.get() {
            fs::write(self.kill_file(), "1").context("cannot stop task cgroup")?;
            loop {
                if unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::__WALL) } >= 0 {
                    continue;
                }
                let error = std::io::Error::last_os_error();
                match error.raw_os_error() {
                    Some(libc::EINTR) => continue,
                    Some(libc::ECHILD) => break,
                    _ => return Err(error.into()),
                }
            }
            ensure!(
                counter(&self.0, "cgroup.events", "populated ")? == 0,
                "cannot confirm task cgroup exit"
            );
            self.1.set(false);
        }
        Ok(())
    }

    pub fn measure<T>(
        &self,
        run: impl FnOnce() -> Result<T>,
    ) -> Result<(T, u64, Vec<ResourceSample>)> {
        let path = &self.0;
        let mut timeline = Timeline::new(sample(path, 0)?);
        let origin = monotonic_ns()?;
        thread::scope(|scope| {
            let (stop, receiver) = mpsc::channel::<()>();
            let worker = thread::Builder::new().spawn_scoped(scope, move || -> Result<_> {
                let current = || sample(path, (monotonic_ns()? - origin) / 1_000_000);
                while let Err(mpsc::RecvTimeoutError::Timeout) = receiver.recv_timeout(INTERVAL) {
                    timeline.record(current()?);
                }
                Ok(timeline.finish(current()?))
            })?;
            let result = run();
            drop(stop);
            let samples = worker.join().ok().context("task sampler stopped")?;
            Ok((
                result?,
                origin,
                samples.context("missing task cgroup measurements")?,
            ))
        })
    }

    pub fn usage(&self) -> Result<(u64, bool)> {
        ensure!(
            counter(&self.0, "cgroup.events", "populated ")? == 0,
            "untracked descendant"
        );
        Ok((
            counter(&self.0, "memory.peak", "")? / 1024,
            counter(&self.0, "memory.events", "oom_kill ")? > 0,
        ))
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        let _ = self.stop();
        let _ = fs::remove_dir(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_04_long_resource_track_retains_real_endpoints_and_interior() {
        let point = |n| ResourceSample {
            elapsed_ms: n,
            cpu_ms: n / 2,
            memory_kib: n % 73,
        };
        let mut track = Timeline::new(point(0));
        for tick in 1..10_000 {
            track.record(point(tick));
        }
        let samples = track.finish(point(10_000));
        assert!(samples.len() <= MAX_SAMPLES);
        assert_eq!(samples.first().unwrap().elapsed_ms, 0);
        assert_eq!(samples.last().unwrap().elapsed_ms, 10_000);
        assert!(
            samples
                .windows(2)
                .all(|pair| pair[0].elapsed_ms < pair[1].elapsed_ms)
        );
        assert!(
            samples
                .iter()
                .any(|s| (4_900..5_100).contains(&s.elapsed_ms))
        );
        assert!(samples.iter().all(|s| s.memory_kib == s.elapsed_ms % 73));
    }
}
