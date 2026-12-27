use anyhow::{Context, Result, ensure};
use aya::{
    Ebpf,
    maps::{Array, HashMap},
    programs::TracePoint,
};

use super::operations::WATCH;

pub(super) struct Audit(Ebpf);

impl Audit {
    pub fn attach(id: u64) -> Result<Self> {
        ensure!(id != 0, "invalid cgroup");
        let mut bpf = Ebpf::load_file("/etc/yeti/task_04_probe.o")?;
        let mut watch = Array::<_, u32>::try_from(bpf.map_mut("WATCH").context("WATCH")?)?;
        for &nr in WATCH {
            watch.set(nr as u32, 1, 0)?;
        }
        for hook in ["enter", "exit"] {
            let program: &mut TracePoint = bpf
                .program_mut(&format!("task_04_{hook}"))
                .context("missing file probe")?
                .try_into()?;
            program.load()?;
            program.attach("raw_syscalls", &format!("sys_{hook}"))?;
        }
        Array::<_, u64>::try_from(bpf.map_mut("GROUP").context("GROUP")?)?.set(0, id, 0)?;
        Ok(Self(bpf))
    }

    pub fn confirm(&mut self, tid: i32, nr: i64, ret: i64) -> Result<()> {
        let mut done =
            HashMap::<_, u32, [u64; 2]>::try_from(self.0.map_mut("DONE").context("DONE")?)?;
        let key = tid as u32;
        let event = done.get(&key, 0).context("missing Aya outcome")?;
        ensure!(event == [nr as u64, ret as u64], "mismatched Aya outcome");
        done.remove(&key)?;
        Ok(())
    }

    pub fn finish(self) -> Result<()> {
        let pending = HashMap::<_, u32, u64>::try_from(self.0.map("PENDING").context("PENDING")?)?;
        let done = HashMap::<_, u32, [u64; 2]>::try_from(self.0.map("DONE").context("DONE")?)?;
        let loss = Array::<_, u32>::try_from(self.0.map("LOSS").context("LOSS")?)?;
        ensure!(
            loss.get(&0, 0)? == 0
                && pending.keys().next().is_none()
                && done.keys().next().is_none(),
            "lost or unmatched Aya events"
        );
        Ok(())
    }
}
