# FACT-01: Software factory

[Feature map](../feature-map.md) · In progress · [#15](https://github.com/HaasStefan/yeti/issues/15)

The software factory builds and tests Yeti from the same inputs locally
and in GitHub Actions. This is a proposed contract, not a test result.
The first release targets NixOS on `x86_64-linux`. Do not use Docker.

## Inputs and checks

Use one root Nix flake as the build entry point. Commit `flake.lock` to
pin Nixpkgs, the source of the Rust tools and machine packages. Use one
Cargo workspace. Commit `Cargo.lock` to fix the Rust dependency versions.
Reject missing or stale locks. Change pins only in a reviewed update.

**Proposed local check:** From a clean checkout, run
`nix flake check --no-update-lock-file -L` with Nix flakes enabled.
Expect exit status zero only if all of these checks pass:

1. Check Rust formatting with `cargo fmt --all -- --check`.
2. Run `cargo clippy --locked --workspace --all-targets -- -D warnings`.
   Treat each warning as an error.
3. Run `cargo test --locked --workspace` for unit and integration tests.
4. Build each available package from the locked inputs. Do not add
   placeholder crates. The release requires the worktree library,
   command-line interface (CLI) and daemon.
5. Boot the [ENV-01 virtual machine](environment.md) (VM) with the packaged
   CLI and daemon. Use Linux Kernel-based Virtual Machine (KVM). Run the
   machine checks as specified. Repeat with a user module that adds
   one package. Verify that only the extended machine has the extra tool.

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
Report the [storage comparison](storage.md) and remaining research
separately. Do not require [eBPF observation](observation.md) or
[prebuilt outputs](cache.md).

Before release, review the feature map links to code and executable
tests by hand. Do not add a feature map check to continuous integration.
Follow the [review steps](../../CONTRIBUTING.md) before merge.
