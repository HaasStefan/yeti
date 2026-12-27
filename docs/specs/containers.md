# CON-01: Yeti Containers

[Feature map](../feature-map.md) · In progress, not verified · [#20](https://github.com/HaasStefan/yeti/issues/20)

The proposed native clients for Windows, macOS and Linux manage NixOS
virtual machines (VMs), not Docker containers. Keep the existing local
[Unix commands](cli.md) unchanged.

## Repository environments

Use one VM per canonical Git root and environment name. Use `default`
if the name is absent. Share the VM across OverlayFS worktrees. Allow
concurrent environments with separate writable data. Keep instance
state and secrets in private host storage outside the checkout.
Keep the daemon's limit of 1,024 records per user ID until lists support
pagination.

## CON-02: Boot image

[#30](https://github.com/HaasStefan/yeti/issues/30)

Build `x86_64` and `aarch64` guests from pinned Nix inputs. Boot Linux
directly with QEMU. Include Git, the [daemon](daemon.md) and a separate
non-root agent. Keep repositories and worktrees on a persistent ext4
disk. Never format an existing data disk or mount the host checkout.

## CON-03: Host lifecycle

[#31](https://github.com/HaasStefan/yeti/issues/31)

```text
yeti up [--name NAME] [--revision REV] [--include-dirty] [--image DIR] [--accel auto|kvm|hvf|whpx|tcg]
yeti containers
yeti stop|start|rebuild|destroy [--name NAME]
```

`up` starts or reuses an environment. `containers` lists instances.
Preserve commits and unsaved edits across stop, start and rebuild.
Refuse destruction if Yeti cannot rule out data loss.

Validate optional `.yeti/container.json` against the versioned JSON
Schema published from this repository. Use `version: 1` and schema
defaults for omitted `cpus`, `memoryMiB`, `diskGiB` and `packages`.
Limit resources. Let packages extend the guest only. Reject unknown
settings, host commands and host paths. Select a trusted image directory
outside the checkout with `--image` or `YETI_IMAGE_DIR`.

Use hardware acceleration by default: KVM on Linux, HVF on macOS and
WHPX on Windows. If the required accelerator or matching image is
missing, report what to enable or install. Never fall back silently.
Allow software emulation only with `--accel tcg` for tests or hosts
without acceleration. Identify it as software.

Use SSH over loopback with a dedicated identity per instance. Reject
unknown or changed guest keys. Use stable instance IDs, not host paths.
Version commands, replies and capabilities. Provide deterministic help
and schemas. Print one JSON reply per invocation. On failure, return a
stable error code and a recovery action.

## CON-04: Git exchange

[#32](https://github.com/HaasStefan/yeti/issues/32)

```text
yeti sync [--name NAME] [--revision REV] [--include-dirty]
yeti vm [--name NAME] -- <create|inspect|list|remove> [ARGS...]
yeti exec [--name NAME] WORKTREE -- CMD ...
yeti export [--name NAME] WORKTREE BRANCH
```

`up` and `sync` transfer the selected commit (default `HEAD`) as a Git
pack to the guest's bare repository. Register it as `repo` on branch
`main`. Include uncommitted input only with `--include-dirty`. Reject
conflicting imports without changing existing worktrees.

`vm` runs the [worktree command](cli.md) in the guest. `exec` runs the
command as the agent in the selected worktree. Only `export` returns a
commit. Create a new host branch at the worktree commit. Never overwrite
a ref or change the host index or working files.

## CON-05: Platform verification

[#33](https://github.com/HaasStefan/yeti/issues/33)

Run the native client on actual Windows, macOS and Linux hosts. Test
both guest architectures. Record the host OS, CPU architecture, guest
image and actual accelerator. Cross-compilation is not runtime evidence.

1. Boot each guest. Commit independently in two worktrees. Restart and
   rebuild. Recover both commits and unsaved edits. Test refusal of
   destructive operations.
2. Test dirty input with and without consent, conflicting imports and
   export to new and existing branches. Check unrelated host edits.
3. Reuse `default`. Run another name and another repository concurrently.
   Check isolation, resource limits and failures for missing prerequisites.
