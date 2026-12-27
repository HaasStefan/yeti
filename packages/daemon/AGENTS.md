# Working on the daemon

Follow the [root instructions](../../AGENTS.md). Read the
[lifecycle](../../docs/specs/daemon.md) and [machine](../../docs/specs/environment.md)
contracts. For a protocol change, check the [CLI](../../docs/specs/cli.md)
and its tests in the same PR.

Trace who owns each path and which record survives each step. Test an
interruption between steps in the VM. Repeat with another UID and with
an open file. Check retained data as well as the service reply.

For removal or recovery changes, run the [VERIFY-01 model](../../docs/specs/verification.md#rust-model)
and the [service interruption test](../../docs/specs/verification.md#service-interruption).
The model does not test the service wiring.

For [WT-03](../../docs/specs/daemon.md#wt-03-dashboard-worktrees), run
`cargo test --locked -p yeti-daemon --test wt_03_worktrees`. Run the
allocation check on Linux. Compare it with the guest overlay fixture.

For the optional [OBS-01](../../docs/specs/observation.md) observer, use
[Aya](https://github.com/aya-rs/aya) for Rust eBPF: `aya` in userspace
and `aya-ebpf` in the kernel. Keep the daemon independent of eBPF.
