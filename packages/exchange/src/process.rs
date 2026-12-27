use anyhow::{Context, Result, ensure};
use std::io::Read;
use std::process::{ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

pub const FRAME: u64 = 1024 * 1024;
pub const PACK: u64 = 8 * 1024 * 1024 * 1024;
pub const TIMEOUT: Duration = Duration::from_secs(300);

pub fn bytes(input: impl Read) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    input.take(FRAME + 1).read_to_end(&mut output)?;
    ensure!(output.len() as u64 <= FRAME, "Output exceeds 1 MiB.");
    Ok(output)
}

fn reader<T: Send + 'static>(
    read: impl FnOnce() -> Result<T> + Send + 'static,
) -> mpsc::Receiver<Result<T>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(read());
    });
    rx
}

pub fn invoke<T: Send + 'static>(
    command: &mut Command,
    timeout: Duration,
    read: impl FnOnce(ChildStdout) -> Result<T> + Send + 'static,
) -> Result<(ExitStatus, T, Vec<u8>)> {
    let mut child = command.stdout(Stdio::piped()).spawn()?;
    let stdout = child.stdout.take().unwrap();
    let out = reader(move || read(stdout));
    let err = child.stderr.take().map(|pipe| reader(move || bytes(pipe)));
    let deadline = Instant::now() + timeout;
    let remaining = || deadline.saturating_duration_since(Instant::now());
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if !remaining().is_zero() => thread::sleep(Duration::from_millis(5)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                result?.context("Command timed out.")?;
            }
        }
    };
    let stdout = out.recv_timeout(remaining())??;
    let stderr = match err {
        Some(rx) => rx.recv_timeout(remaining())??,
        None => Vec::new(),
    };
    Ok((status, stdout, stderr))
}
