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
- Run the [daemon](daemon.md) as a system service. It manages the host
  mounts. Agents need no host mount privileges. They may have private
  mounts in their own Linux namespaces.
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

Before accepting requests, use a disposable overlay to check
[ownership and edits](overlay.md). Remove the probe. If OverlayFS,
storage or ownership checks fail, report the failed prerequisite and
stay unavailable. Never substitute a writable checkout.

Test both UIDs normally and inside private user and mount namespaces.
Neither agent may change service mounts on the host, access the backing
directories, write directly to the base or enter the other's view. A
private mount is not a failure. Test its effect on [removal](daemon.md).
