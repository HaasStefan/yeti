# ENV-01: NixOS machine

[Feature map](../feature-map.md) · In progress · [#4](https://github.com/HaasStefan/yeti/issues/4)

Use one NixOS Linux configuration for development and integration tests.
NixOS describes the machine in files. Users can import the same configuration
and add modules for their tools. Test the default configuration first.

## First checkpoint

Run the [factory checks](factory.md) with Linux Kernel-based Virtual
Machine (KVM) support. The `env_01_vm` test boots two disposable
virtual machines (VMs). Both import the
`env_01_machine` module. Each machine formats a separate empty disk as
ext4 at `/var/lib/yeti`. Mounts under this path must not propagate to
other mount namespaces. Do not import this VM module on a live host.

On the base machine, check the Git version and create a commit. Mount
two OverlayFS views of one read-only base. Run one agent per view.
Expect a direct write to the base to fail. Check that an edit copies
the file to one upper directory. Delete a second file in that view.
The other view and the base must keep both originals. Deny access to
the other view and the backing paths. Unmount and remove the probe.

Run `yeti list` as an agent without a daemon. Expect exit status 3 and
the `unavailable` error. This checks the installed CLI and the machine
prerequisites. It does not replace the service and ownership tests below.

To extend the VM, add a NixOS module to the `imports` list of the
`extended` node in `nix/env_01_vm.nix`. For example:

```nix
{ pkgs, ... }:
{
  environment.systemPackages = [ pkgs.hello ];
}
```

Run the machine check again. Expect `hello` to print `Hello, world!`
on the extended machine only. Keep the base module unchanged.

## Release contract

- Lock the Nix inputs and Rust toolchain. Record the kernel, Git and Rust
  versions in each test run. Write the CLI, daemon, worktree code and any
  future eBPF programs in Rust.
- Boot a disposable VM with Git, OverlayFS and a local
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
