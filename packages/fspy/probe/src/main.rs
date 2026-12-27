#![no_std]
#![no_main]

use aya_ebpf::{
    helpers::{bpf_get_current_cgroup_id, bpf_get_current_pid_tgid, bpf_get_current_uid_gid},
    macros::{map, tracepoint},
    maps::{Array, HashMap},
    programs::TracePointContext,
};

#[map]
static GROUP: Array<u64> = Array::with_max_entries(1, 0);
#[map]
static WATCH: Array<u32> = Array::with_max_entries(512, 0);
#[map]
static PENDING: HashMap<u32, u64> = HashMap::with_max_entries(1024, 0);
#[map]
static DONE: HashMap<u32, [u64; 2]> = HashMap::with_max_entries(1024, 0);
#[map]
static LOSS: Array<u32> = Array::with_max_entries(1, 0);

fn lost() -> u32 {
    let _ = LOSS.set(0, 1, 0);
    0
}

fn scoped() -> bool {
    let Some(&group) = GROUP.get(0) else {
        return false;
    };
    group != 0
        && group == unsafe { bpf_get_current_cgroup_id() }
        && bpf_get_current_uid_gid() as u32 == 1001
}

#[tracepoint(category = "raw_syscalls", name = "sys_enter")]
pub fn task_04_enter(ctx: TracePointContext) -> u32 {
    if !scoped() {
        return 0;
    }
    let Ok(nr) = (unsafe { ctx.read_at::<u64>(8) }) else {
        return lost();
    };
    if WATCH.get(nr as u32) != Some(&1) {
        return 0;
    }
    let tid = bpf_get_current_pid_tgid() as u32;
    if PENDING.insert(tid, nr, 1).is_err() {
        return lost();
    }
    0
}

#[tracepoint(category = "raw_syscalls", name = "sys_exit")]
pub fn task_04_exit(ctx: TracePointContext) -> u32 {
    if !scoped() {
        return 0;
    }
    let Ok(nr) = (unsafe { ctx.read_at::<u64>(8) }) else {
        return lost();
    };
    if WATCH.get(nr as u32) != Some(&1) {
        return 0;
    }
    let tid = bpf_get_current_pid_tgid() as u32;
    let Ok(ret) = (unsafe { ctx.read_at::<u64>(16) }) else {
        return lost();
    };
    if unsafe { PENDING.get(tid) } != Some(&nr)
        || PENDING.remove(tid).is_err()
        || DONE.insert(tid, [nr, ret], 1).is_err()
    {
        return lost();
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
