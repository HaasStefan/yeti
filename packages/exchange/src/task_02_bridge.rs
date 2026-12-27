use crate::con_04_exchange::{Request, encode, reply};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::io::{self, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use std::time::Duration;

const CHANNELS: usize = 16;
const CHUNK: usize = 16 * 1024;
const OPEN: u16 = u16::MAX;
const IDLE: Duration = Duration::from_secs(60);
const WRITE: Duration = Duration::from_secs(1);

pub struct Dashboard {
    ready: Value,
    child: Child,
    output: Option<BufReader<ChildStdout>>,
}

impl Drop for Dashboard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Dashboard {
    pub fn ready(&self) -> &Value {
        &self.ready
    }

    pub fn start(mut ssh: Command, workspace: String, port: u16) -> Result<Self> {
        Self::spawn(&mut ssh, port, Some(Request::Dashboard { workspace, port }))
    }

    pub(crate) fn spawn(cmd: &mut Command, port: u16, request: Option<Request>) -> Result<Self> {
        ensure!(port != 0, "Select a loopback port.");
        let timeout = Duration::from_secs(if request.is_some() { 90 } else { 15 });
        let child = cmd
            .stdin(if request.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut session = Self {
            child,
            ready: Value::Null,
            output: None,
        };
        if let Some(request) = request {
            session
                .child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(&encode(&request)?)?;
        }
        let mut input = BufReader::new(session.child.stdout.take().unwrap());
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send((reply(&mut input), input));
        });
        let (ready, input) = rx.recv_timeout(timeout)?;
        session.ready = ready?;
        if session.ready["ok"] == true {
            let authority = if port == 80 {
                "127.0.0.1".into()
            } else {
                format!("127.0.0.1:{port}")
            };
            ensure!(
                session.ready
                    == json!({"version":1,"ok":true,"data":{"url":format!("http://{authority}/")}})
                    && session.child.try_wait()?.is_none(),
                "Unexpected dashboard response."
            );
        }
        session.output = Some(input);
        Ok(session)
    }

    pub fn serve(mut self, listener: TcpListener) -> Result<()> {
        ensure!(
            self.ready["ok"] == true && listener.local_addr()?.ip() == Ipv4Addr::LOCALHOST,
            "Dashboard is not ready."
        );
        let input = self.output.take().unwrap();
        let output = self.child.stdin.take().unwrap();
        let (tx, rx) = mpsc::sync_channel(32);
        let sockets = tx.clone();
        thread::spawn(move || {
            for connection in listener.incoming() {
                let Ok(stream) = connection else { break };
                if stream
                    .peer_addr()
                    .is_ok_and(|a| a.ip() == Ipv4Addr::LOCALHOST)
                    && sockets.send(Event::Accept(stream)).is_err()
                {
                    return;
                }
            }
            let _ = sockets.send(Event::End);
        });
        relay(
            input,
            output,
            tx,
            rx,
            || self.child.try_wait(),
            || anyhow::bail!("Unexpected guest channel."),
        )
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn guest(mut self, socket: &std::path::Path) -> Result<()> {
        use std::os::fd::AsRawFd;
        use std::os::unix::net::UnixStream;

        let pid = self.child.id();
        let connect = || {
            let stream = UnixStream::connect(socket)?;
            let mut peer = libc::ucred {
                pid: 0,
                uid: 0,
                gid: 0,
            };
            let mut len = size_of::<libc::ucred>() as libc::socklen_t;
            let result = unsafe {
                libc::getsockopt(
                    stream.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_PEERCRED,
                    (&raw mut peer).cast(),
                    &mut len,
                )
            };
            ensure!(
                result == 0 && peer.pid as u32 == pid && peer.uid == 1001,
                "Unexpected dashboard owner."
            );
            Ok(Socket::Guest(stream))
        };
        drop(connect()?);
        let mut output = io::stdout();
        output.write_all(&encode(&self.ready)?)?;
        output.flush()?;
        let (tx, rx) = mpsc::sync_channel(32);
        let _ = relay(
            io::stdin(),
            output,
            tx,
            rx,
            || self.child.try_wait(),
            connect,
        );
        Ok(())
    }
}

fn relay(
    input: impl Read + Send + 'static,
    mut output: impl Write,
    tx: SyncSender<Event>,
    rx: mpsc::Receiver<Event>,
    mut status: impl FnMut() -> io::Result<Option<std::process::ExitStatus>>,
    connect: impl Fn() -> Result<Socket>,
) -> Result<()> {
    let frames = tx.clone();
    thread::spawn(move || {
        let _ = receive(input, &frames);
        let _ = frames.send(Event::End);
    });
    let mut channels: [Option<Channel>; CHANNELS] = std::array::from_fn(|_| None);
    while status()?.is_none() {
        let Ok(event) = rx.recv_timeout(Duration::from_millis(100)) else {
            continue;
        };
        match event {
            Event::End => break,
            Event::Accept(stream) => {
                let Some(id) = channels.iter().position(Option::is_none) else {
                    continue;
                };
                channels[id] = Some(Channel::new(id, Socket::Host(stream), tx.clone())?);
                send(&mut output, id, OPEN, &[])?;
            }
            Event::Open(id) => {
                ensure!(channels[id].is_none(), "Duplicate channel.");
                channels[id] = Some(Channel::new(id, connect()?, tx.clone())?);
            }
            Event::Data(id, local, bytes) => {
                let channel = channels[id].as_mut().context("Unknown channel.")?;
                ensure!(channel.closed != Some(local), "Closed channel.");
                if local {
                    send(&mut output, id, bytes.len() as u16, &bytes)?;
                } else if bytes.is_empty() {
                    channel.socket.shutdown(Shutdown::Write);
                } else if channel.socket.write_all(&bytes).is_err() {
                    channel.socket.shutdown(Shutdown::Both);
                }
                if bytes.is_empty() {
                    if channel.closed.is_some() {
                        channels[id] = None;
                    } else {
                        channel.closed = Some(local);
                    }
                }
            }
        }
    }
    Ok(())
}

enum Event {
    Accept(TcpStream),
    Open(usize),
    Data(usize, bool, Vec<u8>),
    End,
}

fn send(output: &mut impl Write, id: usize, len: u16, bytes: &[u8]) -> io::Result<()> {
    let [high, low] = len.to_be_bytes();
    output.write_all(&[id as u8, high, low])?;
    output.write_all(bytes)?;
    output.flush()
}

fn receive(mut input: impl Read, tx: &SyncSender<Event>) -> Result<()> {
    loop {
        let mut header = [0; 3];
        input.read_exact(&mut header)?;
        let id = usize::from(header[0]);
        let len = u16::from_be_bytes([header[1], header[2]]);
        ensure!(id < CHANNELS, "Invalid channel.");
        if len == OPEN {
            tx.send(Event::Open(id))?;
        } else {
            ensure!(usize::from(len) <= CHUNK, "Invalid dashboard frame.");
            let mut bytes = vec![0; usize::from(len)];
            input.read_exact(&mut bytes)?;
            tx.send(Event::Data(id, false, bytes))?;
        }
    }
}

enum Socket {
    Host(TcpStream),
    #[cfg(target_os = "linux")]
    Guest(std::os::unix::net::UnixStream),
}

impl Socket {
    fn shutdown(&self, how: Shutdown) {
        let _ = match self {
            Self::Host(s) => s.shutdown(how),
            #[cfg(target_os = "linux")]
            Self::Guest(s) => s.shutdown(how),
        };
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self {
            Self::Host(s) => s.write_all(bytes),
            #[cfg(target_os = "linux")]
            Self::Guest(s) => s.write_all(bytes),
        }
    }
}

struct Channel {
    socket: Socket,
    closed: Option<bool>,
}

impl Drop for Channel {
    fn drop(&mut self) {
        self.socket.shutdown(Shutdown::Both);
    }
}

impl Channel {
    fn new(id: usize, socket: Socket, tx: SyncSender<Event>) -> io::Result<Self> {
        let mut reader: Box<dyn Read + Send> = match &socket {
            Socket::Host(s) => {
                s.set_read_timeout(Some(IDLE))?;
                s.set_write_timeout(Some(WRITE))?;
                Box::new(s.try_clone()?)
            }
            #[cfg(target_os = "linux")]
            Socket::Guest(s) => {
                s.set_read_timeout(Some(IDLE))?;
                s.set_write_timeout(Some(WRITE))?;
                Box::new(s.try_clone()?)
            }
        };
        thread::Builder::new().spawn(move || {
            let mut buffer = [0; CHUNK];
            loop {
                let n = reader.read(&mut buffer).unwrap_or_default();
                if tx
                    .send(Event::Data(id, true, buffer[..n].to_vec()))
                    .is_err()
                    || n == 0
                {
                    return;
                }
            }
        })?;
        Ok(Self {
            socket,
            closed: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> io::Result<(TcpStream, TcpStream)> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let client = TcpStream::connect(listener.local_addr()?)?;
        let (server, _) = listener.accept()?;
        client.set_read_timeout(Some(Duration::from_secs(5)))?;
        server.set_read_timeout(Some(Duration::from_secs(5)))?;
        Ok((client, server))
    }

    #[test]
    fn task_02_dashboard_parallel_channels() -> Result<()> {
        let (host, guest) = pair()?;
        let stop = host.try_clone()?;
        let (accept, clients) = mpsc::sync_channel(32);
        let tx = accept.clone();
        let sender = thread::spawn(move || {
            relay(
                host.try_clone()?,
                host,
                tx,
                clients,
                || Ok(None),
                || anyhow::bail!("Unexpected open."),
            )
        });
        let (sockets, server) = mpsc::channel();
        let receiver = thread::spawn(move || {
            let (tx, rx) = mpsc::sync_channel(32);
            relay(
                guest.try_clone()?,
                guest,
                tx,
                rx,
                || Ok(None),
                || {
                    let (stream, peer) = pair()?;
                    sockets.send(peer)?;
                    Ok(Socket::Host(stream))
                },
            )
        });
        let connect = || -> Result<_> {
            let (client, stream) = pair()?;
            accept.send(Event::Accept(stream))?;
            Ok((client, server.recv_timeout(Duration::from_secs(5))?))
        };
        let (mut first, mut slow) = connect()?;
        let (mut second, mut fast) = connect()?;
        first.write_all(b"GET /")?;
        second.write_all(b"POST /api/cancel")?;
        second.shutdown(Shutdown::Write)?;
        assert_eq!(io::read_to_string(fast.try_clone()?)?, "POST /api/cancel");
        fast.write_all(b"cancelled")?;
        fast.shutdown(Shutdown::Write)?;
        assert_eq!(io::read_to_string(second)?, "cancelled");
        let mut request = [0; 5];
        slow.read_exact(&mut request)?;
        assert_eq!(&request, b"GET /");
        let payload = vec![0xfe; CHUNK * 3 + 1];
        slow.write_all(&payload)?;
        slow.shutdown(Shutdown::Write)?;
        let mut response = Vec::new();
        first.read_to_end(&mut response)?;
        assert_eq!(response, payload);
        stop.shutdown(Shutdown::Both)?;
        sender.join().unwrap()?;
        receiver.join().unwrap()?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn task_02_dashboard_requires_exact_startup() -> Result<()> {
        let start = |url: &str| {
            let mut cmd = Command::new("sh");
            cmd.args([
                "-c",
                r#"IFS= read -r request
                   test "$request" = '{"op":"dashboard","workspace":"fix","port":8080}' || exit 1
                   printf '{"version":1,"ok":true,"data":{"url":"%s"}}\n' "$1"
                   exec cat"#,
                "guest",
                url,
            ]);
            Dashboard::start(cmd, "fix".into(), 8080)
        };
        let url = "http://127.0.0.1:8080/";
        assert_eq!(start(url)?.ready()["data"]["url"], url);
        assert!(start("http://127.0.0.2:8080/").is_err());
        assert!(start("http://127.0.0.1:8081/").is_err());
        Ok(())
    }
}
