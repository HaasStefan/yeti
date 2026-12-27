# CON-01: Yeti Containers

[Feature map](../feature-map.md) · [Verified hosts](#con-05-platform-verification) · [#20](https://github.com/HaasStefan/yeti/issues/20)

The native client manages a NixOS virtual machine (VM) with QEMU, not
Docker. See [setup and first commit](../containers.md) and the
[command reference](cli.md#container-commands).

## Repository environments

Use the canonical checkout root and environment name as the instance
key. Use `default` if the name is absent. Share one VM across its
[OverlayFS worktrees](overlay.md). Run other names and checkouts
concurrently with separate disks and keys. List instances by stable ID,
not host path. Limit each host store to 1,024 instances. The guest
[daemon](daemon.md) has a separate limit of 1,024 records per user ID.

## CON-02: Boot image

[#30](https://github.com/HaasStefan/yeti/issues/30)

Build `x86_64-linux` and `aarch64-linux` images from the locked Yeti
flake. Boot `kernel` and `initrd` directly. Read the architecture,
Nix init path and guest packages from `image.json` version 1. Mount
`store.img` read-only at `/nix/store`. Keep the root filesystem in
memory. Include Git, the daemon, `yeti-guest` and the `agent` user.

Mount a separate ext4 disk at `/var/lib/yeti` for the repository,
worktrees, retained copies and guest host key. Never mount the host
checkout. Only initialize a new, all-zero disk with serial `yeti-data`,
a valid size and the boot argument `yeti.initialize=1`. Check the
filesystem and label on reuse. Refuse an unexpected disk. Do not
reformat it. Run `nix build --no-update-lock-file .#checks.x86_64-linux.con_02_volume`
on an x86-64 Linux builder to check initialization and refusal.

## CON-03: Host lifecycle

[#31](https://github.com/HaasStefan/yeti/issues/31)

`up` and `rebuild` read the optional `.yeti/container.json` from the
current checkout, not the selected revision. Use the
[version 1 JSON Schema](/schemas/container-v1.schema.json)
and its defaults. Require a regular file of at most 64 KiB. Reject
links, duplicate keys, unknown fields, host paths and commands. Accept
1 to 16 CPUs, 512 to 32,768 MiB of memory and 2 to 256 GiB of disk.
Require the image to contain the same set of extra packages as the
configuration. Use at most 64 unique top-level names from pinned Nixpkgs.

For `up` and `rebuild`, select the image in this order: `--image`,
`YETI_IMAGE_DIR`, then the recorded path. Keep the image, private host
storage and tools outside the checkout. Hardware acceleration requires the client and
guest architectures to match. Use `kvm` on Linux, `hvf` on macOS and
`whpx` on Windows. Do not fall back to software. Only explicit
`--accel tcg` permits emulation, including a different guest architecture.

Use a dedicated Secure Shell (SSH) identity per instance over loopback.
Pin the first guest key from the VM console. Refuse a changed key.
Restrict SSH to `yeti-guest`. Do not forward an SSH agent.

- `up` creates, starts or reuses a VM, then imports the revision. For
  an initialized VM, reject changes to the saved settings, accelerator
  or image path. Allow a different accelerator on retry after a failed
  first boot only if the VM is stopped and uninitialized. Never format
  a used disk. If import fails, the VM can still be running. Inspect
  it before trying `sync`.
- `stop` requests a graceful shutdown. `start` uses only the recorded
  image and settings. Ignore `YETI_IMAGE_DIR` and project changes.
- `rebuild` validates the current configuration and image. Allow changes
  to `cpus`, `memoryMiB` and `packages` if the package set matches the
  image. Reject changes to `diskGiB` or guest architecture. Keep the
  original disk and keys. Neither `start` nor `rebuild` imports source.
- `destroy` requires a stopped instance and a disk of the recorded size.
  Move the instance to `archive/<archive>/instance` in private storage.
  Return the archive name. Never delete the disk. Refuse an uncertain
  launch or shutdown. Report `unknown` in `containers` if the client
  cannot confirm the state.

## CON-04: Git exchange

[#32](https://github.com/HaasStefan/yeti/issues/32)

`up` and `sync` send a complete Git pack for `HEAD`, a local branch,
a tag or a full SHA-1 commit ID. Reject ambiguous names, missing history
and packs over 8 GiB. Validate each pack before updating a reference.
Register the guest's bare repository as `repo`. Only advance `main`
to a descendant. While any worktree record exists, accept only the
same commit. Never update live worktrees in place.

`--include-dirty` requires the selected commit to equal `HEAD`.
Use a separate index and object directory. Capture the working files,
deletions and non-ignored untracked files, not a separate staged version.
If the tree differs, create a snapshot commit with `HEAD` as its parent.
Do not move a host reference.

Run `vm` and `exec` as the non-root `agent`. Apply the usual
[source restrictions](source.md#import) on worktree creation.
Require a ready worktree for `exec` and `export`. Limit `exec` to
five minutes and guest JSON messages to 1 MiB each.

`export` transfers the worktree's current `HEAD` and its history, not
uncommitted edits. Create an unused local branch. Reject a branch in
use by any host worktree. Never overwrite a reference or change the
host checkout, index or current branch.

## CON-05: Platform verification

[#33](https://github.com/HaasStefan/yeti/issues/33)

The [run for `ec3d055`](https://github.com/HaasStefan/yeti/actions/runs/52134102799)
built both guest images on Linux. Each hosted job passed
[`con_05_native_lifecycle`](https://github.com/HaasStefan/yeti/blob/main/tests/containers/con_05.rs)
and recorded five distinct guest boot IDs.

| Native host and job | Guest | Verified mode |
| --- | --- | --- |
| [Ubuntu 24.04, x86-64](https://github.com/HaasStefan/yeti/actions/runs/52134102799/job/161208643114) | `x86_64-linux` | KVM hardware acceleration |
| [macOS 15, Apple silicon](https://github.com/HaasStefan/yeti/actions/runs/52134102799/job/161208643145) | `aarch64-linux` | TCG software emulation |
| [Windows Server 2025, x86-64](https://github.com/HaasStefan/yeti/actions/runs/52134102799/job/161208643109) | `x86_64-linux` | TCG software emulation |

The same test also passed locally on macOS Arm64 with QEMU 11.2.0,
HVF hardware acceleration and the same `aarch64-linux` image.

The [run for `d39aaa4`](https://github.com/HaasStefan/yeti/actions/runs/52152059586)
verified the Task dashboard bridge on
[Linux with KVM](https://github.com/HaasStefan/yeti/actions/runs/52152059586/job/161267110292),
[macOS with TCG](https://github.com/HaasStefan/yeti/actions/runs/52152059586/job/161267110300)
and [Windows with TCG](https://github.com/HaasStefan/yeti/actions/runs/52152059586/job/161267110194).
Each host recorded two `task_02_dashboard` events in `events.jsonl`.
Both events reported `loopback: true`, `history: true` and
`foreignOrigin: 403`. These runs do not verify WHPX.

The [workflow](https://github.com/HaasStefan/yeti/blob/main/.github/workflows/containers.yml)
runs on pull requests, pushes to `main` and manual requests. To test
another branch before a pull request, include `[container-check]` in
the message of the last commit you push. Other branch pushes skip both
the image builds and the native tests.

Check `events.jsonl` for the host, CPU architecture, image, QEMU
accelerator, guest boot IDs and final result. A build or simulated
guest is not runtime evidence.

1. Boot each guest. Commit independently in two worktrees. Restart and
   rebuild. Recover both commits and unsaved edits. Test refusal of
   destructive operations.
2. Test dirty input with and without consent, conflicting imports and
   export to new and existing branches. Check unrelated host edits.
3. Reuse `default`. Run another name and another repository concurrently.
   Check isolation, resource limits and failures for missing prerequisites.
4. Check `task_02_dashboard` on each host. Open the [Task dashboard](task-insights.md)
   on loopback and read the empty run history. Expect HTTP 403 for a
   foreign origin. Reject a missing worktree and a port in use. Check
   that the agent owns the guest socket directory and its mode is `0700`.
   Close the client and check that the socket disappears. Reopen the
   dashboard and stop the VM. Check that the client exits.
