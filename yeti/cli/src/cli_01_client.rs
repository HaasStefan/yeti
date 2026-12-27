use std::ffi::OsString;
use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;
use yeti_protocol::{ErrorCode, Reply, Request, read_reply, write_request};

const DEADLINE: Duration = Duration::from_secs(60);

fn parse(arguments: impl Iterator<Item = OsString>) -> Result<Request, &'static str> {
    let arguments = arguments
        .map(OsString::into_string)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Use UTF-8 command arguments.")?;
    match arguments.as_slice() {
        [op, repo, revision, name] if op == "create" => Ok(Request::Create {
            repo: repo.clone(),
            revision: revision.clone(),
            name: name.clone(),
        }),
        [op] if op == "list" => Ok(Request::List {}),
        [op, name] if op == "inspect" => Ok(Request::Inspect { name: name.clone() }),
        [op, name, flags @ ..] if op == "remove" && (flags.is_empty() || flags == ["--retain"]) => {
            Ok(Request::Remove {
                name: name.clone(),
                retain: !flags.is_empty(),
            })
        }
        _ => {
            Err("Use yeti create REPO REVISION NAME, list, inspect NAME or remove NAME [--retain].")
        }
    }
}

fn with_deadline(
    timeout: Duration,
    exchange: impl FnOnce() -> io::Result<Reply> + Send + 'static,
) -> Reply {
    let (tx, rx) = mpsc::channel();
    if thread::Builder::new()
        .spawn(move || {
            let _ = tx.send(exchange());
        })
        .is_err()
    {
        return Reply::error(ErrorCode::Failed, "Cannot start the client.");
    }
    match rx.recv_timeout(timeout) {
        Ok(Ok(reply)) => reply,
        _ => Reply::error(
            ErrorCode::Unavailable,
            "No valid reply from the daemon. Inspect the workspace before you retry.",
        ),
    }
}

pub fn run(arguments: impl Iterator<Item = OsString>, socket: OsString) -> Reply {
    let request = match parse(arguments) {
        Ok(request) => request,
        Err(message) => return Reply::error(ErrorCode::Invalid, message),
    };
    let mut bytes = Vec::new();
    if let Err(error) = write_request(&mut bytes, &request) {
        return Reply::error(ErrorCode::Invalid, error.to_string());
    }
    with_deadline(DEADLINE, move || {
        let mut stream = UnixStream::connect(socket)?;
        stream.write_all(&bytes)?;
        read_reply(stream, &request)
    })
}

pub fn exit_status(reply: &Reply) -> u8 {
    match reply {
        Reply::Success { .. } => 0,
        Reply::Error { error, .. } => match error {
            ErrorCode::Failed => 1,
            ErrorCode::Invalid => 2,
            ErrorCode::Unavailable => 3,
            ErrorCode::NotFound | ErrorCode::Denied => 4,
            ErrorCode::Conflict | ErrorCode::Busy => 5,
            ErrorCode::NeedsRetention => 6,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_01_does_not_wait_for_a_stalled_service() {
        let (client, _server) = UnixStream::pair().unwrap();
        let reply = with_deadline(Duration::from_millis(50), move || {
            read_reply(client, &Request::List {})
        });
        assert!(matches!(
            reply,
            Reply::Error {
                error: ErrorCode::Unavailable,
                ..
            }
        ));
    }
}
