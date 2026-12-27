use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{Value, json};
use yeti_protocol::{Data, ErrorCode, Reply, Request, State, valid_name, valid_revision};

use super::{Error, Project, Result, body};

const UNAVAILABLE: Error = Error(
    503,
    "unavailable",
    "Open a ready guest worktree and check the Yeti daemon. Refresh before repeating a change",
);
const CONFLICT: Error = Error(
    409,
    "conflict",
    "Refresh worktrees and check the name, identity and ready state before continuing",
);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    repo: String,
    name: String,
    revision: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Remove {
    repo: String,
    name: String,
    id: String,
    retain: bool,
    confirm: bool,
}

enum Action {
    List,
    Create(Create),
    Remove(Remove),
}

fn active_id(root: &Path) -> Result<&str> {
    let dir = root
        .strip_prefix("/var/lib/yeti/views")
        .map_err(|_| UNAVAILABLE)?;
    if !dir.ends_with("view") {
        return Err(UNAVAILABLE);
    }
    dir.parent()
        .and_then(Path::to_str)
        .filter(|id| valid_name(id))
        .ok_or(UNAVAILABLE)
}

#[cfg(target_os = "linux")]
fn connect() -> Result<UnixStream> {
    use rustix::net::sockopt::socket_peercred;
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    use yeti_protocol::SOCKET_PATH;

    let meta = Path::new(SOCKET_PATH)
        .symlink_metadata()
        .map_err(|_| UNAVAILABLE)?;
    if !meta.file_type().is_socket() || meta.uid() != 0 || rustix::process::geteuid().is_root() {
        return Err(UNAVAILABLE);
    }
    let stream = UnixStream::connect(SOCKET_PATH).map_err(|_| UNAVAILABLE)?;
    if !socket_peercred(&stream).is_ok_and(|peer| peer.uid.is_root()) {
        return Err(UNAVAILABLE);
    }
    Ok(stream)
}

#[cfg(not(target_os = "linux"))]
fn connect() -> Result<UnixStream> {
    Err(UNAVAILABLE)
}

fn exchange(stream: UnixStream, request: &Request) -> Result<Data> {
    let timeout = Some(Duration::from_secs(25));
    stream.set_read_timeout(timeout).map_err(|_| UNAVAILABLE)?;
    stream.set_write_timeout(timeout).map_err(|_| UNAVAILABLE)?;
    yeti_protocol::write_request(&stream, request).map_err(|_| UNAVAILABLE)?;
    match yeti_protocol::read_reply(&stream, request).map_err(|_| UNAVAILABLE)? {
        Reply::Success { data } => Ok(data),
        Reply::Error { error, .. } => Err(match error {
            ErrorCode::Invalid => Error::bad("Check the worktree name and revision"),
            ErrorCode::Denied => Error::FORBIDDEN,
            ErrorCode::NotFound | ErrorCode::Conflict => CONFLICT,
            ErrorCode::Unavailable => UNAVAILABLE,
            ErrorCode::Busy => Error(
                409,
                "busy",
                "Close files and release mounts before retrying",
            ),
            ErrorCode::NeedsRetention => Error(
                409,
                "needs_retention",
                "Keep this worktree or confirm removal with retention",
            ),
            ErrorCode::Failed => Error(
                500,
                "failed",
                "Inspect the worktree state before another change",
            ),
        }),
    }
}

fn execute(
    project: &str,
    active: &str,
    action: Action,
    mut connect: impl FnMut() -> Result<UnixStream>,
) -> Result<Value> {
    let Data::Worktrees(data) = exchange(
        connect()?,
        &Request::Worktrees {
            active: active.into(),
        },
    )?
    else {
        return Err(UNAVAILABLE);
    };
    let current = data
        .worktrees
        .iter()
        .find(|row| row.identity == active && row.state == State::Ready)
        .ok_or(UNAVAILABLE)?;
    match action {
        Action::List => {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()
                .map(|d| d.as_millis() as u64);
            let worktrees: Vec<_> = data.worktrees.iter().map(|row| {
                let age = row.created_ms.and_then(|start| now?.checked_sub(start));
                json!({"id":row.identity,"name":row.name,"repo":row.repo,"commit":row.commit,
                       "state":row.state,"createdMs":row.created_ms,"ageMs":age,"privateBytes":row.private_bytes})
            }).collect();
            Ok(
                json!({"project":project,"repo":data.repo,"active":current.name,
                      "totalBytes":data.total_bytes,"availableBytes":data.available_bytes,
                      "sharedBytes":data.shared_bytes,"worktrees":worktrees}),
            )
        }
        Action::Create(input) => {
            if data.repo != input.repo {
                return Err(Error::FORBIDDEN);
            }
            let request = Request::CreateWorktree {
                active: active.into(),
                name: input.name,
                revision: input.revision,
            };
            let Data::Workspace(created) = exchange(connect()?, &request)? else {
                return Err(UNAVAILABLE);
            };
            if created.repo != data.repo {
                return Err(UNAVAILABLE);
            }
            Ok(
                json!({"name":created.name, "repo":created.repo, "commit":created.commit, "state":created.state}),
            )
        }
        Action::Remove(input) => {
            if data.repo != input.repo || input.id == active || input.name == current.name {
                return Err(Error::FORBIDDEN);
            }
            if !data.worktrees.iter().any(|row| {
                row.name == input.name && row.identity == input.id && row.state == State::Ready
            }) {
                return Err(CONFLICT);
            }
            let request = Request::RemoveWorktree {
                active: active.into(),
                name: input.name,
                identity: input.id,
                retain: input.retain,
            };
            let Data::Removed(removed) = exchange(connect()?, &request)? else {
                return Err(UNAVAILABLE);
            };
            Ok(json!({"name":removed.name,"retained":removed.retained_path.is_some()}))
        }
    }
}

pub(super) fn list(project: &Project<'_>) -> Result<Value> {
    let active = active_id(&project.root)?;
    project.check_active()?;
    execute(project.name, active, Action::List, connect)
}

pub(super) fn change(
    project: &Project<'_>,
    req: &mut tiny_http::Request,
    path: &str,
) -> Result<Value> {
    let action = if path == "/api/worktrees/create" {
        let input: Create = body(req)?;
        if !valid_name(&input.repo) || !valid_name(&input.name) || !valid_revision(&input.revision)
        {
            return Err(Error::bad(
                "Use a valid repository, worktree name and Git revision",
            ));
        }
        Action::Create(input)
    } else {
        let input: Remove = body(req)?;
        if !valid_name(&input.repo)
            || !valid_name(&input.name)
            || !valid_name(&input.id)
            || !input.confirm
        {
            return Err(Error::bad(
                "Confirm the name, repository, worktree ID and retention choice",
            ));
        }
        Action::Remove(input)
    };
    let active = active_id(&project.root)?;
    project.check_active()?;
    execute(project.name, active, action, connect)
}

#[cfg(test)]
mod tests {
    use super::*;
    use yeti_protocol::{Removal, Workspace, Worktree, Worktrees, read_request, write_reply};

    fn fixture(action: Action, second: Option<(Request, Reply)>) -> Result<Value> {
        fixture_with_capacity(action, second, None)
    }

    fn fixture_with_capacity(
        action: Action,
        second: Option<(Request, Reply)>,
        capacity: Option<(u64, u64)>,
    ) -> Result<Value> {
        let active = active_id(Path::new("/var/lib/yeti/views/id1/view"))?;
        let row = |identity: &str, name: &str, state| Worktree {
            identity: identity.into(),
            name: name.into(),
            repo: "demo".into(),
            commit: "a".repeat(40),
            state,
            created_ms: None,
            private_bytes: Some(4096),
        };
        let list = Reply::Success {
            data: Data::Worktrees(Worktrees {
                active: active.into(),
                repo: "demo".into(),
                total_bytes: capacity.map(|(total, _)| total),
                available_bytes: capacity.map(|(_, available)| available),
                shared_bytes: Some(8192),
                worktrees: vec![
                    row(active, "current", State::Ready),
                    row("id2", "old", State::Recovery),
                    row("id3", "target", State::Ready),
                ],
            }),
        };
        let mut pairs = Some((
            Request::Worktrees {
                active: active.into(),
            },
            list,
        ))
        .into_iter()
        .chain(second);
        let mut peers = Vec::new();
        let result = execute("web", active, action, || {
            let (request, reply) = pairs.next().expect("unexpected daemon change");
            let (client, peer) = UnixStream::pair().unwrap();
            write_reply(&peer, &reply).unwrap();
            peers.push((peer, request));
            Ok(client)
        });
        assert!(pairs.next().is_none());
        for (peer, request) in peers {
            assert_eq!(read_request(peer).unwrap(), request);
        }
        result
    }

    #[test]
    fn wt_03_dashboard_guest_capacity() {
        let data = fixture_with_capacity(Action::List, None, Some((65536, 32768))).unwrap();
        assert_eq!(data["totalBytes"], 65536);
        assert_eq!(data["availableBytes"], 32768);
        let full = fixture_with_capacity(Action::List, None, Some((65536, 0))).unwrap();
        assert_eq!(full["availableBytes"], 0);
        let unknown = fixture(Action::List, None).unwrap();
        assert_eq!(unknown.get("totalBytes"), Some(&Value::Null));
        assert_eq!(unknown.get("availableBytes"), Some(&Value::Null));
        assert_eq!(unknown["sharedBytes"], data["sharedBytes"]);
        assert_eq!(unknown["worktrees"], data["worktrees"]);
    }

    #[test]
    fn wt_03_daemon_identity_and_retention() {
        let data = fixture(Action::List, None).unwrap();
        assert_eq!(data["active"], "current");
        assert_eq!(data["sharedBytes"], 8192);
        assert!(data["worktrees"][0]["ageMs"].is_null());
        let remove = |name: &str, id: &str| {
            Action::Remove(Remove {
                repo: "demo".into(),
                name: name.into(),
                id: id.into(),
                retain: true,
                confirm: true,
            })
        };
        for (name, id, code) in [
            ("current", "id1", 403),
            ("old", "id2", 409),
            ("target", "previous", 409),
            ("missing", "id3", 409),
        ] {
            assert_eq!(fixture(remove(name, id), None).unwrap_err().0, code);
        }
        let request = Request::RemoveWorktree {
            active: "id1".into(),
            name: "target".into(),
            identity: "id3".into(),
            retain: true,
        };
        let denied = fixture(
            remove("target", "id3"),
            Some((
                request.clone(),
                Reply::error(ErrorCode::Conflict, "private path"),
            )),
        )
        .unwrap_err();
        assert_eq!(denied.1, "conflict");
        assert!(!denied.2.contains("private path"));
        let removed = Reply::Success {
            data: Data::Removed(Removal {
                name: "target".into(),
                retained_path: Some("/private/copy".into()),
            }),
        };
        assert_eq!(
            fixture(remove("target", "id3"), Some((request, removed))).unwrap(),
            json!({"name":"target","retained":true})
        );
    }

    #[test]
    fn wt_03_create_is_scoped_to_active_repository() {
        let create = |repo: &str| {
            Action::Create(Create {
                repo: repo.into(),
                name: "new".into(),
                revision: "HEAD".into(),
            })
        };
        assert_eq!(fixture(create("other"), None).unwrap_err().0, 403);
        let request = Request::CreateWorktree {
            active: "id1".into(),
            name: "new".into(),
            revision: "HEAD".into(),
        };
        let created = Reply::Success {
            data: Data::Workspace(Workspace {
                name: "new".into(),
                repo: "demo".into(),
                commit: "a".repeat(40),
                state: State::Ready,
                path: Some("/private/checkout".into()),
                failed_step: None,
            }),
        };
        let result = fixture(create("demo"), Some((request, created))).unwrap();
        assert_eq!(result["name"], "new");
        assert!(result.get("path").is_none());
    }
}
