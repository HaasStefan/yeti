use std::fs::{self, File};
use std::io::{BufRead, BufReader, ErrorKind};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use rustix::process::{getegid, geteuid};

use crate::task_05_history::{GuestWriter, Store};

#[cfg(test)]
mod tests;

const PERIOD: Duration = Duration::from_millis(150);
const WINDOW: u32 = 1024;
const MAX_POINTS: u32 = 65_536;

struct Reading {
    busy: u64,
    memory_kib: u64,
}

fn busy_ticks(line: &str) -> Result<u64> {
    let mut fields = line.split_ascii_whitespace();
    ensure!(
        fields.next() == Some("cpu"),
        "missing aggregate CPU counters"
    );
    let mut busy = 0u64;
    for index in 0..8 {
        let ticks = fields
            .next()
            .context("incomplete CPU counters")?
            .parse::<u64>()?;
        if matches!(index, 0..=2 | 5 | 6) {
            busy = busy.checked_add(ticks).context("CPU counter overflow")?;
        }
    }
    Ok(busy)
}

fn used_memory(input: impl BufRead) -> Result<u64> {
    let mut total = None;
    let mut available = None;
    for line in input.lines() {
        let line = line?;
        let mut fields = line.split_ascii_whitespace();
        let value = match fields.next() {
            Some("MemTotal:") => &mut total,
            Some("MemAvailable:") => &mut available,
            _ => continue,
        };
        let kib = fields
            .next()
            .context("missing memory counter")?
            .parse::<u64>()?;
        ensure!(
            fields.next() == Some("kB") && fields.next().is_none() && value.is_none(),
            "expected one memory counter in KiB"
        );
        *value = Some(kib);
        if let (Some(total), Some(available)) = (total, available) {
            ensure!(total > 0, "invalid MemTotal");
            return total
                .checked_sub(available)
                .context("MemAvailable exceeds MemTotal");
        }
    }
    anyhow::bail!("missing MemTotal or MemAvailable")
}

fn read() -> Result<Reading> {
    let mut aggregate = String::new();
    BufReader::new(File::open("/proc/stat").context("open /proc/stat")?)
        .read_line(&mut aggregate)?;
    let memory = File::open("/proc/meminfo").context("open /proc/meminfo")?;
    Ok(Reading {
        busy: busy_ticks(&aggregate).context("read /proc/stat")?,
        memory_kib: used_memory(BufReader::new(memory)).context("read /proc/meminfo")?,
    })
}

pub(super) struct Source {
    initial: Reading,
    hz: u64,
    read: fn() -> Result<Reading>,
}

pub(super) fn detect() -> Result<Option<Source>> {
    if !cfg!(target_os = "linux") || geteuid().as_raw() != 1001 || getegid().as_raw() != 1001 {
        return Ok(None);
    }
    match fs::read("/etc/yeti/task-guest-v1") {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        result => ensure!(
            result.context("read guest marker")? == b"1\n",
            "invalid Yeti guest marker"
        ),
    }
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    ensure!(hz > 0, "guest clock tick frequency is unavailable");
    Ok(Some(Source {
        initial: read()?,
        hz: hz as u64,
        read,
    }))
}

impl Source {
    fn sample(&self, writer: &GuestWriter, clock: Instant, previous: &mut u64) -> Result<u64> {
        let current = (self.read)()?;
        let elapsed = clock.elapsed().as_millis() as u64;
        ensure!(current.busy >= *previous, "guest CPU counter decreased");
        let ticks = current.busy - self.initial.busy;
        let cpu_ms = u64::try_from(u128::from(ticks) * 1000 / u128::from(self.hz))?;
        writer.sample(elapsed, cpu_ms, current.memory_kib)?;
        *previous = current.busy;
        Ok(elapsed)
    }

    fn track(self, writer: GuestWriter, clock: Instant, stop: mpsc::Receiver<()>) -> Result<u64> {
        let mut previous = self.initial.busy;
        let mut delay = PERIOD.saturating_sub(clock.elapsed());
        let mut saved = 0;
        while matches!(stop.recv_timeout(delay), Err(RecvTimeoutError::Timeout)) {
            if saved < MAX_POINTS - 2 {
                self.sample(&writer, clock, &mut previous)?;
                saved += 1;
            }
            delay = PERIOD * (1 << (saved / WINDOW).min(31));
        }
        self.sample(&writer, clock, &mut previous)
    }
}

pub(super) fn monitor<T>(
    source: Result<Option<Source>>,
    store: &Store,
    run_id: &str,
    clock: Instant,
    work: impl FnOnce() -> T,
) -> (T, Result<u64>) {
    let start = |source: Source| -> Result<_> {
        let writer = store.guest_writer(run_id)?;
        writer.sample(0, 0, source.initial.memory_kib)?;
        Ok((source, writer))
    };
    let (source, writer) = match source.and_then(|source| source.map(start).transpose()) {
        Ok(None) => return (work(), Ok(clock.elapsed().as_millis() as u64)),
        Err(error) => return (work(), Err(error)),
        Ok(Some(pair)) => pair,
    };
    thread::scope(|scope| {
        let (stop, receiver) = mpsc::channel();
        let sampler = thread::Builder::new()
            .name("yeti-guest-resource".into())
            .spawn_scoped(scope, move || source.track(writer, clock, receiver));
        let result = work();
        drop(stop);
        let end = sampler.context("start guest sampler").and_then(|handle| {
            handle
                .join()
                .map_err(|_| anyhow::anyhow!("guest sampler stopped"))?
        });
        (result, end)
    })
}
