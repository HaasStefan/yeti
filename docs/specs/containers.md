# CON-01: Yeti Containers

[Feature map](../feature-map.md) · Planned · [#20](https://github.com/HaasStefan/yeti/issues/20)

[Yeti Worktrees](../getting-started.md) runs on NixOS (`x86_64-linux`).
The proposed native command-line clients for Windows, macOS and Linux
would start a NixOS virtual machine (VM) from a local Git checkout.

## Repository environments

Reuse one default VM per repository. Each additional named environment
gets its own VM. Run instances of the same or different repositories
together. Keep their writable data separate.

Put all repository-local Yeti configuration under `.yeti/`. Use JSON
only, not TOML. Validate it against versioned JSON Schemas that Yeti
maintains and publishes from this repository. Pin the guest inputs in
these files and let projects add packages. Keep machine state and
secrets outside the repository.

Copy the selected commit into separate guest storage. Do not mount the
host checkout for writes. Include uncommitted edits or return a commit
only on request. Preserve work across stops, restarts and rebuilds.
Refuse operations that would discard unsaved work.

The guest runs the daemon and stores many OverlayFS worktrees. Capacity
depends on CPU, memory and disk space. The [daemon](daemon.md) currently
limits each user ID to 1,024 records. Return lists in pages before
raising that limit.

## Host support

Use stable instance IDs, not local paths, in the client protocol.
Version the machine-readable commands, replies and capability reports.

The proposed QEMU accelerators are WHPX on Windows, HVF on macOS and
KVM on Linux. Check the host CPU architecture separately from the
operating system. If acceleration or a matching guest image is missing,
stop and explain what to enable or install.

## Acceptance checks

Test each supported operating system and CPU architecture on a real host.
Record both, the accelerator and the guest image. Cross-compilation alone
does not count.

1. Boot the guest. Create two isolated worktrees and commit different
   edits. Restart and rebuild. Recover both commits and any unsaved edits.
2. Return one commit without changing unrelated host edits.
3. Reuse the default VM. Run a second named instance and another
   repository at the same time. Verify isolation and test resource limits.
