<script setup>
import Perf02Charts from '../.vitepress/theme/Perf02Charts.vue'
</script>

# PERF-01: Large repository benchmarks

[Feature map](../feature-map.md) · Implemented · [#11](https://github.com/HaasStefan/yeti/issues/11)

## Measured disk use

In this test of [Yeti `cab4d2f`](https://github.com/HaasStefan/yeti/commit/cab4d2fd15c0beab97bbaa7c7e9d056ae2b49c64),
Yeti used more disk space than Git for one workspace and less for two.
After the build, 16 workspaces needed 87.8% less additional space with Yeti.
Yeti took longer to create one or two workspaces, but less time to create 16.

The disk chart and table show the extra space allocated above the original
repository in mebibytes (MiB). Each value is the median of three trials.
The time chart shows seconds for all workspaces, including disk flushes.
Each workspace changed one byte, rewrote its own 8 MiB binary and
built a small Rust program. The
repository had 50,003 synthetic tracked files. The build did not
compile the 50,000 generated modules.

<Perf02Charts />

| Workspaces | Method | After creation | After rewrite | After build |
| ---: | --- | ---: | ---: | ---: |
| 1 | Git worktrees | 209.1 | 209.1 | 209.6 |
| 1 | Yeti | 214.0 | 222.0 | 222.5 |
| 2 | Git worktrees | 418.3 | 418.3 | 419.3 |
| 2 | Yeti | 217.9 | 233.9 | 234.9 |
| 16 | Git worktrees | 3,346.3 | 3,346.3 | 3,354.3 |
| 16 | Yeti | 272.6 | 400.6 | 408.6 |

Yeti imported the base and Git objects once. Each rewrite added a
private copy of the binary. At 16 workspaces, median creation time
was 35.56 seconds for Yeti and 59.81 for Git. Median build time was
3.93 seconds for Yeti and 3.56 for Git. These times include disk flushes.
See the [full run and ranges](https://github.com/HaasStefan/yeti/actions/runs/52117766201).

## Automatic release check

Run the full comparison in GitHub Actions
on each push to `main` and on manual dispatch. Require the report for
the release commit. Run the smaller smoke check on pull requests.
It cannot replace the release check.
Use the same locked [NixOS VM](environment.md) and a new disposable
ext4 disk for each method, workspace count and trial. Keep one disk
at a time per runner. Do not use Docker or a network repository.

| Profile | Generated Rust modules | Binary bytes | Live workspaces | Trials per method and count |
| --- | ---: | ---: | --- | ---: |
| Full | 50,000 | 8,388,608 | 1, 2, 16 | 3 |
| Smoke | 32 | 65,536 | 2 | 1 |

1. Generate the modules, a one-byte input, a binary file and a small
   Rust program. Make one clean Git commit with fixed identity and time.
   Expect 50,003 tracked files at
   `d597c526a82ae8043446a134f1e2877ce1a8e079` for the full check.
   Expect 35 at `b3ff2338c524c2e379bb35527bf294fcda806599` for smoke.
   Measure the original repository before either method starts.
2. Use one unprivileged benchmark user. Create the workspaces in order
   and keep all of them live. This measures capacity, not parallel request
   throughput. Use `git worktree add -b NAME PATH COMMIT` with distinct
   branches or [CLI](cli.md) `yeti create bench COMMIT NAME` with the
   same full commit ID. Include service startup and the first import,
   not just reuse.
3. In each workspace, change the input byte, then rewrite the entire
   binary. Use a different value per workspace and the same values for
   both methods. Run `rustc main.rs -o out/bench` in each workspace.
   Use no external dependencies or prebuilt outputs. Check the bytes
   after each step, execute the programs and verify their output. Check
   that the source and shared [base](source.md) stay unchanged.
4. Time cleanup separately. Undo only the measured changes, then use
   `git worktree remove` and `git branch -d` or `yeti remove`. Do not
   force removal or silently switch to a retained copy. Fail on unexpected
   retention. Leave all remaining service data in the measurement.
   Discard the VM after the trial. On failure, keep the logs and repeat
   on a fresh disk. Do not retry removal on the same disk.

## Automatic runs

Use the Linux KVM builder from the [factory](factory.md). In a clean
Git checkout, run one of these commands:

```sh
nix build --no-update-lock-file -L .#perf_01_smoke
nix build --no-update-lock-file -L .#perf_01_full
```

Expect two or 18 raw files in `result/records/` and a validated
`result/summary.json`. The full check can run on a branch before merge.
The flake exposes these packages only when it has a clean Git revision.
The revision is a build input. A different commit must not reuse the
report. Use a fresh builder for a new measurement at the same revision.

Build the VM driver once. Invoke it separately for each record. The
driver starts a new VM with a blank disk, checks the disk identity,
formats it and runs the command below. Allow 20 minutes per measurement
and 25 minutes for the whole VM test. Wait for that VM to exit before
starting the next. On failure, inspect the workflow log and the service
journal. Publish the records and summary only after validation. Match
the report revision against the release commit, not just the branch.
In GitHub Actions, open **Large repository benchmarks**. The job
summary compares Git and Yeti at each count. Download the `perf-01`
artifact for the raw records and JSON summary. Keep a copy with the
release evidence before the artifact expires after 30 days.

## VM commands

Install `yeti-bench`, Git, Rust with a linker, GNU coreutils, util-linux
and the Yeti packages in one VM image. Create the user `bench` in the
`yeti` group. Set the file creation mask to `0022`. Use the same image
for all trials. Keep [the service](daemon.md) `yetid.service` stopped
at boot. Register `/var/lib/yeti/benchmark/repo` as `bench` for this
user. Before startup, the runner transfers the generated repository
to root for the Yeti trial.
It checks that root owns `.git/objects` and each parent up to `/`.
Root must also own `.git/config`. Deny group and other users write
access to these directories and the configuration file.
Only the Git trial needs write access to the original Git directory.

Mount the new `virtio-yeti-data` disk at `/var/lib/yeti` as a dedicated
ext4 filesystem with `rw,nodev,nosuid`. Require a shared mount with no
master. This lets systemd copies receive mount and unmount events from
the VM host namespace. Do not share the disk between VMs. Keep the
backing directories under root control. Allow traversal of the mount
by `bench`. For the full run, plan
for 6 GiB and at least 1,000,000 inodes. An inode identifies a file on
the disk. The default inode count can be too low for 16 checkouts.
Leave the disk empty except for `lost+found`. Only in the disposable VM,
create `/run/perf-01` as a regular file owned by root with mode `0644`.
Write `disposable PERF-01` and one line feed. The runner rejects a used
disk. It never formats or clears one.

For example, set `REVISION` to the full Yeti release commit ID. Run
this command as VM root in the first Git trial:

```sh
yeti-bench run full git 16 1 "$REVISION"
```

Expect one JSON record on standard output. The runner uses `runuser`
for the fixture, Git, [CLI](cli.md), edits and builds. Save the record
outside the data disk. Start a fresh VM for each combination of `git`
or `yeti`, count and trial. Collect all 18 records in `records/`.
Run this command outside the VMs:

```sh
yeti-bench summary full "$REVISION" records/*.json
```

Expect six summary groups. For smoke use `smoke` in both commands,
count `2` and trial `1`. Expect two records and two summary groups.
Do not combine profiles. Run `cargo test --locked -p yeti-bench`
for the local checks. Expect `perf_01_linked_worktrees` to compile and
execute the fixture in two Git worktrees. It does not measure Yeti.
Use `cargo test --locked -p yeti-bench -- --include-ignored` to check
the full source generation too. The `yeti-bench` binary has a separate
Nix output. The normal package installs only `yeti` and `yetid`.

## Accounting

Use VM root for disk measurements, not for agent operations.
Git can return before Linux writes the checkout to disk. To compare
both methods at the same point, call `syncfs` on the data filesystem
immediately after each workspace operation. This flush waits for pending
writes. Flush after fixture generation, the ownership transfer and
service startup too. Stop if a flush fails.

For each stage, sum the operation times in `operation_ns` and the flush
times in `flush_ns`. Add these two values **for each trial** to get
`total_ns`. Compare the median and range of these totals, not the sum
of separate medians. Keep verification and disk scans outside both
timers. After verification, sync again before counting blocks.

On ext4, sum `st_blocks` in 512-byte units. Count each device and inode
pair once on the data mount. Count the sealed object store before its
hard links in `views`. Count `benchmark` separately from service data.
Do not follow links or count the [merged views](overlay.md) or their
lower bind mounts.

Separate the original source and Git data, shared base and object store,
private Git state, workspace files and changes, build outputs, dependencies
(zero), retained copies and other service state. Compare each change from
the initial allocation with filesystem use. Report the difference
separately. It can include filesystem metadata and open files. Report
the largest sampled total, not a claim about transient peaks.

The build compiles the small program, not all modules.
`bytes.workspaces` breaks the working files, private Git state and
outputs down by name. Do not add these bytes to the totals again.
`geometry` gives the filesystem block size and inode count.
Use `delta_bytes` for the change since generation and `cleanup.delta_bytes`
for the residual. For each larger count, divide the difference between
median changes by the number of additional workspaces. Report this
as `marginal_bytes`.

Publish the commands, environment, fixture dimensions, raw JSON records
and summary. Report elapsed times and allocated bytes with the median,
minimum and maximum. Include the residual after cleanup and the marginal
cost per additional workspace. Reject missing, duplicate or incompatible
records. Fail on lost data or failed operations, not a performance
threshold. Explain both savings and regressions, including import costs,
copy-up, private Git data, outputs and uncollected bases.

## PERF-02: Benchmark charts

[Feature map](../feature-map.md) · Verified · [#34](https://github.com/HaasStefan/yeti/issues/34)

Use only the [full run for `cab4d2f`](https://github.com/HaasStefan/yeti/actions/runs/52117766201)
for the [measured results](#measured-disk-use). Compare Git and Yeti at
1, 2 and 16 workspaces. Use the median `delta_bytes` for disk allocation
and the median `total_ns` for elapsed time. Start both scales at zero.
Keep each scale fixed across methods, counts and stages.

### Chart checks

1. Build the site. Without JavaScript, expect disk use after the build
   and creation time. Check the values against the table and run summary.
2. Use the keyboard to select creation, rewrite and build for disk use,
   then create, build and cleanup for time. Check each value to one
   decimal place in MiB or two decimal places in seconds.
3. Check both themes on a phone and a desktop. Expect visible focus,
   distinct bar patterns and readable labels without hover or scrolling
   sideways.
