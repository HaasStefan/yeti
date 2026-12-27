# OBS-01: Optional eBPF observation

[Feature map](../feature-map.md) · Research · [#1](https://github.com/HaasStefan/yeti/issues/1)

Can a diagnostic tell an operator which process tried to write to the
base? eBPF lets a program observe selected kernel events. It does not
seal the [source](source.md). The base must stay protected without it.

## Experiment

Use [Aya](https://github.com/aya-rs/aya) for the Rust eBPF observer.
Use `aya` for the userspace loader and `aya-ebpf` for the kernel program.

In the [test VM](environment.md), attach the program to the
`syscalls:sys_enter_openat` and `syscalls:sys_exit_openat` tracepoints.
Check for `CONFIG_BPF`, `CONFIG_BPF_SYSCALL`, `CONFIG_FTRACE_SYSCALLS`
and both events. Use a privileged test loader, not the agent. Record
the kernel, capabilities and policy needed for attachment.

1. Start with tracing off. Attempt a write-open on a read-only base path
   exposed to the test process. Expect denial. Edit the same file in the
   [merged view](overlay.md). Expect copy-up and no base change.
2. Repeat with tracing on. Use a known `openat` call with write flags.
   Pair entry and exit by thread ID. Record the UID, path, flags and
   return value. A request is an attempt. A negative permission or
   read-only error shows denial. A file descriptor proves only that
   the open succeeded. Compare file bytes before and after the write.
3. Deny attachment and force event loss with a small event buffer.
   Report unavailable tracing and dropped records. Repeat the file
   checks. Neither condition may stop the service or weaken protection.

Relative paths, aliases, other system calls and existing descriptors can
make events ambiguous or invisible. No events does not mean no writes.
Report missed cases, overhead and whether the evidence warrants an
optional diagnostic. Do not make observation a service requirement.
