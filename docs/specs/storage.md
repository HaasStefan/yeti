# PERF-01: Storage comparison

[Feature map](../feature-map.md) · Research

How much disk space does each additional agent use? Git linked worktrees
already share objects. Compare them with Yeti, not with separate clones.

## Method

1. Start each run from the same clean [VM](environment.md) disk image.
   Fix the repository, commit, input files, toolchain, build command,
   filesystem options and dependency versions. Use the same source
   repository in both runs. Record its initial allocation.
2. Run 1, 2 and 16 concurrent workspaces per method. Use one linked Git
   worktree per agent with distinct branches at the same commit. For
   Yeti, include the [base](source.md), retained Git object store and
   all [private layers](overlay.md). Start without prebuilt outputs.
3. Measure after creation, a one-byte edit to a small file, a rewrite
   of a large file and a build in each workspace. Use identical edits
   and private build directories. Check the resulting files and builds.
   Record setup and cleanup time, peak allocation and remaining space
   after removal. Account for any retained copies and base collection.
4. Repeat each run three times. Publish the commands, inputs, raw counts,
   median and range. Report both total cost and cost per extra workspace.

## Accounting

Sync the disk at each step. Measure allocated bytes on the backing disk,
not apparent sizes in the merged paths. On ext4, sum `st_blocks` in
512-byte units. Count each device and inode pair once across all paths.
Do not walk overlay mounts as well as their backing directories.

Separate shared source, shared and private Git data, working files and
changes, dependencies, build outputs and service state. Count the original
repository once on each side. Show both the initial allocation and each
delta. Compare totals with filesystem free-space changes. Report unexplained
metadata or open-file costs separately. Explain regressions as well as
savings. There is no savings target.
