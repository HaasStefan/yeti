use anyhow::{Result, bail, ensure};

use crate::d_01_registry::{Phase, Record};

pub fn pinned<'a>(repo: &str, commit: &str, mut records: impl Iterator<Item = &'a Record>) -> bool {
    records.any(|r| r.repo == repo && r.commit == commit)
}

#[derive(Debug, PartialEq, Eq)]
pub enum RemoveAction {
    Inspect,
    Reconcile,
}

pub enum Recovery {
    Rollback,
    Restore,
    Cleanup,
}

pub enum Inspection {
    Fingerprint(String),
    Saved(String),
}

pub enum Decision {
    NeedsRetention,
    Unmount(Option<String>),
}

impl Record {
    pub fn remove_action(&mut self, retain: bool) -> Result<RemoveAction> {
        match self.phase {
            Phase::Creating => Ok(RemoveAction::Reconcile),
            Phase::Released => {
                ensure!(retain == self.retain, "removal choice already final");
                Ok(RemoveAction::Reconcile)
            }
            Phase::Ready | Phase::Removing => {
                self.begin_remove(retain)?;
                Ok(RemoveAction::Inspect)
            }
        }
    }

    pub fn recovery(&self) -> Recovery {
        match self.phase {
            Phase::Creating => Recovery::Rollback,
            Phase::Ready | Phase::Removing => Recovery::Restore,
            Phase::Released => Recovery::Cleanup,
        }
    }

    pub fn mark_ready(&mut self) -> Result<()> {
        ensure!(self.phase != Phase::Released, "workspace already released");
        self.phase = Phase::Ready;
        self.failed_step = None;
        Ok(())
    }

    pub fn after_inspection(&self, result: Result<Inspection>) -> Result<Decision> {
        ensure!(self.phase == Phase::Removing, "not removing");
        match (self.retain, result?) {
            (true, Inspection::Saved(token)) => Ok(Decision::Unmount(Some(token))),
            (false, Inspection::Fingerprint(actual)) => {
                if self.baseline.as_ref() == Some(&actual) {
                    Ok(Decision::Unmount(None))
                } else {
                    Ok(Decision::NeedsRetention)
                }
            }
            _ => bail!("inspection does not match removal choice"),
        }
    }

    pub fn mark_released(&mut self, saved: Option<String>, unmount: Result<()>) -> Result<()> {
        unmount?;
        ensure!(
            matches!(self.phase, Phase::Creating | Phase::Removing),
            "not removing"
        );
        ensure!(self.retain == saved.is_some(), "missing or unexpected copy");
        self.phase = Phase::Released;
        self.saved = saved;
        self.failed_step = None;
        Ok(())
    }
}
