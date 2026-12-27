use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};

use super::{MAX_REQUEST, Request, limits::Group};

pub(super) struct Control<'a>(Option<&'a UnixStream>);

pub(super) fn receive(mut stream: &UnixStream) -> Result<(Request, Control<'_>)> {
    let mut first = [0];
    stream.read_exact(&mut first)?;
    let (version, data) = if first[0] == 0 {
        let mut len = [0; 4];
        stream.read_exact(&mut len)?;
        let size = u32::from_be_bytes(len) as usize;
        ensure!(size <= MAX_REQUEST, "fspy request exceeds limit");
        let mut bytes = vec![0; size];
        stream.read_exact(&mut bytes)?;
        (2, bytes)
    } else {
        let mut bytes = first.to_vec();
        stream.take(MAX_REQUEST as u64).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= MAX_REQUEST, "fspy request exceeds limit");
        (1, bytes)
    };
    let request: Request = serde_json::from_slice(&data).context("invalid fspy request")?;
    ensure!(
        request.version == version,
        "invalid fspy request framing or version"
    );
    Ok((request, Control((version == 2).then_some(stream))))
}

impl Control<'_> {
    pub fn stopped(&self) -> Result<bool> {
        let Some(stream) = self.0 else {
            return Ok(false);
        };
        let mut byte = 0_u8;
        loop {
            let received = unsafe {
                libc::recv(
                    stream.as_raw_fd(),
                    (&raw mut byte).cast(),
                    1,
                    libc::MSG_PEEK | libc::MSG_DONTWAIT,
                )
            };
            match received {
                0 => return Ok(true),
                -1 => match io::Error::last_os_error().kind() {
                    io::ErrorKind::WouldBlock => return Ok(false),
                    io::ErrorKind::Interrupted => continue,
                    io::ErrorKind::ConnectionReset => return Ok(true),
                    _ => bail!("lost fspy control channel"),
                },
                _ => bail!("unexpected fspy control payload"),
            }
        }
    }

    pub fn guard<T>(&self, group: &Group, run: impl FnOnce() -> Result<T>) -> Result<Option<T>> {
        if self.0.is_none() {
            return run().map(Some);
        }
        if self.stopped()? {
            group.stop()?;
            return Ok(None);
        }
        let kill = group.kill_file();
        thread::scope(|scope| {
            let (done, receiver) = mpsc::channel::<()>();
            let watcher = thread::Builder::new().spawn_scoped(scope, move || {
                while let Err(mpsc::RecvTimeoutError::Timeout) =
                    receiver.recv_timeout(Duration::from_millis(25))
                {
                    let stop = self.stopped();
                    if !matches!(stop, Ok(false)) {
                        std::fs::write(&kill, "1").context("cannot stop task cgroup")?;
                        return stop;
                    }
                }
                self.stopped()
            })?;
            let result = run();
            drop(done);
            if watcher
                .join()
                .ok()
                .context("task control watcher failed")??
            {
                group.stop()?;
                Ok(None)
            } else {
                result.map(Some)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;
    use std::net::Shutdown;

    fn request(version: u32) -> serde_json::Value {
        json!({"version":version,"view":"12345678-0000-0000-0000-000000000000",
            "cwd":".","command":["true"],"env":{},"cpu":1,"memory_mib":128})
    }

    fn framed(mut stream: &UnixStream, value: serde_json::Value) -> Result<()> {
        let data = serde_json::to_vec(&value)?;
        stream.write_all(&[0])?;
        stream.write_all(&(data.len() as u32).to_be_bytes())?;
        stream.write_all(&data)?;
        Ok(())
    }

    #[test]
    fn task_04_control_failure_excludes_raw_error_and_retains_stop_status() {
        use super::super::{Failure, trace::Reason};
        let mut failure = Failure {
            code: "fspy_ready",
            stopped: true,
        };
        let error = anyhow::anyhow!("task arguments and private paths");
        assert_eq!(
            failure.reply(&error),
            json!({"version":2,"code":"fspy_ready","stopped":true})
        );
        failure.stopped = false;
        let error = error.context(Reason("fspy_operand_syscall_16".into()));
        assert_eq!(
            failure.reply(&error),
            json!({"version":2,"code":"fspy_operand_syscall_16","stopped":false})
        );
    }

    #[test]
    fn task_04_only_framed_requests_cancel_on_write_closure() -> Result<()> {
        let (client, service) = UnixStream::pair()?;
        serde_json::to_writer(&client, &request(1))?;
        client.shutdown(Shutdown::Write)?;
        let (_, ordinary) = receive(&service)?;
        assert!(!ordinary.stopped()?);
        for half_close in [true, false] {
            let (client, service) = UnixStream::pair()?;
            framed(&client, request(2))?;
            let (_, control) = receive(&service)?;
            assert!(!control.stopped()?);
            if half_close {
                client.shutdown(Shutdown::Write)?;
            } else {
                drop(client);
            }
            assert!(control.stopped()?);
        }
        Ok(())
    }

    #[test]
    fn task_04_no_target_selection_or_second_request() -> Result<()> {
        for field in ["pid", "path", "cgroup"] {
            let mut targeted = request(2);
            targeted[field] = json!("other");
            let (client, service) = UnixStream::pair()?;
            framed(&client, targeted)?;
            assert!(receive(&service).is_err());
        }
        let (client, service) = UnixStream::pair()?;
        framed(&client, request(1))?;
        assert!(receive(&service).is_err());
        let (client, service) = UnixStream::pair()?;
        framed(&client, request(2))?;
        framed(&client, request(2))?;
        assert!(receive(&service)?.1.stopped().is_err());
        Ok(())
    }
}
