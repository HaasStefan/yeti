# Nix and NixOS

Two machines can have the same Git version and different Linux kernels.
If an [OverlayFS](./overlayfs.md) test fails on only one machine, the
Git version alone cannot explain the difference.

**Nix** is a package manager. It builds and installs software. You can
use Nix without NixOS.

**NixOS** is a Linux distribution that uses Nix to build the system.
You describe the system in configuration files called **modules**.
One module can select a kernel. Another can add tools or start a service.

## Identify three versions

Run these commands as a regular user in a disposable NixOS VM.
You do not need a Yeti configuration.

```sh
nix --version
nixos-version
uname -r
```

**Expected result:** The first line identifies the Nix package manager.
The second gives the NixOS release. The third gives the release of the
running Linux kernel. Use the third line to compare kernels when you
investigate a mount failure.

## Yeti design

The plan calls for a [dedicated NixOS system](../specs/environment.md).
The default configuration will fix the input revisions and the Rust
toolchain for local and automated tests. You can add a module for your
own tools without editing the default configuration.

The Rust command-line client will send requests to a background service,
the daemon. The daemon will use the Rust worktree library to mount
OverlayFS. The client will not need mount privileges.

References: [Nix manual](https://nix.dev/manual/nix/stable/introduction)
and [NixOS manual](https://nixos.org/manual/nixos/stable/).

Next: [Read a file-open event with eBPF](./ebpf.md).
