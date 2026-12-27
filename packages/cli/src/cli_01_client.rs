use std::ffi::OsString;
use std::time::Duration;
use yeti_protocol::{ErrorCode, Reply, Request, write_request};

pub const DEADLINE: Duration = Duration::from_secs(60);

pub fn parse(arguments: impl Iterator<Item = OsString>) -> Result<Request, &'static str> {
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
        _ => Err("Run yeti help for usage or yeti schema for valid inputs."),
    }
}

#[cfg(unix)]
fn with_deadline(
    timeout: Duration,
    exchange: impl FnOnce() -> std::io::Result<Reply> + Send + 'static,
) -> Reply {
    let (tx, rx) = std::sync::mpsc::channel();
    if std::thread::Builder::new()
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
            "No valid reply. Check the service and run yeti inspect NAME before repeating a change.",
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
        return Reply::error(ErrorCode::Invalid, format!("{error} Check yeti schema."));
    }
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::net::UnixStream;

        with_deadline(DEADLINE, move || {
            let mut stream = UnixStream::connect(socket)?;
            stream.write_all(&bytes)?;
            yeti_protocol::read_reply(stream, &request)
        })
    }
    #[cfg(not(unix))]
    {
        let _ = socket;
        Reply::error(
            ErrorCode::Unavailable,
            "The local service needs Unix. Use yeti vm -- COMMAND to run it in a guest.",
        )
    }
}

pub fn error_exit(error: ErrorCode) -> u8 {
    match error {
        ErrorCode::Failed => 1,
        ErrorCode::Invalid => 2,
        ErrorCode::Unavailable => 3,
        ErrorCode::NotFound | ErrorCode::Denied => 4,
        ErrorCode::Conflict | ErrorCode::Busy => 5,
        ErrorCode::NeedsRetention => 6,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;
    use yeti_protocol::read_reply;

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
