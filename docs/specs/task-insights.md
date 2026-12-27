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

![Run 42 waterfall filtered to five web tasks tagged ci. The selected compile retry overlaps lint. CPU and memory share the time axis.](./task-waterfall.svg)

## Filters and colors

Share the filter and **Color by** setting between views. Use the run's
[graph metadata](task.md#graph-metadata), not the current checkout.
Color bars and node accents by task name by default. Offer package,
kind, tag, a custom label, task outcome and cache decision in both
controls. Select tasks by stable ID, not name or color.

Suggested filter syntax: select a value in the details to add
`field:value`. Require all terms. In run 42, `package:web tag:ci`
matches all five tasks. Add `kind:build` to keep `compile` and `bundle`.
Add `labels.owner:ui` to keep only `compile`. Match each tag separately.
Show absent fields as **Missing** and let users select that group.

Normalize text to Unicode NFC before matching or coloring. Preserve
case. Map each field and value to a fixed color across runs, pages and
views. For tags, highlight a chosen tag or color by the sorted set of
distinct tags. Use gray for missing values. Show the key in the legend.
Keep names, status icons and span patterns readable without color.

Apply filters on the server before pagination. A filter change cancels
pending requests and invalidates cursors. A color change redraws the
same data locally. Keep the cursor, order and selection.

## Graph inspector

Select any task. Expand or collapse prerequisites (upstream) and
dependents (downstream) separately. One hop crosses one edge. Increase
depth to see more tasks. On collapse, keep shared nodes that another
open branch reaches.

- **From** follows edges to dependents. **To** follows edges back to
  prerequisites. With both, show all directed paths from **From** to
  **To** within the hop limit.
- Apply the [shared filters](#filters-and-colors) to the result. Show
  active filters. Distinguish **No path within depth** from **No matching
  tasks**. Offer to increase depth or clear filters.
- Support search, zoom, pan and keyboard navigation. Link nodes to
  spans, attempts and logs. On return, restore selection, filters and
  position. For a cache hit, show replay instead of an attempt.

![Two paths from prepare to test in three hops. The selected path goes through compile. Both paths join at bundle.](./task-graph.svg)

Collapse `compile` downstream. Expect `bundle` to remain visible
through `lint`. Reverse **From** and **To**. Expect no path.

## Graph queries

Only the Rust CLI server traverses the graph. The browser renders small
pages. Send a request ID, page limit and either a full query or a stable
view ID with a page cursor.

- A query specifies run ID, snapshot version, event sequence, selected
  task, direction, **From** and **To** if set, hop limit and filters.
  Include separate sets of expanded and collapsed (task ID, direction)
  pairs. Resolve **latest** once. Freeze the entire query for the view.
- Return request ID, view ID, snapshot version, resolved sequence, nodes,
  edges and the next cursor or end of results. An optional previous view
  ID requests only additions, updates and removals. Name that base in
  the reply. Apply changes only to that complete view.
- Bind cursors to the frozen query and delta base. Start a new view on
  a query change. Reject mismatched or expired references and request a
  fresh query. Cancel obsolete requests by ID and ignore late replies.

Index immediate neighbors in both directions per snapshot. Process one
hop at a time on a bounded pool of Rust threads. Visit each task once
per direction. Bound queued work and memory. Reserve CPU for builds.

With both anchors, find shortest hop counts forward from **From** and
backward from **To**. For each edge, add the forward count at its source,
one hop and the backward count at its destination. Keep every edge with
both counts and a total within the limit. Do not enumerate paths.

Apply branch visibility and filters across the full result, not per
page. Merge and deduplicate before pagination. Sort nodes by ID and
edges by source then destination ID, independent of thread order.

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
- Repeat the filter example in both views across pages and runs.
  Reorder and duplicate tags. Omit a label. Check stable colors and
  the **Missing** group. Recolor mid-page without a new query. Repeat
  with color disabled and verify that the retry remains identifiable.
- Page run 42 one edge at a time. Collapse `compile` downstream with
  the `lint` branch on another page. Reject the old cursor for the new
  view. Expect only the `compile` to `bundle` edge to disappear. Keep
  `bundle` and `test` exactly once.
- Test a graph of 100,000 tasks with a chain of 10,000 and a layer
  20,000 tasks wide. Compare all pages with a serial traversal. Require
  identical nodes, edges and order across thread counts.
- Record hardware and worker limits. Measure cold and warm median (p50)
  and 95th percentile (p95) times from input to first page on screen.
  Include index creation in cold tests. Report payload bytes, peak memory,
  time to stop cancelled work and build time with and without queries.
  Proposed goals for 100 results, not measurements: warm p95 below
  100 ms, cancellation within 50 ms and less than 5% build slowdown.
