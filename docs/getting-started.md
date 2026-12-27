# Getting started on NixOS

Build Yeti from source. Make a commit in one worktree and check that
the other still has the original file.

## Check the source

Use `x86_64-linux` with Git and Nix. Enable `nix-command` and `flakes`.
Start with a clean checkout:

```sh
git clone https://github.com/HaasStefan/yeti.git
cd yeti
git rev-parse HEAD
nix --version
nix flake metadata --no-update-lock-file
nix build --no-update-lock-file -L .#yeti
```

Keep the commit ID for your host configuration. Expect the Rust client
`result/bin/yeti` and service `result/bin/yetid`. Building does not start
the service.

To test the service without changing your host, run the full checks.
The Nix builder needs read and write access to `/dev/kvm` and the
`kvm` and `nixos-test` features.

```sh
nix flake check --no-update-lock-file -L
```

Expect the [build and virtual machine checks](./specs/factory.md) to
exit with status 0. The test machines use their own disposable disks.

## Set up a test host

Use a NixOS host with Linux 6.8 or later, OverlayFS and util-linux with
`X-mount.idmap` support. This example uses a host named `lab` and an
existing regular user named `alice`.

Yeti needs a separate, writable ext4 filesystem at `/var/lib/yeti`.
Use an empty filesystem reserved for Yeti, with a root-owned top directory.
If you do not have one, stop at the virtual machine checks. The service
module does not format disks. Never import `env_01_machine` on a host.

Create a local repository at a new path. Root must own the repository
and its parent directories. No other user may write to them.

```sh
id -u alice
sudo sh -eu <<'SH'
mkdir -p /var/lib/repos
mkdir -m 0700 /var/lib/repos/demo
cd /var/lib/repos/demo
git init -b main
echo original > data
git add data
git -c user.name=Operator -c user.email=operator@example.org commit -m base
SH
```

Note Alice's numeric user ID (UID). The repository now has one commit
on `main`. Access to a repository includes its history.

In your **host** `flake.nix`, add this input. Replace `REV` with the
full Yeti commit ID you checked.

```nix
inputs.yeti.url = "github:HaasStefan/yeti/REV";
```

Add `yeti` to the `outputs` arguments: `{ self, nixpkgs, yeti, ... }:`.
Append these two entries to the `modules` list in `nixosConfigurations.lab`:

```nix
yeti.nixosModules.default
({ pkgs, ... }: {
  fileSystems."/var/lib/yeti" = {
    device = "/dev/disk/by-label/YETI";
    fsType = "ext4";
    options = [ "nodev" "nosuid" ];
  };
  users.users.alice = {
    extraGroups = [ "yeti" ];
    packages = [ pkgs.jq ];
  };
  services.yeti = {
    enable = true;
    repositories.demo = {
      path = "/var/lib/repos/demo";
      uids = [ 1001 ];
    };
  };
})
```

Replace `YETI` with the label of the reserved filesystem and `1001`
with Alice's UID. The `yeti` group lets Alice contact the service.
The UID grants access to `demo`. The `packages` line adds `jq` for
Alice to read paths from JSON replies.

From the host flake directory, lock the new input and apply the configuration:

```sh
nix flake lock
sudo nixos-rebuild switch --flake .#lab --no-update-lock-file
systemctl is-active yetid.service
findmnt --mountpoint /var/lib/yeti -o FSTYPE,OPTIONS,PROPAGATION
```

The module installs Git and Yeti and starts `yetid.service` as root.
Expect `active` and an `ext4` mount with `rw`, `nodev`, `nosuid` and
`shared` propagation. This lets systemd services see when the host
unmounts a workspace.

If startup fails, check `sudo journalctl -b -u yetid.service` for a
mount, repository permission or OverlayFS error. After you fix the cause,
run `sudo systemctl start yetid.service` and check again.

## Make a private commit

Log out and log back in as Alice to pick up the new group.
Run the remaining commands without `sudo`.

```sh
yeti create demo main fix
yeti create demo main check
yeti list
yeti inspect fix
```

Each command prints one JSON reply. On success, `ok` is `true`.
`list` shows both workspaces at the same commit. `inspect` shows one.
When `data.state` is `ready`, open the directory in `data.path`.

```sh
(
  set -e
  fix=$(yeti inspect fix | jq -er '.data.path')
  check=$(yeti inspect check | jq -er '.data.path')
  cd "$fix"
  git status -sb
  echo changed > data
  git add data
  git -c user.name=Alice -c user.email=alice@example.org commit -m edit
  git -C "$check" --no-pager log -1 --oneline
  cat "$check/data"
)
```

Both worktrees have a branch named `work`. The new commit, `edit`,
belongs to `fix` alone. In `check`, expect `base` and `original`.
The `main` branch in `demo` does not move.

## Keep your work and remove the workspaces

Close any files and leave both directories. The parentheses above
return you to your starting directory.

```sh
yeti remove check
yeti remove fix --retain
yeti list
```

For the unchanged `check`, `data.retained_path` is `null`. For `fix`,
it points to an independent copy with your files and Git history.
Open that directory to continue working. Neither workspace should
appear in `list`. If you lost the reply, run `ls "/var/lib/yeti/saved/$(id -u)"`
and look for a directory that starts with `fix-`.

Even a clean `git status` can hide a private commit. Without `--retain`,
Yeti refuses to remove changed work with `needs_retention` (exit 6).

If you get `busy` (exit 5), run `yeti inspect fix`. In `recovery`,
look at `data.failed_step` instead of a path. Check other shells,
editors and processes that still hold a file or a private mount.
Close them, then retry the same removal. Keep `--retain` on every retry.
Do not force an unmount or delete Yeti's files by hand.
See [commands and exit codes](./specs/cli.md) for other errors.

To retire the test host, remove all workspaces before you disable the
service. Copy any saved work you need off the Yeti filesystem first.
