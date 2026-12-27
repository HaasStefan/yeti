use std::env;
use std::fs;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use yeti_protocol::{
    Data, Reply, Request, SOCKET_PATH, State, Workspace, read_reply, valid_name, write_request,
};

use super::pin;
use crate::ci_01_contract::{GuestIdentity, RunKey, Snapshot};

fn data(reply: Reply) -> Result<Data> {
    match reply {
        Reply::Success { data } => Ok(data),
        Reply::Error { message, .. } => bail!("CI view: {message}"),
    }
}

fn request(request: Request) -> Result<Data> {
    let meta = fs::symlink_metadata(SOCKET_PATH)?;
    ensure!(
        meta.file_type().is_socket() && meta.uid() == 0,
        "expected a root-owned daemon socket"
    );
    let mut stream = UnixStream::connect(SOCKET_PATH)?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    stream.set_read_timeout(Some(Duration::from_secs(60)))?;
    write_request(&mut stream, &request)?;
    data(read_reply(stream, &request)?)
}

fn identity(root: &Path) -> Result<String> {
    let value = root
        .strip_prefix("/var/lib/yeti/views")
        .ok()
        .and_then(Path::to_str)
        .and_then(|path| path.strip_suffix("/view"))
        .filter(|id| valid_name(id))
        .context("use yeti exec in a ready guest workspace")?;
    ensure!(root.canonicalize()? == root, "unexpected view path");
    Ok(value.to_owned())
}

fn active(repo: &str, commit: &str) -> Result<String> {
    GuestIdentity::detect()?;
    let root = env::current_dir()?;
    let active = identity(&root)?;
    let Data::List(views) = request(Request::List {})? else {
        bail!("missing daemon view list")
    };
    ensure!(
        views.iter().any(|view| view.repo == repo
            && view.commit == commit
            && view.state == State::Ready
            && view.path.as_deref() == root.to_str()),
        "run CI in a ready view of the registered repository and commit"
    );
    Ok(active)
}

pub fn guest_pin(root: &Path, repo: &str) -> Result<Snapshot> {
    ensure!(
        root.canonicalize()? == env::current_dir()?,
        "start CI from the workspace root"
    );
    let snapshot = pin(root)?;
    active(repo, &snapshot.commit)?;
    Ok(snapshot)
}

pub(super) struct Private {
    pub root: PathBuf,
    pub record: Workspace,
    active: String,
    identity: String,
}

impl Private {
    pub fn create(run: &RunKey) -> Result<Self> {
        let active = active(&run.scope.repo, &run.snapshot.commit)?;
        let mut nonce = [0; 16];
        getrandom::fill(&mut nonce)?;
        let name = format!("ci-{:032x}", u128::from_be_bytes(nonce));
        let command = env::current_exe()?.with_file_name("yeti");
        let meta = command.symlink_metadata()?;
        ensure!(
            meta.is_file() && meta.uid() == 0 && meta.mode() & 0o022 == 0,
            "expected the installed guest CLI"
        );
        let output = Command::new(command)
            .env_clear()
            .args(["create", &run.scope.repo, &run.snapshot.commit, &name])
            .output()
            .with_context(|| format!("inspect {name} before retrying CI view creation"))?;
        let request = Request::Create {
            repo: run.scope.repo.clone(),
            revision: run.snapshot.commit.clone(),
            name: name.clone(),
        };
        let Data::Workspace(record) = data(
            read_reply(output.stdout.as_slice(), &request)
                .with_context(|| format!("inspect {name} after incomplete create reply"))?,
        )?
        else {
            bail!("missing CI workspace: {name}")
        };
        ensure!(
            output.status.success() && record.commit == run.snapshot.commit,
            "wrong CI view commit: {name}"
        );
        let root = PathBuf::from(record.path.as_ref().context("missing ready view path")?);
        let identity = identity(&root)?;
        ensure!(identity != active, "refused to use the active CI view");
        let view = Self {
            root,
            record,
            active,
            identity,
        };
        view.check()?;
        Ok(view)
    }

    pub fn check(&self) -> Result<()> {
        let reply = request(Request::Inspect {
            name: self.record.name.clone(),
        })?;
        ensure!(
            reply == Data::Workspace(self.record.clone()) && identity(&self.root)? == self.identity,
            "private CI view changed: {}",
            self.record.name
        );
        Ok(())
    }

    pub fn remove(&self, retain: bool) -> Result<()> {
        request(Request::RemoveWorktree {
            active: self.active.clone(),
            name: self.record.name.clone(),
            identity: self.identity.clone(),
            retain,
        })
        .with_context(|| format!("inspect private CI view {}", self.record.name))?;
        Ok(())
    }
}
