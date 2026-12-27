# FACT-01: Software factory

[Feature map](../feature-map.md) · In progress · [#15](https://github.com/HaasStefan/yeti/issues/15)

The software factory builds and tests Yeti from the same inputs locally
and in GitHub Actions. These are acceptance criteria, not test results.
The first release targets NixOS on `x86_64-linux`. Do not use Docker.

## Inputs and checks

Use one root Nix flake as the build entry point. Commit `flake.lock` to
pin Nixpkgs, the source of the Rust tools and machine packages. Use one
Cargo workspace. Keep the Rust crates in `packages/cli`, `packages/daemon`,
`packages/protocol` and `packages/worktree`. Use relative paths in the
root `Cargo.toml`. Include `packages/` in the Nix build inputs.
Commit `Cargo.lock` to fix the Rust dependency versions.
Reject missing or stale locks. Change pins only in a reviewed update.

Use an `x86_64-linux` host with hardware virtualization. Install Git and
Nix with the `nix-command` and `flakes` features enabled. Give the Nix
builder read and write access to `/dev/kvm`. The builder must advertise
the `kvm` and `nixos-test` system features. Use the default Nix binary
cache. No separate Rust installation is necessary.

From the root of a clean checkout, run:

```sh
git rev-parse HEAD
nix --version
nix flake metadata --no-update-lock-file
nix flake check --no-update-lock-file -L
```

Expect the commit, the Nix version, the locked input and the build log.
Expect exit status zero only if all of these checks pass:

1. Check Rust formatting with `cargo fmt --all -- --check`.
2. Run `cargo clippy --locked --workspace --all-targets -- -D warnings`.
   Treat each warning as an error.
3. Run `cargo test --locked --workspace` for unit and integration tests.
4. Build the whole workspace from the locked inputs. Install the
   command-line interface (CLI) and daemon in the Yeti package.
5. Boot the [ENV-01 virtual machines](environment.md) (VMs) with Linux
   Kernel-based Virtual Machine (KVM). Use the packaged CLI. Verify that
   only the extended machine has the extra tool.
6. Start the packaged daemon on a separate VM. Run the privileged
   [OverlayFS](overlay.md) tests and the two-agent service tests.
   Keep the privileged test executable out of the user package.

## Run one check

Use these commands from the same checkout. To repeat a cached build,
add `--rebuild` to the command.

| Command | Expected result |
| --- | --- |
| `nix build --no-update-lock-file -L .#yeti` | The workspace checks pass. `result/bin` contains `yeti` and `yetid`. This does not start the service. |
| `nix build --no-update-lock-file -L .#checks.x86_64-linux.env_01_vm` | Both machines pass the storage checks. Only the extended machine has `hello`. |
| `nix build --no-update-lock-file -L .#checks.x86_64-linux.d_01_vm` | The four privileged Rust tests run as root. The CLI tests run as two regular users. The VM checks restart, removal and retained copies. |

The workspace test log lists the privileged tests as ignored. They need
real mounts. Look for `wt_02_overlay_privileged` in the `d_01_vm` log
to check their results.

## GitHub Actions and failures

Run the same checks on each pull request and each push to `main`.
Give pull requests read-only repository access. Require a Linux runner
with KVM access for the VM test. Fail if the builder cannot use
`/dev/kvm`. Do not skip the test or use software emulation.

Record the commit, input revisions, command, tool versions and failed
step. Keep the VM and service logs. On failure, inspect the first failed
step. Restore the reviewed locks, correct the prerequisite or fix the
code. Run the full check again.

## Release decision

For [#14](https://github.com/HaasStefan/yeti/issues/14), require a passing
run on the release commit. Use two unprivileged agents and the real
[CLI](cli.md) and [daemon](daemon.md). Verify shared [source](source.md),
isolated [edits](overlay.md) and private [Git state](git.md). Check busy
removal, restart, recovery, retention and cleanup.

Follow the public guide from a clean checkout through service startup
and a CLI request. Record the result and the machine extension steps.
After service integration, run the full [large repository benchmark](storage.md)
automatically on `main`. Compare Git with Yeti. Require the report for
the release commit before release. Do not require the full run on every
pull request. The service VM does not run the benchmark.

Report remaining research separately. Do not require
[eBPF observation](observation.md) or
[prebuilt outputs](cache.md).

Before release, review the feature map links to code and executable
tests by hand. Do not add a feature map check to continuous integration.
Follow the [review steps](https://github.com/HaasStefan/yeti/blob/main/CONTRIBUTING.md) before merge.
