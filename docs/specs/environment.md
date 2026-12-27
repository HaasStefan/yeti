# ENV-01: NixOS machine

[Feature map](../feature-map.md) · Planned

Use one NixOS Linux configuration for development and integration tests.
NixOS describes the machine in files. Users can import the same configuration
and add modules for their tools. Test the default configuration first.

## Machine contract

- Lock the Nix inputs and Rust toolchain. Record the kernel, Git and Rust
  versions in each test run. Write the CLI, daemon, worktree code and any
  future eBPF programs in Rust.
- Boot a disposable virtual machine (VM) with Git, OverlayFS and a local
  ext4 data disk. Enable extended attributes and directory entry types.
  These let OverlayFS store metadata and identify file types.
- Run the [daemon](daemon.md) as a system service. Only the service needs
  mount privileges. Make its workspace mounts visible to agent processes.
- Give two agents separate unprivileged Linux user IDs (UIDs). Permit
  both to use the service socket and the same test repository. Do not
  give either agent access to the other's workspace or service state.
  Processes with the same UID are one agent. This is not a sandbox for
  untrusted programs.

## VM checks

Boot from the locked inputs in GitHub Actions and locally with the same
test entry point. Record the invocation, input revisions and service log
so a contributor can reproduce failures. Repeat with an extra user module
that adds a tool. Confirm the default machine does not need that tool.

Before accepting requests, mount a disposable overlay on the data disk.
Check that an agent can edit a file in the view but cannot mount an
overlay or write to the base. Check that the second UID cannot enter the
first view. Remove the probe. With OverlayFS disabled, incompatible storage
or incorrect permissions, report the failed prerequisite and stay
unavailable. Never substitute a writable checkout.
