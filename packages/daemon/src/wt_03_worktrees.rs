use yeti_protocol::{ErrorCode, State};

use crate::d_01_registry::{Config, Record};

#[cfg(target_os = "linux")]
mod storage;

#[cfg(any(target_os = "linux", test))]
fn capacity(blocks: u64, free: u64, available: u64, fragment: u64) -> Option<(u64, u64)> {
    if blocks == 0 || fragment == 0 || free > blocks || available > free {
        return None;
    }
    Some((
        blocks.checked_mul(fragment)?,
        available.checked_mul(fragment)?,
    ))
}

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

#[test]
fn wt_03_capacity_excludes_reserved_blocks() {
    assert_eq!(capacity(100, 15, 10, 4096), Some((409_600, 40_960)));
    assert_eq!(capacity(100, 5, 0, 512), Some((51_200, 0)));
    for (blocks, free, available, fragment) in [
        (0, 0, 0, 4096),
        (100, 5, 1, 0),
        (100, 101, 50, 4096),
        (100, 20, 21, 4096),
        (u64::MAX, 20, 10, 4096),
    ] {
        assert_eq!(capacity(blocks, free, available, fragment), None);
    }
}
