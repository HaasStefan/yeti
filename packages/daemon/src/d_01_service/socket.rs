use std::fs;
use std::io::{self, Read, Write};
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, chown};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use yeti_protocol::{ErrorCode, Reply, SOCKET_PATH, read_request, write_reply};

use super::{Service, failure, host};

struct Timed<'a> {
    stream: &'a UnixStream,
    end: Instant,
}

impl<'a> Timed<'a> {
    fn new(stream: &'a UnixStream) -> Self {
        Self {
            stream,
            end: Instant::now() + Duration::from_secs(5),
        }
    }

    fn remaining(&self) -> io::Result<Duration> {
        self.end
            .checked_duration_since(Instant::now())
            .filter(|time| !time.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}

impl Read for Timed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.remaining()?))?;
        self.stream.read(buf)
    }
}

impl Write for Timed<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.remaining()?))?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

fn peer(stream: &UnixStream) -> Result<libc::ucred> {
    let mut data = MaybeUninit::<libc::ucred>::uninit();
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;
    let status = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error().into());
    }
    ensure!(
        size as usize == size_of::<libc::ucred>(),
        "missing peer credentials"
    );
    Ok(unsafe { data.assume_init() })
}

fn handle(stream: &UnixStream, service: &Mutex<Service>) -> Result<Reply> {
    let peer = peer(stream)?;
    let request = match read_request(Timed::new(stream)) {
        Ok(request) => request,
        Err(error) => return Ok(Reply::error(ErrorCode::Invalid, error.to_string())),
    };
    let service = service
        .lock()
        .map_err(|_| anyhow::anyhow!("registry lock poisoned"))?;
    if !(1..u32::MAX).contains(&peer.gid)
        || !service
            .config
            .repositories
            .values()
            .any(|repo| repo.uids.contains(&peer.uid))
    {
        return Ok(Reply::error(ErrorCode::Denied, "User access denied."));
    }
    service.process(peer.uid, peer.gid, request)
}

pub(super) fn serve(service: Service) -> Result<()> {
    let path = Path::new(SOCKET_PATH);
    host::controlled(path.parent().context("missing socket parent")?)?;
    if host::present(path)? {
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.file_type().is_socket() && meta.uid() == 0,
            "unexpected socket path"
        );
        fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    chown(path, None, Some(unsafe { libc::getegid() }))?;
    host::chmod(path, 0o660)?;
    eprintln!("yetid: listening at {SOCKET_PATH}");
    let service = Mutex::new(service);
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for stream in listener.incoming() {
                    let stream = match stream {
                        Ok(stream) => stream,
                        Err(error) => {
                            eprintln!("yetid: accept: {error}");
                            thread::sleep(Duration::from_millis(100));
                            continue;
                        }
                    };
                    let reply = handle(&stream, &service).unwrap_or_else(|error| failure(&error));
                    if let Err(error) = write_reply(Timed::new(&stream), &reply) {
                        eprintln!("yetid: reply: {error}");
                    }
                }
            });
        }
    });
    Ok(())
}
