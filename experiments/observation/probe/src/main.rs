#![no_std]
#![no_main]

use aya_ebpf::{
    helpers::{bpf_get_current_pid_tgid, bpf_get_current_uid_gid},
    macros::{map, tracepoint},
    maps::{Array, RingBuf},
    programs::TracePointContext,
};

#[map]
static TARGET: Array<[u64; 3]> = Array::with_max_entries(1, 0);
#[map]
static PENDING: Array<[u64; 4]> = Array::with_max_entries(1, 0);
#[map]
static DROPS: Array<u64> = Array::with_max_entries(1, 0);
#[map]
static EVENTS: RingBuf = RingBuf::with_byte_size(4096, 0);

#[tracepoint(category = "syscalls", name = "sys_enter_openat")]
pub fn obs_01_enter(ctx: TracePointContext) -> u32 {
    let Some(&[child, base, view]) = TARGET.get(0) else {
        return 0;
    };
    let thread = bpf_get_current_pid_tgid();
    if child == 0 || thread != child {
        return 0;
    }
    let uid = bpf_get_current_uid_gid() & 0xffff_ffff;
    if uid != 1001 {
        return 0;
    }
    let Ok(path) = (unsafe { ctx.read_at::<u64>(24) }) else {
        return 0;
    };
    let label = if path == base {
        0
    } else if path == view {
        1
    } else {
        return 0;
    };
    if let Ok(flags) = unsafe { ctx.read_at::<u32>(32) } {
        let _ = PENDING.set(0, [thread, uid, label, u64::from(flags)], 0);
    }
    0
}

#[tracepoint(category = "syscalls", name = "sys_exit_openat")]
pub fn obs_01_exit(ctx: TracePointContext) -> u32 {
    let thread = bpf_get_current_pid_tgid();
    let Some(&[child, _, _]) = TARGET.get(0) else {
        return 0;
    };
    if child == 0 || thread != child {
        return 0;
    }
    let Some(pending) = PENDING.get_ptr_mut(0) else {
        return 0;
    };
    let [entry, uid, label, flags] = unsafe { *pending };
    if entry != thread || uid != bpf_get_current_uid_gid() & 0xffff_ffff {
        return 0;
    }
    unsafe { (*pending)[0] = 0 };
    if let Ok(ret) = unsafe { ctx.read_at::<u64>(16) } {
        let event = [thread, uid, label, flags, ret];
        if EVENTS.output::<[u64; 5]>(event, 0).is_err() {
            if let Some(count) = DROPS.get(0) {
                let _ = DROPS.set(0, count.wrapping_add(1), 0);
            }
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
