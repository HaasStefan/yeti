use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, Read, Write};

pub const SOCKET_PATH: &str = "/run/yeti/daemon.sock";
pub const VERSION: u8 = 1;
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub fn valid_commit(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn valid_revision(revision: &str) -> bool {
    !revision.starts_with('-')
        && (!revision.starts_with("refs/")
            || revision.starts_with("refs/heads/")
            || revision.starts_with("refs/tags/"))
        && revision != "@"
        && !revision.ends_with('.')
        && !revision.contains("..")
        && !revision.contains("@{")
        && !revision.contains([' ', '~', '^', ':', '?', '*', '[', '\\'])
        && !revision.bytes().any(|b| b.is_ascii_control())
        && revision
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Create {
        repo: String,
        revision: String,
        name: String,
    },
    List {},
    Inspect {
        name: String,
    },
    Remove {
        name: String,
        retain: bool,
    },
    Worktrees {
        active: String,
    },
    CreateWorktree {
        active: String,
        name: String,
        revision: String,
    },
    RemoveWorktree {
        active: String,
        name: String,
        identity: String,
        retain: bool,
    },
}

impl Request {
    pub fn validate(&self) -> io::Result<()> {
        match self {
            Self::Create { repo, revision, .. }
                if !valid_name(repo) || !valid_revision(revision) =>
            {
                Err(invalid("Invalid repository name or revision."))
            }
            Self::Worktrees { active }
            | Self::CreateWorktree { active, .. }
            | Self::RemoveWorktree { active, .. }
                if !valid_name(active) =>
            {
                Err(invalid("Invalid active workspace ID."))
            }
            Self::RemoveWorktree { identity, .. } if !valid_name(identity) => {
                Err(invalid("Invalid target workspace ID."))
            }
            Self::CreateWorktree { revision, .. } if !valid_revision(revision) => {
                Err(invalid("Invalid revision."))
            }
            Self::Create { name, .. }
            | Self::Inspect { name }
            | Self::Remove { name, .. }
            | Self::CreateWorktree { name, .. }
            | Self::RemoveWorktree { name, .. }
                if !valid_name(name) =>
            {
                Err(invalid("Invalid workspace name."))
            }
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Creating,
    Ready,
    Removing,
    Recovery,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    pub name: String,
    pub repo: String,
    pub commit: String,
    pub state: State,
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed_step: Option<String>,
}

fn valid_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.contains('\0')
        && !path.split('/').any(|s| matches!(s, "." | ".."))
}

impl Workspace {
    fn valid(&self) -> bool {
        valid_name(&self.name)
            && valid_name(&self.repo)
            && valid_commit(&self.commit)
            && match self.state {
                State::Ready => {
                    self.path.as_deref().is_some_and(valid_path) && self.failed_step.is_none()
                }
                State::Recovery => {
                    self.path.is_none()
                        && self
                            .failed_step
                            .as_ref()
                            .is_some_and(|step| !step.trim().is_empty())
                }
                State::Creating | State::Removing => {
                    self.path.is_none() && self.failed_step.is_none()
                }
            }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Removal {
    pub name: String,
    pub retained_path: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Worktree {
    pub identity: String,
    pub name: String,
    pub repo: String,
    pub commit: String,
    pub state: State,
    pub created_ms: Option<u64>,
    pub private_bytes: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Worktrees {
    pub active: String,
    pub repo: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_bytes: Option<u64>,
    pub shared_bytes: Option<u64>,
    pub worktrees: Vec<Worktree>,
}

impl Worktrees {
    fn valid(&self) -> bool {
        match (self.total_bytes, self.available_bytes) {
            (None, None) => {}
            (Some(total), Some(available)) if total > 0 && available <= total => {}
            _ => return false,
        }
        let mut ids = HashSet::new();
        valid_name(&self.repo)
            && self.worktrees.iter().all(|row| {
                row.repo == self.repo
                    && valid_name(&row.identity)
                    && ids.insert(&row.identity)
                    && valid_name(&row.name)
                    && valid_commit(&row.commit)
            })
            && self
                .worktrees
                .windows(2)
                .all(|pair| pair[0].name < pair[1].name)
            && self
                .worktrees
                .iter()
                .any(|row| row.identity == self.active && row.state == State::Ready)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Data {
    Workspace(Workspace),
    List(Vec<Workspace>),
    Removed(Removal),
    Worktrees(Worktrees),
}

impl Data {
    fn valid(&self) -> bool {
        match self {
            Self::Workspace(workspace) => workspace.valid(),
            Self::Worktrees(inventory) => inventory.valid(),
            Self::List(records) => {
                records.iter().all(Workspace::valid)
                    && records.windows(2).all(|pair| pair[0].name < pair[1].name)
            }
            Self::Removed(removal) => {
                valid_name(&removal.name) && removal.retained_path.as_deref().is_none_or(valid_path)
            }
        }
    }

    fn matches(&self, request: &Request) -> bool {
        match (self, request) {
            (Self::Workspace(record), Request::Create { repo, name, .. }) => {
                record.name == *name && record.repo == *repo && record.state == State::Ready
            }
            (Self::Workspace(record), Request::Inspect { name }) => record.name == *name,
            (Self::List(_), Request::List {}) => true,
            (Self::Worktrees(inventory), Request::Worktrees { active }) => {
                inventory.active == *active
            }
            (Self::Workspace(record), Request::CreateWorktree { name, .. }) => {
                record.name == *name && record.state == State::Ready
            }
            (
                Self::Removed(removal),
                Request::Remove { name, retain } | Request::RemoveWorktree { name, retain, .. },
            ) => removal.name == *name && removal.retained_path.is_some() == *retain,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Invalid,
    Unavailable,
    NotFound,
    Denied,
    Conflict,
    Busy,
    NeedsRetention,
    Failed,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Reply {
    Success { data: Data },
    Error { error: ErrorCode, message: String },
}

impl Reply {
    pub fn error(error: ErrorCode, message: impl Into<String>) -> Self {
        Self::Error {
            error,
            message: message.into(),
        }
    }

    fn validate(&self) -> io::Result<()> {
        match self {
            Self::Success { data } if !data.valid() => Err(invalid("Invalid reply data.")),
            Self::Error { message, .. } if message.trim().is_empty() => {
                Err(invalid("Empty error message."))
            }
            _ => Ok(()),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct RequestFrame<T> {
    version: u8,
    #[serde(flatten)]
    request: T,
}

#[derive(Serialize, Deserialize)]
struct ReplyFrame<T> {
    ok: bool,
    #[serde(flatten)]
    reply: T,
}

fn read_frame<T: DeserializeOwned + Serialize>(reader: impl Read) -> io::Result<T> {
    let mut line = Vec::new();
    BufReader::new(reader.take(MAX_FRAME_BYTES as u64)).read_until(b'\n', &mut line)?;
    if line.last() != Some(&b'\n') {
        return Err(invalid("Missing line feed or frame too large."));
    }
    let frame: T = serde_json::from_slice(&line).map_err(|_| invalid("Invalid protocol frame."))?;
    let received: serde_json::Value = serde_json::from_slice(&line)?;
    if received != serde_json::to_value(&frame)? {
        return Err(invalid("Unexpected JSON fields or types."));
    }
    Ok(frame)
}

fn write_frame(mut writer: impl Write, frame: impl Serialize) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(&frame)?;
    if bytes.len() >= MAX_FRAME_BYTES {
        return Err(invalid("Frame too large."));
    }
    bytes.push(b'\n');
    writer.write_all(&bytes)?;
    writer.flush()
}

pub fn read_request(reader: impl Read) -> io::Result<Request> {
    let frame: RequestFrame<Request> = read_frame(reader)?;
    if frame.version != VERSION {
        return Err(invalid("Unsupported protocol version."));
    }
    frame.request.validate()?;
    Ok(frame.request)
}

pub fn write_request(writer: impl Write, request: &Request) -> io::Result<()> {
    request.validate()?;
    write_frame(
        writer,
        RequestFrame {
            version: VERSION,
            request,
        },
    )
}

pub fn read_reply(reader: impl Read, request: &Request) -> io::Result<Reply> {
    let frame: ReplyFrame<Reply> = read_frame(reader)?;
    if frame.ok != matches!(frame.reply, Reply::Success { .. }) {
        return Err(invalid("Inconsistent reply status."));
    }
    if let Reply::Success { data } = &frame.reply {
        if !data.matches(request) {
            return Err(invalid("The reply does not match the request."));
        }
    }
    frame.reply.validate()?;
    Ok(frame.reply)
}

pub fn write_reply(writer: impl Write, reply: &Reply) -> io::Result<()> {
    reply.validate()?;
    write_frame(
        writer,
        ReplyFrame {
            ok: matches!(reply, Reply::Success { .. }),
            reply,
        },
    )
}
