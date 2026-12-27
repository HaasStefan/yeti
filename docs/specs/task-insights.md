# TASK-02: Run history and task graph

[Feature map](../feature-map.md) · In progress · [#28](https://github.com/HaasStefan/yeti/issues/28)

See the [Task guide](../task.md#inspect-a-run) and the
[dashboard API](task-api.md). The [local HTTP measurements](task-api.md#local-http-measurements)
cover the server. See the [guest results](#guest-results) for the API
and worker lanes and the [host results](#host-results) for the bridge.

## Local service

Run the Rust server in the Linux guest. Restrict access to the selected
worktree's project. Bind HTTP only to `127.0.0.1`. Use `data.url` in the
startup reply. Port 0 selects a free port.

- In the guest, `yeti task serve --port 0` must print the guest URL.
- On the host, `yeti dashboard [--name NAME] WORKTREE [--port PORT]`
  must print the host URL. Require a running VM and a ready worktree.
  Use a dedicated, authenticated SSH session with the guest's forced
  command. Send dashboard requests over standard input and output to a
  [private guest socket](task-api.md#guest-forwarding). Do not enable
  SSH port forwarding.

Store these [v1 records](task-runtime.md#records) in the
[TASK-05 store](task.md#local-cache):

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

Serve the official [Yeti logo and fonts](../brand.md) with the dashboard.
Use Host Grotesk for controls and Commit Mono for code and values.
Do not require an external asset server.

### Light and dark themes

Follow the system theme, including changes, until the user chooses
light or dark. Provide a visible, keyboard-accessible theme toggle.
Name the theme it selects. Save the choice in local browser storage
for this origin (scheme, host and port). If storage is unavailable,
keep the choice for the open page. Do not send it to the guest.

Use the [brand colors](../brand.md#color) and the correct logo for
each theme. Keep text, focus indicators, panels, graph nodes, logs,
waterfall bars, cursor and chart lines legible in both themes.
Changing the theme must not reset the run, view, filters, selection,
scroll position, zoom range or cursor.

### Measurements

Sample the attempt's Linux control group (cgroup) in the guest at the
start, about every 150 ms and at the end. Keep at most 256 points per
attempt, including both endpoints. For longer commands, retain fewer
intermediate points.

After the command ends, record each point as a `resource` event at
its measurement time. `cpuMs` is cumulative CPU time in milliseconds.
`memoryKiB` is memory in use at that instant, in kibibytes. Do not
stream these points while the command runs. The final `sample` event
reports total `cpuMs` and peak memory (`peakKiB`). A peak can occur
between points. A cache replay has no command measurements.

Select a current or past run. Show its revision, requested tasks, outcome
and elapsed time. Let users find a failed task, see what it waited for
and read the relevant attempt's logs. A miss can report that no entry
matched without identifying a changed path.

Use compact waterfall rows to show when each task waited, ran, retried
or replayed a result. Overlapping rows show concurrency, not CPU use.
Compare duration, CPU time, peak memory, cache decisions and retries for
the same task across runs. Provide exactly three tabs: **Waterfall**,
**Workers** and **Logs**. Open [Dependencies](#graph-inspector) from
the selected task, not as a tab.

### Logs

Open **Logs** on the selected run. Show the commands' redacted output
as plain text by default, not JSON or a list of events. Group output
by task ID and attempt. Keep the current filters. The inspector's
**Logs** action opens one attempt. **All tasks** returns to the filtered
list. If nothing matches, do not display a previous task's output.

Keep `stdout` and `stderr` separate and label each stream. Preserve
line breaks and order within each stream. The store does not record
the order between streams. Do not interleave their lines. Let users
select a task, attempt and stream. For a replay, show saved output if
available. Otherwise state that the replay has no saved output.

Page through up to 24 tasks at a time. Show up to 12 groups per batch.
Allow at most four concurrent [log reads](task-api.md#history). Start
each stream at byte offset 0. Use its `next` for **Load more** and stop
at `null`. On a run, task, attempt or stream change, cancel obsolete
reads and ignore late replies. Distinguish empty output from a failed
request. Let users refresh a running task.

Keep the run, filters and selected attempt when switching tabs. Restore
the timeline range, cursor and scroll position when the user returns.

### Waterfall controls

Use the same elapsed time, visible range and cursor in the task and
[Workers](#workers) waterfalls. Keep both [resource charts](#resource-charts)
aligned with the bars when the range or screen width changes.

- Show the full run in a compact overview. Drag across it to zoom to a
  range. Drag either end to resize the range or drag inside it to pan.
  Keep the range within the run. Reset to show the full run.
- Move one vertical cursor across the bars and both charts. Show elapsed
  time, CPU use in cores and memory in MiB at that position. Identify
  the attempt under the pointer or in focus and the attempts active at
  that time. Show missing readings as unavailable, not zero.
- Support mouse, touch and keyboard input. Provide visible focus and
  accessible names for the cursor, range controls and reset. Do not
  require hover or dragging to inspect a point or change the range.

Use compact rows and vivid, distinct [task colors](#filters-and-colors)
for command bars. Draw cache replay in solid very light gray. Give it
a readable boundary and an accessible label that identifies the replay.

Draw a separate bar for each attempt. Connect the end of a failed
attempt to the start of its retry with a curve when both bars are
visible, even if the retry changes worker lanes. Do not fill the gap.
Let users select either attempt and read its own logs.

### Workers

Keep the waterfall by task. Add a separate **Workers** waterfall with
one row per virtual worker. A virtual worker is a display lane for
attempts that do not overlap. It does not identify a CPU, thread or
machine. Lane assignment does not change the schedule.

Assign lanes on the server for all attempts in the run snapshot
**before** filtering or pagination. Sort by `startMs`, then task ID,
then attempt number. For each interval `[startMs, endMs)`, use the
lowest free lane. An attempt can start on a lane at the exact time
the previous attempt ends. An unfinished attempt holds its lane.

Show retries as separate intervals. A retry can use a different lane.
Leave idle time blank. Do not move attempts to fill gaps when a filter
or page hides other tasks. Keep each task identifiable by name. A lane
change must not change the task's color.

### Resource charts

Place two small line charts below each waterfall. Align both with its
elapsed time axis. Use the measurement times, not the arrival times.

- **CPU utilization (cores):** For consecutive `resource` points in the
  same attempt, divide the increase in `cpuMs` by the elapsed wall time
  in milliseconds. This gives average utilization over the interval.
  For example, 225 ms of CPU time over 150 ms means 1.5 cores. Skip
  intervals of zero or negative duration.
- **Current memory (MiB):** Divide each `memoryKiB` value by 1024.
  For example, 2048 KiB appears as 2 MiB. Do not plot `peakKiB`.

Compute each attempt independently. Sum contributions only where their
measured intervals overlap. Never take a difference across tasks or
retries. Leave gaps where measurements are missing. Do not join separate
attempts or treat missing data as zero.
For older runs with only a final `sample`, show total CPU time and peak
memory as text. Do not construct lines from these totals.

Color each line with a vertical gradient: gray at the bottom of the
chart, green near the middle and red at the top. Yellow or orange can
bridge green and red. Color indicates height on that chart's scale,
not a resource limit. Keep numeric values and units visible.

## Filters and colors

Use only the task type (`kind`) from the run's
[graph snapshot](task.md#graph-metadata) for task colors. Apply the same
mapping to both waterfalls, graph nodes and the inspector. Do not offer
a color selector. Use distinct colors for `lint`, `build`, `test` and
`e2e`. Assign custom kinds a deterministic color from the kind string,
independent of run, page, order or filter. Use a neutral accent if
`kind` is missing. Never infer it from a task name or ID.

The only exception is a cache hit. Show replay in solid very light gray
and keep the declared kind in the task details. Identify failures and
retries with text and separate attempt bars. Keep their task color.

Share filters across views. Filter by ID, name, package, kind, tag,
custom label, outcome or cache decision. Normalize text to Unicode NFC
and preserve case. Require all terms. Match each tag separately. Let
users select missing values. See the [example run](#example-run).

Apply filters on the server before pagination. A filter change cancels
pending requests and invalidates cursors. Select tasks by stable ID,
not name or color.

## Graph inspector

Select a task and choose **Dependencies** to inspect its prerequisites
and dependents. Use the [graph API](task-api.md#graph) for traversal.
Keep **Back** available even when no node is selected. Restore the
previous waterfall, selection, filters, scroll position, range and cursor.

Show the task name, state and duration as text in each node. Do not
add icons, status pictograms or emoji. Use a subtle task color accent.
Do not replace text with color.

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
  position. Distinguish cache replay from command execution.

## Example run

In this example, run 42 has five tasks in package `web` with tag `ci`.
Both `compile` and `lint` need `prepare`. `bundle` needs both of them.
`test` needs `bundle`. Only `compile` and `bundle` have kind `build`.
Only `compile` has the label `owner:ui`.

- Let `compile` retry after a memory limit. Expect `bundle` to wait for
  both the successful retry and `lint`. Check the failed attempt's logs
  separately from the retry.
- Filter by `package:web tag:ci`. Expect all five tasks. Add `kind:build`
  to keep `compile` and `bundle`. Add `labels.owner:ui` to keep only
  `compile`.
- Clear the filters. Query from `prepare` to `test` with a limit of three
  hops. Expect two paths. Collapse the downstream branch of `compile`.
  Expect `bundle` to remain reachable through `lint`. Reverse the
  endpoints and expect no path. See the [graph request](task-api.md#graph).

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
logs, writer evidence and [scheduling data](task.md#scheduling). Refuse
`yeti task cache clear` with `busy` while a run owns the project lock.
Otherwise report `entries`, `skipped`, `reclaimedBytes` and `failures`.
Count removed file bytes, not changes in free space on the disk.
Allow a safe retry. Require a separate explicit request to delete
history. Never delete an active run.

## Guest results

At `79da965`, `task_02_dashboard_api` and `task_02_worker_lint_overlap`
passed in the [NixOS guest](https://github.com/HaasStefan/yeti/actions/runs/52150955059/job/161261508783).
The [worker test](https://github.com/HaasStefan/yeti/blob/79da965e6da96d281ba7f885ad18b03ed4432896/nix/task_07_vm.py)
ran four shell syntax checks without cache hits. The first and last
`resource` events give the cgroup sample times from run start.

| Task | Virtual lane | First sample (ms) | Last sample (ms) |
| --- | ---: | ---: | ---: |
| `lint:a` | 1 | 124 | 3308 |
| `lint:b` | 2 | 112 | 3253 |
| `lint:c` | 3 | 112 | 3209 |
| `lint:d` | 4 | 113 | 3253 |

All four intervals overlapped for **3,085 ms**, from 124 to 3209 ms.
The API kept the same lanes on pages of one task each. Filtering to
`lint:d` kept it on lane 4. This measures overlap, not CPU utilization.

The [full job](../feature-map.md#yeti-task) failed at `task_07_polyglot`.

## Host results

The [native run at `d39aaa4`](https://github.com/HaasStefan/yeti/actions/runs/52152059586)
passed `task_02_dashboard` on Linux, macOS and Windows. The client served
the dashboard and run history on host loopback. Requests from a different
origin returned HTTP 403. The [host checks](containers.md#con-05-platform-verification)
also covered shutdown. They did not test the later chart design or the
polyglot builds.

## Acceptance checks

- Change the system theme before and after using the toggle. Only the
  first change should affect the dashboard. Reload on the same origin
  and check the saved choice. Block storage and repeat. Expect the
  toggle to work for the open page. Switch themes while inspecting a
  zoomed retry. Check contrast on every panel and verify the view,
  selection and cursor did not change.
- Select a range in the overview. Resize it, pan and switch waterfalls.
  Expect the cursor, bars and charts to stay aligned. Check a measured
  point, an idle gap and an attempt with no readings. Reset to the full
  run. Repeat with touch and keyboard on wide and narrow screens.
- Move a retry to another worker lane. Expect two selectable bars and
  one curved link. Hide one bar. Expect no link to an unrelated bar.
  Switch views. Expect replay to stay very light gray and retain its
  accessible label. Check each chart's gradient against its own scale.
- Start four tasks of kind `lint` at the same time. In **Workers**,
  expect four distinct lanes with the same color. Filter to one task
  and page one task at a time. Expect the original lane in each case.
  Clear the filter and start a retry when two lanes become free. Expect
  the lower free lane. Check that both charts align with each waterfall.
- Run a long command. Expect no `resource` events for that attempt
  until it ends. Then check both endpoints, the 256-point limit and
  the final `sample`. Do not use the last memory reading as the peak.
- Overlap two commands and retry one. Check the [chart units](#resource-charts)
  and alignment. Expect no resource line across a gap. Open an older run
  with only summaries. Expect text values and no invented readings.
- Select a task in **Workers** and open **Dependencies**. Check graph
  nodes on wide and narrow screens. Expect text only, with the name,
  state and duration readable without color. Choose **Back**. Expect
  the same task, filters, range and cursor in **Workers**.
- Disconnect during a retry. Compare the reconnected view with replay.
  Restart after a crash. Check for missing or duplicate events and
  exposed secrets. Navigate all three tabs and **Dependencies** with
  the keyboard.
- Open **Logs** from a zoomed retry. Expect plain text grouped by task
  and attempt. Check the selection, filters and separate streams.
  Page through redacted `stderr`, then switch to `stdout`
  before the next reply arrives. Expect only the new stream from byte
  zero. Filter out all tasks and expect no stale output. Clear the filter
  and return to the same timeline range and cursor.
- Clear during cache replay. Force one deletion to fail. Check the byte
  count, retry and verify that replay and history still work.
- Repeat the [filter example](#example-run) across views, pages and runs.
  Reorder tags and omit a label. Expect the task colors to stay the same.
  Check a custom kind in both waterfalls, the graph and the inspector.
  Remove its kind and expect a neutral accent. Fail a task and retry it.
  Expect the same task color and readable outcomes without color.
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
