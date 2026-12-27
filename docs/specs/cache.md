# CACHE-01: Prebuilt outputs

[Feature map](../feature-map.md) · Research

Can agents reuse prebuilt files without changing a build result? This
experiment is separate from the [committed source](source.md) contract.
It does not add a build engine or remote cache.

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
