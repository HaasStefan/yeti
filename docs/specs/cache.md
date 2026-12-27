# CACHE-01: Prebuilt outputs

[Feature map](../feature-map.md) · Tested experiment · [#10](https://github.com/HaasStefan/yeti/issues/10)

Can agents reuse prebuilt files without changing a build result? This
experiment is separate from the [committed source](source.md) contract.
It does not add a build engine or remote cache.

## Measured results

Both agents reused the executable without changing its SHA-256 digest
or its output, `PERF-01:0`. The [single VM trial](https://github.com/HaasStefan/yeti/actions/runs/52138726357)
passed for branch commit [a3aa495](https://github.com/HaasStefan/yeti/commit/a3aa495f8fbe7f01ca7c378218752584616c1c25).
The [JSON artifact](https://github.com/HaasStefan/yeti/actions/runs/52138726357/artifacts/17988255549)
uses the pull request merge commit `3c2732e`. The VM ran Linux 6.18.70
on x86-64 with Rust 1.99.1 and Git 2.56.1.

Preparing the first set took **979.12 ms**: 266.38 ms to identify the
inputs, 687.68 ms to compile the cold control and 25.06 ms to copy and
seal its output. With the set ready, identification, validation and
mounting took 100.57 ms for Alice and 101.07 ms for Bob. The measured
steps through both mounts totaled 1,180.76 ms. Later clean builds for
the original inputs took only 156.37 to 165.38 ms in the same VM.
The first compilation alone is not a baseline for repeated builds.

The sealed set used 520 KiB. Each private view added 16 KiB, for
552 KiB combined. This excludes the separate 512 KiB cold control.
Changing one byte copied all 519,328 bytes into Alice's upper directory
in 33.75 ms. Her private allocation rose to 524 KiB. The combined
allocation reached 1,060 KiB. Her rebuild took 165.07 ms and restored
the original digest and output. Bob's view and the sealed set did not
change.

All five candidates failed validation. Each fresh build matched its
independent clean control in digest, program output and allocated bytes.
Only the source edit changed the program output, to `PERF-01:1`.

| Reason for rejection | Reject (ms) | Fresh build (ms) | Clean control (ms) |
| --- | ---: | ---: | ---: |
| Uncommitted input edit | 90.84 | 162.38 | 163.11 |
| Optimization level 2 instead of 0 | 85.45 | 206.07 | 172.38 |
| Clang instead of GCC as linker driver | 113.59 | 434.73 | 184.40 |
| Damaged executable | 102.70 | 165.38 | 157.22 |
| Missing source tree in manifest | 89.88 | 157.00 | 156.37 |

## Experiment

Use the [storage comparison](storage.md) workload as the control. Pin the
source commit, dependency revisions, toolchain, target, build flags and
configuration. Record these inputs and the file digests in a manifest.
Do not use a set if any required input is unknown.

1. **Cold build:** Build from source in a clean private output directory.
   Record the results and test outcomes. Seal a separate copy of the
   outputs. Do not add files to the source base.
2. **Reuse:** Check the manifest and digests before use. Give two agents
   separate writable views of the same read-only outputs. Change one
   output and rebuild. Check that the sealed set and the other view
   do not change.
3. **Invalidation:** Change one input at a time. Include an uncommitted
   source edit, a toolchain change and a flag change. Corrupt one file
   in a disposable copy. Reject stale or damaged sets. Build in a fresh
   output directory and compare with a cold build for those same inputs.

For each run, measure elapsed time, allocated blocks, bytes copied up and
the cost of preparing and keeping the set. Compare output digests and
test results with the matching control. If results differ, do not approve
reuse. Publish the evidence and a decision on whether to continue.

## Controlled trial

Use the [PERF-01 smoke fixture](storage.md#automatic-release-check) in
one disposable [ENV-01 machine](environment.md). Use the 35-file commit
`b3ff2338c524c2e379bb35527bf294fcda806599`. Build its small `main.rs`
program, not the generated modules. Keep the committed tree read-only.
Use a separate source copy for edits and separate directories for outputs.
There are no external Rust dependencies in the fixture.

Record the source commit and current Git tree, the locked Nixpkgs
revision, the Rust compiler and linker, the target, the optimization
level and the build configuration. Compare the whole manifest with
the trusted cold record. Reject a missing field, a different input or
a different executable, even if the candidate gives a new digest for it.
Check the SHA-256 digest before execution.

1. Build and run a clean control. Copy the executable to a separate
   set. Bind mount the set read-only. Check the set before each use.
2. Mount two private OverlayFS views for Alice and Bob. Run both copies.
   Change one byte of Alice's executable without truncation. Check the
   physical copy in her upper directory. Rebuild in her view. Verify
   Bob's executable and the sealed set before and after the rebuild.
3. Test an uncommitted input edit, a different optimization level and
   a different linker toolchain separately. Test damage and a missing
   manifest field on disposable copies. For each rejection, build in
   an empty directory. Compare its digest and program output with a
   second clean build for those inputs. Do not execute a rejected file.

Measure elapsed time through the filesystem flush. Measure allocated
bytes on the physical output directories, including the manifest,
upper and work directories. Do not count the merged views. Report
the logical size of the copied file separately. Keep source generation
and result checks outside build times. This is one trial, not a
throughput estimate or a release check.

## Checks

The [Rust trial](https://github.com/HaasStefan/yeti/blob/main/experiments/cache/src/cache_01.rs)
uses an isolated Cargo lock. It imports the PERF-01 fixture. The
[manifest check](https://github.com/HaasStefan/yeti/blob/main/experiments/cache/src/cache_01_manifest.rs)
requires the exact bytes from the trusted record. It does not establish
trust in an external publisher.

Run this local check from the repository root:

```sh
cargo test --locked --manifest-path experiments/cache/Cargo.toml --test cache_01
```

Expect `cache_01_requires_complete_manifest_and_cold_digest` to build
and run the fixture. It rejects missing inputs and a replaced file,
including a file with a matching replacement manifest.

The [VM trial](https://github.com/HaasStefan/yeti/blob/main/nix/cache_01.nix)
is a separate `x86_64-linux` package. It is not part of the factory
checks. Use a fresh [Linux KVM runner](factory.md#inputs-and-checks)
for each measurement, including repeats at the same commit. Run:

```sh
nix build --no-update-lock-file -L .#cache_01
```

Expect `cache_01_source_control` and `cache_01_reuse_and_invalidation`
in the [VM driver](https://github.com/HaasStefan/yeti/blob/main/nix/cache_01_vm.py)
log. Look for the `CACHE-01` line or read `result/cache-01.json`.
Check that each measurement has a different VM `boot_id`. A cached
result is not a new trial. Nix rebuild mode compares output bytes
instead of replacing the report. Timing values change between runs.

The [CACHE-01 workflow](https://github.com/HaasStefan/yeti/actions/workflows/cache-experiment.yml)
runs on pull requests and pushes to `main` that change `experiments/cache/`,
`nix/cache_01*` or the workflow itself. For other changes, start it
manually. Download `cache-01-<commit>-<attempt>` within 30 days.
Expect `cache-01.json` with the same Nixpkgs revision as `flake.lock`.

Compare `cold.ns` with each `reuse` time. Reuse includes identification,
validation and mounting. The cold time covers compilation. The trial
records initial identification and preparation separately. Each `ns`
value includes a `sync -f` flush. Each `allocated_bytes` value is a
snapshot for that directory, not an increase since the previous step.
Count `prepare.allocated_bytes` once for both views. Compare each
`rejected` entry's `fresh` and `control` results for the same inputs.

## Decision

Keep reuse experimental. Do not enable it in Yeti. Reuse took less time
than a clean build once the set existed. One trial of a small program
does not show that the savings cover setup and copy-up for real projects.
Before reconsidering, repeat the comparison on fresh VMs with projects
that have dependencies. Include setup, edits and rejected sets in the
total cost.
