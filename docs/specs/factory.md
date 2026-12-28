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
   Run all [Task dashboard](task-insights.md) tests with pinned Node.js 22:
   `node --test packages/task/web/tests/*.test.mjs`.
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
| `nix build --no-update-lock-file -L .#yeti` | The workspace checks pass. `result/bin` contains `yeti`, `yetid`, `yeti-guest`, `yeti-task` and `yeti-ci`. This does not start the service. |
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

## CI-01: Distributed guest checks

[Yeti CI](ci.md) · [#18](https://github.com/HaasStefan/yeti/issues/18) · Implemented

The [CI KVM job](https://github.com/HaasStefan/yeti/actions/runs/52174691192/job/161337782378)
passed all seven checks on this branch at
[`56c5645`](https://github.com/HaasStefan/yeti/commit/56c56456d944cec46ee84b2f67635bca8612dd58).
These covered guest identity, placement, authorization, worker loss,
cancellation, transfers and remote cache synchronization. The
[guest results](ci.md#guest-results) compare one guest with three
on a synthetic receipt build. They do not verify a production deployment.

Run `nix build --no-update-lock-file --no-link -L .#ci_01_vm` on the
[KVM builder](#inputs-and-checks). This check is separate from the
local Task checks. Use the same kernel, tools, observer and committed
source on each guest. Derive the shared image identity from the pinned
kernel, system tool path and observer, not the host name. Keep the
Task guest marker and probe checks.

Compare a cold local run with one orchestrator and two peers on an
isolated test network. Use short-lived certificates for mutual Transport
Layer Security (TLS). Generate keys inside the disposable guests. Keep
keys out of the checkout, Nix store, logs and task views. Run the
commands as the guest agent. Keep task network access disabled.

Require matching output, verified dependencies and real observations.
Check lease loss, cancellation and remote cache reuse. Report elapsed
time, the longest measured dependency chain and VM minutes including
idle time. Do not require a speedup. See the
[acceptance checks](ci.md#acceptance-checks) for expected results.

The [CI-01 workflow](https://github.com/HaasStefan/yeti/blob/main/.github/workflows/ci-01.yml)
runs on pull requests, pushes to `main` and manual starts. For an
earlier branch check, include `[ci-check]` in the last pushed commit
message. Tag pushes do not start this check. A local Task run does
not verify distributed execution.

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

## FACT-02: Repository checks

[Feature map](../feature-map.md) · Verified · [#45](https://github.com/HaasStefan/yeti/issues/45)

Run [Yeti Task](../task.md) on Yeti itself in the `task_07_vm` job.
Use the checkout for the pull request or push to `main`. Reject a
missing flake revision or one that differs from `git rev-parse HEAD`.
Log the checkout revision and task IDs. The guest creates a separate
commit from the flake source. Build Yeti and the file observer with Nix
first. Keep the Cargo build, KVM setup and FACT-01 checks outside the graph.
Do not require an earlier Yeti binary, remote cache or distributed workers.

Use the [settings schema](/schemas/task-v1.schema.json) and
[graph schema](/schemas/task-graph-v1.schema.json) for project `yeti`.
Run at most two commands at once in the four-CPU guest. Use the pinned
tools without network access. Select `cargo` and `rustfmt` in this repository's
[container settings](/schemas/container-v1.schema.json). Build a
[matching guest image](../containers.md#add-guest-tools) for contributors.
Keep the default image for other projects unchanged.

Resolve the graph with `cargo metadata --no-deps --offline --locked --format-version=1`.
Use the main workspace, including [Yeti CI](ci.md). Do not build the
packages or fetch their dependencies. If Cargo fails, stop and check
the tool installation and manifests. Use relative target paths so that
both worktrees produce the same commands. The checks are independent.

| Task | Kind | Check |
| --- | --- | --- |
| `rust:fmt:<package>` | `lint` | Run `rustfmt --check` once per package with library or binary targets. Use the package edition and those target roots. Exclude build scripts, integration tests and the separate observer workspace. |
| `dashboard:test` | `test` | Run `node --experimental-default-type=module --test --experimental-test-isolation=none 'packages/task/web/tests/*.test.mjs'` with Node.js 22. |

Run `nix build --no-update-lock-file --no-link -L .#task_07_vm` on the
[KVM builder](#inputs-and-checks). In `fact_02_yeti_self_test`, require
these results from `yeti task run` with [file observation](task-observation.md):

1. Check the task IDs and packages against Cargo metadata. Run every
   command in a fresh Yeti worktree with an empty project cache. All must pass.
2. In a second worktree at the same commit, require a local cache hit for every task.
3. Make a correctly formatted change to `packages/task/src/lib.rs` in the
   second worktree. Only `rust:fmt:yeti-task` must run again. It must pass.
4. Introduce a formatting error in that file. Require a failed run and
   a formatting difference for that file. Keep the first worktree and
   base unchanged.

Fail the job if any result differs. Check the task log and observer
errors. Fix the source or guest setup and repeat the VM check.

### Repository check results

The [independent Task KVM job](https://github.com/HaasStefan/yeti/actions/runs/52174691230/job/161337783112)
passed `fact_02_yeti_self_test` at
[`56c5645`](https://github.com/HaasStefan/yeti/commit/56c56456d944cec46ee84b2f67635bca8612dd58).
The guest committed the flake source as a separate snapshot, `de108ee`.

All 10 tasks passed with an empty cache: nine Rust package checks and
`dashboard:test`. The second worktree had 10 cache hits. A valid edit
to `packages/task/src/lib.rs` reran only `rust:fmt:yeti-task`. It passed.
The other nine tasks hit the cache. A formatting error in the same file
made `rust:fmt:yeti-task` report the file and exit with code 1. The first
worktree, source repository and shared base stayed unchanged.
