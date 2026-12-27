# Yeti Containers

Run [Yeti Worktrees](getting-started.md) in a NixOS virtual machine
(VM). The VM gets a Git commit and its history. It never mounts your
checkout.

The [lifecycle checks](specs/containers.md#con-05-platform-verification)
passed on Linux with KVM, macOS with HVF and TCG, and Windows with
TCG. Windows hardware acceleration (WHPX) was not tested.

## Build the native client

Install Git, Rust 1.87 or later with Cargo, OpenSSH (`ssh` and
`ssh-keygen`) and QEMU. Keep the tools on `PATH` outside your project.
Use `qemu-system-x86_64` for an x86-64 guest or `qemu-system-aarch64`
for an Arm64 guest. For hardware acceleration, match the guest to the
native client architecture.

| Host | Default accelerator | Requirement |
| --- | --- | --- |
| Linux | `kvm` | Read and write access to `/dev/kvm` |
| macOS | `hvf` | QEMU with Hypervisor.framework support |
| Windows | `whpx` | Windows Hypervisor Platform enabled and QEMU with WHPX support |

Use the same Yeti revision for the client and guest. From the root of
a Yeti checkout on the host, run:

```sh
cargo install --locked --path packages/cli
yeti schema containers
```

Expect one JSON reply with `ok: true` and `data.version: 1`. This
[catalog](specs/cli.md#container-commands) works without a running VM.

## Get the guest image

Use a trusted [Yeti Containers run](https://github.com/HaasStefan/yeti/actions/workflows/containers.yml)
for the client revision. Download `con-05-image-x86_64-linux` for
x86-64 or `con-05-image-aarch64-linux` for Arm64. For example, with
the GitHub CLI signed in, download the x86-64 image for `ec3d055`:

```sh
gh run download 52134102799 -R HaasStefan/yeti -n con-05-image-x86_64-linux
```

Expect `guest.tar.gz` in the current directory. Image artifacts expire
after seven days. If the artifact is available, [extract it](#extract-the-image).
Otherwise, build it from source.

### Build the guest image

Use the same Yeti revision on a Linux builder for the guest CPU:
`aarch64-linux` for Arm64 (including Apple silicon) or `x86_64-linux`
for x86-64 (including Intel Macs). Enable `nix-command` and `flakes`
in Nix. From the Yeti source root, run:

```sh
nix build --no-update-lock-file -L .#container-image
tar -chzf guest.tar.gz -C result kernel initrd store.img image.json
```

Copy `guest.tar.gz` to the host.

### Extract the image

Extract `guest.tar.gz` into a new, trusted
directory outside the project. Keep all four files together. For
example, from the directory with the archive on Linux or macOS:

```sh
export YETI_IMAGE_DIR="$HOME/yeti-image"
mkdir "$YETI_IMAGE_DIR"
tar -xzf guest.tar.gz -C "$YETI_IMAGE_DIR"
```

On Windows, use PowerShell:

```powershell
$env:YETI_IMAGE_DIR = "$HOME\yeti-image"
mkdir $env:YETI_IMAGE_DIR
tar -xzf guest.tar.gz -C $env:YETI_IMAGE_DIR
```

`image.json` identifies the guest architecture and [extra packages](#add-guest-tools).
Use `--image DIR` on `up` or `rebuild` to override `YETI_IMAGE_DIR`.

## Start a project

In the same shell, change to your project's Git checkout. Use a
complete SHA-1 repository with at least one commit. The optional
`.yeti/container.json` file has these defaults:

```json
{
  "version": 1,
  "cpus": 2,
  "memoryMiB": 2048,
  "diskGiB": 8,
  "packages": []
}
```

Only `version` is required if you create the file. Check the
[schema](/schemas/container-v1.schema.json) before changing the limits.
Do not put host paths, commands or keys in it.

`up` uses hardware acceleration by default. For software emulation,
add `--accel tcg` to each `up` for that environment. Expect
`data.software` to be `true` only in this mode.

```sh
yeti up
yeti containers
yeti vm -- create repo main fix
yeti vm -- create repo main check
yeti vm -- list
```

`up` starts or reuses `default` and imports `HEAD` as `main` in the
guest repository `repo`. Expect `data.state` to be `running` and
`data.commit` to match `git rev-parse HEAD`. Both worktrees start at
this commit. Their paths are inside the guest.

## Return a commit

Run commands as the guest's `agent` user. This example makes an empty
commit so it works without changing any project file.

```sh
yeti exec fix -- git commit --allow-empty -m review
yeti exec fix -- git rev-parse HEAD
yeti exec check -- git rev-parse HEAD
yeti export fix review/fix
git --no-pager log -1 --oneline review/fix
```

Check `data.exit_code` for each program and `data.stdout` for its
output. Only `fix` has the new commit. `export` creates an unused host
branch at that commit. It does not switch branches, change your index
or copy uncommitted guest edits.

## Sync or use another environment

`yeti sync --revision HEAD` repeats the import without restarting the
VM. Use `--revision` on `up` or `sync` to select a local branch, tag
or full commit ID.
The guest only accepts a new commit if it advances `main` and no
worktree records remain. To keep the current worktrees, start another VM:

```sh
yeti up --name review
yeti vm --name review -- list
yeti stop --name review
```

A new `review` has its own disk and an empty list. Another checkout
also gets its own `default`. To include local edits, first check for
private files. `yeti up --name draft --include-dirty` snapshots the
working files at `HEAD`, including deletions and non-ignored untracked
files. It does not preserve staging separately. `sync` accepts the
same flag. An exported commit can include that snapshot in its history.

## Restart or retire a VM

```sh
yeti stop
yeti start
yeti rebuild
yeti vm -- inspect fix
```

Expect `fix` to be `ready`. Both `start` and `rebuild` keep commits
and uncommitted worktree edits on the data disk.

- `start` uses the recorded image and settings. It ignores changes to
  `YETI_IMAGE_DIR` and `.yeti/container.json`.
- `rebuild` reads and validates `.yeti/container.json` again. Use it
  to change `cpus`, `memoryMiB` or `packages`. Supply a matching image
  if the packages change. Yeti does not run Nix. It rejects changes
  to `diskGiB`. Use a new environment for a different disk size.

`yeti destroy --name review` archives the stopped `review` instance.
It refuses a running VM. It does not delete the disk or keys. Save
`data.archive` to locate the copy under `archive/<archive>/instance`
in the private host store. There is no restore command.

## Add guest tools

For example, set `"packages": ["ripgrep"]` in `.yeti/container.json`.
On the matching Linux builder, replace the image build command with:

```sh
nix build --no-update-lock-file -L --impure --expr '
  (builtins.getFlake (toString ./.)).lib.containerImage {
    system = builtins.currentSystem;
    packages = [ "ripgrep" ];
  }'
```

[Package and extract the result](#build-the-guest-image) in a new
directory. Expect `ripgrep` in `image.json`. Set `YETI_IMAGE_DIR` to
that directory. From the project checkout, run `yeti rebuild`, then
`yeti exec fix -- rg --version`. Expect the version in `data.stdout`.

## Troubleshooting

- `invalid`: Check `.yeti/container.json` against `data.config` in
  `yeti schema containers`. Use `refs/heads/NAME` or `refs/tags/NAME`
  if a revision is ambiguous.
- `unavailable`: Check the image files, CPU, accelerator and `PATH`.
  Run `yeti containers`. If the first boot failed before initialization
  and the VM is stopped, you can retry with `yeti up --accel tcg`.
  Yeti never reformats a used disk. If the VM started but import failed,
  correct the cause and run `yeti sync`.
- `conflict`: Use `rebuild` for changed settings or a new environment
  to change the accelerator of an initialized VM.
  For an existing export branch, choose an unused name. If the guest
  key changed, verify the image and recover the original disk.
- `needs_retention`: Export commits before removal. `yeti vm -- remove fix --retain`
  keeps a copy **inside the guest**, not on the host.

For a failed boot, inspect `instances/<id>/qemu.log` and `serial.log`
in the private host store. The defaults are `~/.local/share/yeti` on
Linux, `~/Library/Application Support/Yeti` on macOS and
`%LOCALAPPDATA%\Yeti` on Windows. To use another store, set `YETI_HOME`
to a private absolute directory outside the checkout before the first
`up`. Do not share the store or delete the disk to fix an error.
