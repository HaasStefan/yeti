# ENV-01: NixOS machine

[Feature map](../feature-map.md) · Implemented · [#4](https://github.com/HaasStefan/yeti/issues/4)

Use one NixOS Linux configuration for development and integration tests.
NixOS describes the machine in files. Users can import the same configuration
and add modules for their tools. Test the default configuration first.

## Test the machine without a service

Run the [factory checks](factory.md) with Linux Kernel-based Virtual
Machine (KVM) support. The `env_01_vm` test boots two disposable
virtual machines (VMs). Both import the `env_01_machine` module.
Each machine formats a separate empty disk as ext4 at `/var/lib/yeti`.
The `nodev` and `nosuid` options disable device files and set-user-ID
execution on this disk. The data mount must be shared with no master.
This lets the host send unmount events to services that use a separate
mount namespace. It does not give agents access to other views.
Do not import this VM module on a live host.

On the base machine, check the Git version and create a commit. Mount
two OverlayFS views of one read-only base. Run one agent per view.
Expect a direct write to the base to fail. Check that an edit copies
the file to one upper directory. Delete a second file in that view.
The other view and the base must keep both originals. Deny access to
the other view and the backing paths. Unmount and remove the probe.

Run `yeti list` as an agent without a daemon. Expect exit status 3 and
the `unavailable` error from the command-line interface (CLI).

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

## Test the service

Run this command from the root of the checkout:

```sh
nix build --no-update-lock-file -L .#checks.x86_64-linux.d_01_vm
```

Expect a new VM to run the four privileged [OverlayFS tests](overlay.md).
The VM creates a root-owned Git repository on a different filesystem.
It mounts the repository read-only before it starts `yetid.service`.
Alice and Bob each create a workspace named `same`. Each user commits
to a private branch named `work`. The test checks the original files,
the two commits and access to the shared objects.

Start a service with `PrivateTmp=yes` after creating a workspace.
The service must see the initial mount. Expect normal removal to
remove that mount while the service keeps running.

An open file or an explicit private bind mount must block removal. The test
restarts the service with the private mount active. It checks the last
write in the saved copy. After cleanup, both users must still be able to
commit in their saved copies. These are expected results, not a release
report.

## Use the service on NixOS

Use a test host first. Use `x86_64-linux`, Linux 6.8 or later, OverlayFS
and a recent util-linux with `X-mount.idmap`. Use a separate, writable
ext4 filesystem with a root-owned top directory. Do not use the VM
disk module. The service module does not create or format a disk.

1. Prepare a complete, root-controlled [Git repository](source.md) at
   `/var/lib/repos/demo`. Use a repository with a commit on `main`.
   Do not use a checkout that an agent can change. Access to `demo`
   includes its history.
2. Check the numeric user IDs with `id -u alice` and `id -u bob`.
   The example uses `1001` and `1002`. Substitute the actual values.
3. Add `inputs.yeti.url = "github:HaasStefan/yeti";` to the host flake.
   Include `yeti` in the arguments of its `outputs` function. Add
   `yeti.nixosModules.default` and the module below to the `modules`
   list of the host configuration. Replace `YETI` with the label of
   the prepared disk. Keep the host flake lock under version control.

```nix
{
  fileSystems."/var/lib/yeti" = {
    device = "/dev/disk/by-label/YETI";
    fsType = "ext4";
    options = [ "nodev" "nosuid" ];
  };
  users.users.alice.extraGroups = [ "yeti" ];
  users.users.bob.extraGroups = [ "yeti" ];
  services.yeti = {
    enable = true;
    repositories.demo = {
      path = "/var/lib/repos/demo";
      uids = [ 1001 1002 ];
    };
  };
}
```

4. Apply the host configuration. For a host named `lab`, run
   `sudo nixos-rebuild switch --flake .#lab` from the host flake.
   Expect `systemctl is-active yetid.service` to print `active`.
   If it fails, run `sudo journalctl -u yetid.service -b`. Check the
   disk mount, repository permissions and startup probe in the log.
5. Log out and log in again as Alice to get the new group membership.
   Run `yeti create demo main fix`. Expect a JSON reply with state
   `ready` and a `path`. Run `yeti inspect fix` to see the path again.
   Run `git status` in that directory. Expect a clean `work` branch.
6. Leave the directory before you run `yeti remove fix`. Expect
   `retained_path` to be null for an unchanged workspace. To keep
   changes, use `yeti remove fix --retain`. Check the saved path in
   the reply. See the [CLI guide](cli.md) for error codes.

The module installs Git, `yeti` and `yetid`. It writes the grants to
`/etc/yeti/config.json` and starts the [daemon](daemon.md) as root.
The module runs `mount --make-shared /var/lib/yeti`. Check the result
with `findmnt -n -o PROPAGATION --mountpoint /var/lib/yeti`. Expect
`shared` only. If the mount also has a master, use a separate ext4
mount in the host namespace. Do not enable settings that put the
daemon in a separate mount namespace.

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
