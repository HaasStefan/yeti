# TASK-02: Run history and task graph

[Feature map](../feature-map.md) · Blocked · [#28](https://github.com/HaasStefan/yeti/issues/28)

This proposal is a priority for the first local [Yeti Task](task.md)
release. Do not start implementation until [Worktrees](https://github.com/HaasStefan/yeti/issues/14)
and [Containers](https://github.com/HaasStefan/yeti/issues/20) are complete.

## Local service

Run the Rust CLI server in the Linux guest. Forward host browser
requests through the native client. Bind both listeners to loopback
only. Restrict access to the current repository environment.

Store these records in SQLite:

- Run ID, checkout revision, requested tasks, times, outcome and a
  versioned snapshot of the resolved [graph](task.md#task-graph).
- Task ID, unique attempt ID, outcome, retry reason, logs, CPU time,
  peak memory and timed CPU and memory samples for each execution.
- Cache decisions, fingerprints and references to verified results.
  Explain each miss or bypass. For example, identify the changed path
  that invalidated a result. Keep output files separate from history.

Remove secrets before storage or display. Never log environment values.
Record structured events with sequence number, elapsed time and
applicable run, task and attempt IDs. A span marks the start and end
of a phase, such as cache replay.

Use the same snapshot and events for live, completed and interrupted
runs. Reconnect after the last received sequence number. Ignore
duplicates. After a crash, mark abandoned attempts and runs as
interrupted. Show the last sample, not an estimated end time.

Provide deterministic JSON for CLI queries and cache clearing. Page
runs, events and logs with stable cursors. Use only JSON under `.yeti/`
for settings. Publish versioned JSON Schemas for settings and the agent
API (requests, events and replies) from this repository. Reject invalid
fields and unknown versions before any change. Show how to correct them.

## Run dashboard

Filter by task, outcome and cache decision. Compare duration, resource
use and retries for the same task across runs. Keep task labels fixed.
Align spans and resource samples on one elapsed time axis. Overlapping
spans show concurrency, not CPU time. Select a span to see prerequisites,
cache decisions and logs.

Both mockups use hypothetical data. In run 42, `compile` retries after
a memory limit. `bundle` waits for `lint` and `compile`. Expect the run
to finish in 12 seconds.

![Run 42 waterfall with parallel compile and lint spans, a selected retry and aligned CPU and memory plots.](./task-waterfall.svg)

## Graph inspector

Select any task. Expand or collapse prerequisites (upstream) and
dependents (downstream) separately. One hop crosses one edge. Increase
depth to see more tasks. On collapse, keep shared nodes that another
open branch reaches.

- **From** follows edges to dependents. **To** follows edges back to
  prerequisites. With both, show all directed paths from **From** to
  **To** within the hop limit.
- Apply task, outcome and cache filters together to the result. Show
  active filters. Distinguish **No path within depth** from **No matching
  tasks**. Offer to increase depth or clear filters.
- Support search, zoom, pan and keyboard navigation. Link nodes to
  spans, attempts and logs. On return, restore selection, filters and
  position. For a cache hit, show replay instead of an attempt.

![Two paths from prepare to test in three hops. The selected path goes through compile. Both paths join at bundle.](./task-graph.svg)

Collapse `compile` downstream. Expect `bundle` to remain visible
through `lint`. Reverse **From** and **To**. Expect no path.

## Graph queries

Only the Rust CLI server traverses the graph. The browser renders
results without first downloading all dependencies. Send request ID,
run ID, snapshot version, selected task, direction, optional **From**
and **To**, hop count, filters and page limit.

Build forward and reverse adjacency indexes for each snapshot. They
list each task's immediate neighbors. Keep the snapshot and event
position fixed across pages. Process each hop in parallel on a bounded
pool of Rust threads. Visit each task once per direction. Keep all
matching edges. Bound queued work and memory. Reserve CPU for builds.

Return small pages or changes since the previous view. Sort nodes by ID
and edges by source and destination ID before pagination. Echo request
ID and version. Cancel obsolete queries by ID. Ignore stale replies.
If the snapshot is unavailable, request a reload.

## Clear local cache

Clear unused [cached results](task.md#local-cache) only. Protect entries
in use and shared files with remaining references. Preserve run history,
logs and [scheduling data](task.md#scheduling). Report skipped entries,
actual bytes reclaimed and failures. Allow a safe retry. Require a
separate explicit request to delete history. Never delete an active run.

## Acceptance checks

- Disconnect during a retry. Compare the reconnected view with replay.
  Restart after a crash. Check for missing or duplicate events and
  exposed secrets. Navigate both views with the keyboard.
- Clear during cache replay. Force one deletion to fail. Check the byte
  count, retry and verify that replay and history still work.
- Test a graph of 100,000 tasks with a chain of 10,000 and a layer
  20,000 tasks wide. Compare all pages with a serial traversal. Require
  identical nodes, edges and order across thread counts.
- Record hardware and worker limits. Measure cold and warm median (p50)
  and 95th percentile (p95) times from input to first page on screen.
  Include index creation in cold tests. Report payload bytes, peak memory,
  time to stop cancelled work and build time with and without queries.
  Proposed goals for 100 results, not measurements: warm p95 below
  100 ms, cancellation within 50 ms and less than 5% build slowdown.
