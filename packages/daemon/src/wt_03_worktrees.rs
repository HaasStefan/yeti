use yeti_protocol::{ErrorCode, State};

use crate::d_01_registry::{Config, Record};

#[cfg(target_os = "linux")]
mod storage;

pub struct Scope<'a> {
    active: &'a Record,
    records: &'a [Record],
}

impl<'a> Scope<'a> {
    pub fn resolve(config: &Config, records: &'a [Record], uid: u32, id: &str) -> Option<Self> {
        let active = records.iter().find(|record| {
            record.uid == uid && record.id == id && record.state() == State::Ready
        })?;
        config.authorized(&active.repo, uid)?;
        Some(Self { active, records })
    }

    pub fn active(&self) -> &Record {
        self.active
    }

    pub fn members(&self) -> impl Iterator<Item = &'a Record> {
        self.records
            .iter()
            .filter(|record| record.uid == self.active.uid && record.repo == self.active.repo)
    }

    pub fn removal(&self, name: &str, identity: &str) -> Result<&Record, ErrorCode> {
        let target = self
            .members()
            .find(|record| record.name == name)
            .ok_or(ErrorCode::NotFound)?;
        if target.id != identity || target.id == self.active.id || target.state() != State::Ready {
            return Err(ErrorCode::Conflict);
        }
        Ok(target)
    }
}
