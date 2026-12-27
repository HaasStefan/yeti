use std::env;
use std::fs::DirBuilder;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use yeti_protocol::{Data, ErrorCode, Removal, Reply, Request};
use yeti_worktree::git_01_private::{fingerprint, initialize};
use yeti_worktree::wt_01_source::{prepare, resolve};
use yeti_worktree::wt_02_overlay::Overlay;

use crate::d_01_registry::{Config, Phase, Record, Registry};
use crate::d_01_retention::retain;

mod host;
mod socket;

const ROOT: &str = "/var/lib/yeti";

struct Service {
    root: &'static Path,
    registry: Registry,
    config: Config,
}

fn success(data: Data) -> Reply {
    Reply::Success { data }
}

fn busy(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<io::Error>()
        .and_then(io::Error::raw_os_error)
        == Some(libc::EBUSY)
}

fn failure(error: &anyhow::Error) -> Reply {
    eprintln!("yetid: {error:#}");
    if busy(error) {
        Reply::error(
            ErrorCode::Busy,
            "Release open files and private mounts, then retry.",
        )
    } else {
        Reply::error(
            ErrorCode::Failed,
            "Operation failed. Inspect the workspace and check the service log.",
        )
    }
}

fn invalid_source(error: &anyhow::Error) -> Reply {
    if error.is::<io::Error>() {
        return failure(error);
    }
    eprintln!("yetid: source: {error:#}");
    Reply::error(
        ErrorCode::Invalid,
        "Invalid revision or unsupported source.",
    )
}

pub fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().collect();
    ensure!(
        args.len() == 3 && args[1] == "--config",
        "usage: yetid --config /etc/yeti/config.json"
    );
    ensure!(unsafe { libc::geteuid() } == 0, "yetid requires host root");
    let config = host::config(Path::new(&args[2]))?;
    let uid = config
        .repositories
        .values()
        .flat_map(|repo| &repo.uids)
        .next()
        .copied()
        .context("missing probe UID")?;
    let root = Path::new(ROOT);
    let _lock = host::lock(root)?;
    let service = Service {
        root,
        registry: Registry(root.join("registry")),
        config,
    };
    host::probe(root, uid).context("OverlayFS startup probe")?;
    for mut record in service.registry.load()? {
        if let Err(error) = service.reconcile(&mut record) {
            service.block(&mut record, "restart", &error)?;
        }
    }
    socket::serve(service)
}

impl Service {
    fn process(&self, uid: u32, gid: u32, request: Request) -> Result<Reply> {
        let records = self.registry.load()?;
        if matches!(request, Request::Create { .. })
            && records.iter().filter(|r| r.uid == uid).count() >= 1024
        {
            return Ok(Reply::error(
                ErrorCode::Conflict,
                "Workspace limit reached.",
            ));
        }
        let mut owned = records.into_iter().filter(|record| record.uid == uid);
        let name = match &request {
            Request::List {} => {
                return Ok(success(Data::List(
                    owned.map(|r| r.describe(self.root)).collect(),
                )));
            }
            Request::Create { name, .. }
            | Request::Inspect { name }
            | Request::Remove { name, .. } => name,
        };
        let found = owned.find(|record| record.name == *name);
        if let Request::Create {
            repo,
            revision,
            name,
        } = request
        {
            if found.is_some() {
                return Ok(Reply::error(
                    ErrorCode::Conflict,
                    "Workspace name already in use.",
                ));
            }
            return self.create(uid, gid, repo, revision, name);
        }
        let Some(mut record) = found else {
            return Ok(Reply::error(ErrorCode::NotFound, "Workspace not found."));
        };
        if let Request::Remove { retain, .. } = request {
            return self.remove(&mut record, retain);
        }
        Ok(success(Data::Workspace(record.describe(self.root))))
    }

    fn overlay(&self, record: &Record) -> Overlay {
        Overlay::new(
            &record.base(self.root).join("tree"),
            &record.layers(self.root),
            &record.gate(self.root).join("view"),
            record.uid,
            record.gid,
        )
    }

    fn create(
        &self,
        uid: u32,
        gid: u32,
        repo: String,
        revision: String,
        name: String,
    ) -> Result<Reply> {
        let Some(path) = self.config.authorized(&repo, uid) else {
            return Ok(Reply::error(ErrorCode::Denied, "Repository access denied."));
        };
        let commit = match resolve(path, &revision) {
            Ok(commit) => commit,
            Err(error) => return Ok(invalid_source(&error)),
        };
        let mut record = Record {
            id: host::id()?,
            uid,
            gid,
            name,
            repo,
            commit,
            phase: Phase::Creating,
            baseline: None,
            retain: false,
            saved: None,
            failed_step: None,
        };
        let base = record.base(self.root);
        host::directory(base.parent().context("missing base parent")?, 0o700)?;
        ensure!(
            !host::present(&record.gate(self.root))? && !host::present(&record.layers(self.root))?,
            "workspace ID in use"
        );
        self.registry.reserve(&record)?;
        if let Err(error) = prepare(path, &record.commit, &base) {
            self.abort(&mut record)?;
            return Ok(invalid_source(&error));
        }
        match self.setup(&mut record) {
            Ok(()) => Ok(success(Data::Workspace(record.describe(self.root)))),
            Err(error) => {
                if record.phase == Phase::Creating {
                    self.abort(&mut record)?;
                } else {
                    self.block(&mut record, "publish", &error)?;
                }
                Err(error)
            }
        }
    }

    fn setup(&self, record: &mut Record) -> Result<()> {
        let gate = record.gate(self.root);
        DirBuilder::new().mode(0o700).create(&gate)?;
        let objects = gate.join("objects");
        host::objects(&record.base(self.root), &objects, true)?;
        self.overlay(record).mount()?;
        let view = gate.join("view");
        initialize(&view, &objects, &record.commit, record.uid, record.gid)?;
        let baseline = fingerprint(&view)?;
        host::sync(self.root)?;
        record.baseline = Some(baseline);
        self.publish(record)
    }

    fn publish(&self, record: &mut Record) -> Result<()> {
        record.phase = Phase::Ready;
        record.failed_step = None;
        self.registry.save(record)?;
        host::grant(&record.gate(self.root), record.uid, false)?;
        eprintln!("yetid: ready {} uid={}", record.id, record.uid);
        Ok(())
    }

    fn close(&self, record: &Record) -> Result<()> {
        let gate = record.gate(self.root);
        host::controlled(&gate)?;
        host::chmod(&gate, 0o700)
    }

    fn block(&self, record: &mut Record, step: &str, error: &anyhow::Error) -> Result<()> {
        eprintln!("yetid: recovery {} {step}: {error:#}", record.id);
        record.failed_step = Some(step.to_owned());
        self.registry.save(record)
    }

    fn reconcile(&self, record: &mut Record) -> Result<()> {
        match record.phase {
            Phase::Released => self.cleanup(record),
            Phase::Creating => self.rollback(record),
            Phase::Ready | Phase::Removing => {
                self.restore(record)?;
                self.publish(record)
            }
        }
    }

    fn restore(&self, record: &Record) -> Result<()> {
        self.close(record)?;
        ensure!(
            self.config.authorized(&record.repo, record.uid).is_some(),
            "repository grant missing"
        );
        let layers = record.layers(self.root);
        host::controlled(&layers)?;
        ensure!(
            layers.join("mount-state").symlink_metadata()?.is_file(),
            "missing mount identity"
        );
        host::objects(
            &record.base(self.root),
            &record.gate(self.root).join("objects"),
            false,
        )?;
        self.overlay(record).mount()
    }

    fn abort(&self, record: &mut Record) -> Result<()> {
        if let Err(error) = self.rollback(record) {
            self.block(record, "setup", &error)?;
            return Err(error);
        }
        Ok(())
    }

    fn rollback(&self, record: &mut Record) -> Result<()> {
        let layers = record.layers(self.root);
        if host::present(&layers)? {
            host::controlled(&layers)?;
            if layers.read_dir()?.next().transpose()?.is_some() {
                let overlay = self.overlay(record);
                if let Err(error) = overlay.unmount() {
                    if !busy(&error) || !overlay.is_mounted().is_err_and(|e| busy(&e)) {
                        return Err(error);
                    }
                    overlay.mount()?;
                    overlay.unmount()?;
                }
            }
        }
        host::no_mounts(&record.gate(self.root))?;
        self.release(record, None)
    }

    fn release(&self, record: &mut Record, saved: Option<String>) -> Result<()> {
        record.phase = Phase::Released;
        record.saved = saved;
        record.failed_step = None;
        self.registry.save(record)?;
        self.cleanup(record)
    }

    fn cleanup(&self, record: &Record) -> Result<()> {
        let gate = record.gate(self.root);
        let view = gate.join("view");
        host::no_mounts(&gate)?;
        if host::present(&view)? {
            host::controlled(&view)?;
            ensure!(
                view.read_dir()?.next().transpose()?.is_none(),
                "nonempty mount point"
            );
        }
        host::discard(&gate)?;
        host::discard(&record.layers(self.root))?;
        let last_pin = self.registry.retire(record)?;
        if last_pin && record.baseline.is_some() {
            let base = record.base(self.root);
            if let Err(error) = host::collect(&base, &self.root.join("staging")) {
                eprintln!("yetid: cannot collect {}: {error:#}", base.display());
            }
        }
        eprintln!("yetid: retired {} uid={}", record.id, record.uid);
        Ok(())
    }

    fn removed(&self, record: &Record) -> Reply {
        success(Data::Removed(Removal {
            name: record.name.clone(),
            retained_path: record
                .saved
                .as_ref()
                .map(|token| record.saved_path(self.root, token).display().to_string()),
        }))
    }

    fn remove(&self, record: &mut Record, retain: bool) -> Result<Reply> {
        if (record.retain && !retain)
            || (record.phase == Phase::Released && record.retain != retain)
        {
            return Ok(Reply::error(
                ErrorCode::Conflict,
                "Cannot change the removal choice.",
            ));
        }
        if matches!(record.phase, Phase::Creating | Phase::Released) {
            if let Err(error) = self.reconcile(record) {
                self.block(record, "reconcile", &error)?;
                return Err(error);
            }
            return Ok(if record.baseline.is_none() {
                Reply::error(ErrorCode::NotFound, "Incomplete workspace retired.")
            } else {
                self.removed(record)
            });
        }
        record.begin_remove(retain)?;
        self.registry.save(record)?;
        if let Err(error) = self.restore(record) {
            self.block(record, "restore", &error)?;
            return Err(error);
        }
        let outcome = self.inspect_and_release(record);
        if record.phase == Phase::Released {
            if let Err(error) = &outcome {
                self.block(record, "cleanup", error)?;
            }
        } else if let Err(error) = self
            .overlay(record)
            .resume()
            .and_then(|()| self.publish(record))
        {
            self.block(record, "resume", &error)?;
            if outcome.is_ok() {
                return Err(error);
            }
        }
        outcome
    }

    fn inspect_and_release(&self, record: &mut Record) -> Result<Reply> {
        let overlay = self.overlay(record);
        overlay.quiesce()?;
        let gate = record.gate(self.root);
        let view = gate.join("view");
        let saved = if record.retain {
            let token = host::id()?;
            let destination = record.saved_path(self.root, &token);
            let parent = destination.parent().context("missing saved parent")?;
            host::directory(parent, 0o700)?;
            host::grant(parent, record.uid, true)?;
            retain(
                &view,
                &gate.join("objects"),
                &self.root.join("staging"),
                &destination,
                record.uid,
                record.gid,
            )?;
            Some(token)
        } else {
            if Some(fingerprint(&view)?) != record.baseline {
                return Ok(Reply::error(
                    ErrorCode::NeedsRetention,
                    format!(
                        "Save the changes with yeti remove {} --retain.",
                        record.name
                    ),
                ));
            }
            None
        };
        overlay.unmount()?;
        self.release(record, saved)?;
        Ok(self.removed(record))
    }
}
