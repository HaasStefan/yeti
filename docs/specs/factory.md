# FACT-01: Software factory

[Feature map](../feature-map.md) · Implemented · [#15](https://github.com/HaasStefan/yeti/issues/15)

The software factory builds and tests Yeti from the same inputs locally
and in GitHub Actions. The [runtime build and tests](https://github.com/HaasStefan/yeti/actions/runs/52116534939)
passed at `46c8008`. This run did not measure performance.
The first release targets NixOS on `x86_64-linux`. Do not use Docker.

## Inputs and checks

Use one root Nix flake as the build entry point. Commit `flake.lock` to
pin Nixpkgs, the source of the Rust tools and machine packages. Use the
root Cargo workspace for the runtime crates in `packages/` and the
`yeti-bench` runner in `benchmarks/`. Use relative paths in the root
`Cargo.toml`. Include both directories in the Nix build inputs.
Commit `Cargo.lock` to fix the Rust dependency versions. Build the
[guest observer](task-observation.md) from the separate workspace and
lock file in `packages/fspy/`.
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
   Run the [dashboard](task-insights.md) tests with pinned Node.js 22:
   `node --test packages/task/web/tests/task_02_dashboard.test.mjs`.
4. Build the whole workspace from the locked inputs. Install the
   command-line interface (CLI) and daemon in the Yeti package. Keep
   `yeti-bench` in a separate output.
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
| `nix build --no-update-lock-file -L .#yeti` | The workspace checks pass. `result/bin` contains `yeti`, `yetid`, `yeti-guest` and `yeti-task`. This does not start the service. |
| `nix build --no-update-lock-file -L .#checks.x86_64-linux.env_01_vm` | Both machines pass the storage checks. Only the extended machine has `hello`. |
| `nix build --no-update-lock-file -L .#checks.x86_64-linux.d_01_vm` | The four privileged Rust tests run as root. The CLI tests run as two regular users. The VM checks restart, removal and retained copies. |

The workspace test log lists the privileged tests as ignored. They need
real mounts. Look for `wt_02_overlay_privileged` in the `d_01_vm` log
to check their results.

## Task checks

Run these checks separately from `nix flake check`. The expected results
below are not a verification report.

| Command | Expected result |
| --- | --- |
| `nix build --no-update-lock-file -L .#task_06_schedule` | The release tests check [scheduler safety and optimality](task.md#schedule-verification) through four tasks. `result/verification.log` includes `task_06_exhaustive_four ... ok`. |
| `nix build --no-update-lock-file -L .#task_07_vm` | The KVM guest checks file observation, output replay across worktrees, failures, history and dashboard resource events. All [repository builds](task-fixtures.md) pass. |

The [Task workflow](https://github.com/HaasStefan/yeti/blob/main/.github/workflows/task.yml)
runs both jobs on each pull request, each push to `main` and each manual
run. To test another branch before opening a pull request, include
`[task-check]` in the message of the last commit you push. Without the
marker, that branch push skips both jobs. Tag pushes do not trigger the
workflow. A branch run does not replace the pull request checks.

## GitHub Actions and failures

The [factory workflow](https://github.com/HaasStefan/yeti/blob/main/.github/workflows/factory.yml)
runs the same checks on each pull request and each push to `main`.
The factory and benchmark jobs use `ubuntu-24.04` runners with
read-only repository access. Fail if the builder cannot use `/dev/kvm`.
Do not skip the test or use software emulation.

Record the commit, input revisions, command, tool versions and failed
step. Keep the VM and service logs. On failure, inspect the first failed
step. Restore the reviewed locks, correct the prerequisite or fix the
code. Run the full check again.

## Benchmark reports

The separate [benchmark workflow](https://github.com/HaasStefan/yeti/blob/main/.github/workflows/benchmarks.yml)
compares Git linked worktrees with Yeti. Pull requests run a small
smoke check. Each push to `main` and each manual run starts the full
[PERF-01 comparison](storage.md): three trials per method with 1, 2 and
16 live workspaces. The smoke check cannot replace a full run.

To run a comparison, use a clean Git checkout on a KVM builder.
Run `nix build --no-update-lock-file -L .#perf_01_smoke` for two records
or `nix build --no-update-lock-file -L .#perf_01_full` for 18. The Nix
driver starts a fresh VM with a new ext4 disk for each record. `yeti-bench`
checks the records and writes `result/summary.json`.

For each push to `main`, open the [Actions run](https://github.com/HaasStefan/yeti/actions/workflows/benchmarks.yml)
for that commit. Read the job summary. After validation, download
`perf-01-full-<commit>-<attempt>` for `records/` and `summary.json`.
Actions keeps the report for 30 days. If the comparison fails, check
the job log and the `perf-01-logs-*` artifact, when available.

## Release decision

For [#14](https://github.com/HaasStefan/yeti/issues/14), require a passing
run on the release commit. Use two unprivileged agents and the real
[CLI](cli.md) and [daemon](daemon.md). Verify shared [source](source.md),
isolated [edits](overlay.md) and private [Git state](git.md). Check busy
removal, restart, recovery, retention and cleanup.

Follow the public guide from a clean checkout through service startup
and a CLI request. Record the result and the machine extension steps.
Keep the full benchmark report for the release commit. Check that
`conditions.revision` matches that commit and `conditions.profile` is
`full`. Reject missing or invalid results. Do not require a speedup.

Report remaining research separately. Do not require
[eBPF observation](observation.md) or
[prebuilt outputs](cache.md).

Before release, review the feature map links to code and executable
tests by hand. Do not add a feature map check to continuous integration.
Follow the [review steps](https://github.com/HaasStefan/yeti/blob/main/CONTRIBUTING.md) before merge.
