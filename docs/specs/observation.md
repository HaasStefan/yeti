# OBS-01: Optional eBPF observation

[Feature map](../feature-map.md) · Research · [#1](https://github.com/HaasStefan/yeti/issues/1)

Can a diagnostic tell an operator which process tried to write to the
base? eBPF lets a program observe selected kernel events. It does not
seal the [source](source.md). The base must stay protected without it.

## Experiment

Use [Aya](https://github.com/aya-rs/aya) for the Rust eBPF observer.
Use `aya` for the userspace loader and `aya-ebpf` for the kernel program.

Only in a disposable x86_64 [test VM](environment.md), attach to the
`syscalls:sys_enter_openat` and `syscalls:sys_exit_openat` tracepoints.
Check `CONFIG_BPF`, `CONFIG_BPF_SYSCALL`, `CONFIG_FTRACE_SYSCALLS`,
`CONFIG_PERF_EVENTS` and both events. Use a root loader with BPF and
performance monitoring privileges (`CAP_BPF` and `CAP_PERFMON`, or
`CAP_SYS_ADMIN`). Record the kernel, effective capabilities, performance
event policy and trace field offsets. Reject a missing prerequisite or
a different layout. Do not attach on the host. Do not run the service
or use a real checkout as the base.

Use a fresh ext4 fixture per case. Expose only the read-only bind mount
and the OverlayFS view of one synthetic file to a dedicated child with
user ID (UID) 1001. This exception to the normal hidden base tests the
mount itself. Before reading event arguments, match the child's process
and thread IDs and UID. Accept only the two fixed pathname addresses
from that child. Do not read user memory or accept a target from the
command line. Report the path from the corresponding fixture label.

1. Start with tracing off. Attempt a write-open on a read-only base path
   exposed to the test process. Expect denial. Edit the same file in the
   [merged view](overlay.md). Expect copy-up and no base change.
2. Repeat with tracing on. Use a known `openat` call with write flags.
   Pair entry and exit by thread ID. Record the UID, path, flags and
   return value. A request is an attempt. A negative permission or
   read-only error shows denial. A file descriptor proves only that
   the open succeeded. Compare file bytes before and after the write.
3. Deny `perf_event_open` for the test loader. Require an attachment
   failure with `EPERM`, not a load failure or a missing hook. Report
   tracing as unavailable. Repeat the same file checks without tracing.
4. Withhold reads from a one-page ring buffer until the child finishes
   a longer run. Require both delivered and dropped records. Count
   failed submissions in the kernel. The two counts must add up to the
   known number of calls. Repeat the file checks.

For each pair, require `EROFS` on the base and a descriptor on the
merged view. Check the original bytes through the descriptor before
writing. Write only through the last descriptor. Require unchanged
base bytes and changed bytes in both the upper file and merged view.
Record elapsed workload time with tracing off and on. Exclude setup
and attachment. A single comparison is not a performance guarantee.

## Run the experiment

Use a clean checkout, `rustup` and an x86_64 Linux builder with the
[factory prerequisites](factory.md#inputs-and-checks). From the root, run:

```sh
bash experiments/observation/obs_01.sh
```

The [workflow](https://github.com/HaasStefan/yeti/blob/main/.github/workflows/observation.yml)
uses the same command. The script builds the [probe](https://github.com/HaasStefan/yeti/blob/main/experiments/observation/probe/src/main.rs)
with Rust `nightly-2026-03-05`, `rust-src` and `bpf-linker` 0.10.3.
The [VM definition](https://github.com/HaasStefan/yeti/blob/main/nix/obs_01_vm.nix)
uses the root flake's locked Nixpkgs and machine module. Only the VM
runs the [loader and workload](https://github.com/HaasStefan/yeti/blob/main/experiments/observation/src/main.rs).
The experiment has its own Cargo lock. It is not a release check.

Look for these [VM checks](https://github.com/HaasStefan/yeti/blob/main/nix/obs_01_vm.py)
in the build log. These are expected results, not measurements.

| Check | Expected evidence |
| --- | --- |
| `obs_01_prerequisites` | Kernel version, configuration, policy and field offsets. |
| `obs_01_off` | 32 pairs without loading a program. |
| `obs_01_on` | 64 delivered, none dropped. Sample the first denial and descriptor. |
| `obs_01_unavailable` | Attachment returns `EPERM`. All 32 pairs still run. |
| `obs_01_loss` | Delivered and dropped records total 256. Both counts are positive. |

Each workload must log `checked_bytes base=original view=modified upper=modified`.
Record the commit, object hash, `elapsed_ns` and `workload_delta_ns`
(on minus off). If a check fails, inspect the first failing subtest.
Correct the prerequisite or fixture and run again in a new VM.

## Decision

Keep OBS-01 as research. A passing run would identify an attempted
write-open in this fixture, not prove a write or justify a privileged
production observer. There is no service dependency. VM results and
overhead measurements are pending.

The path labels apply only to the two fixed addresses. They do not
resolve aliases or relative paths. Other system calls and writes to
existing descriptors can be invisible. No events does not mean no writes.
