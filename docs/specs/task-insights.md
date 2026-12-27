# TASK-02: Run history and dashboard

[Feature map](../feature-map.md) · Implemented · [#28](https://github.com/HaasStefan/yeti/issues/28)

See the [Task guide](../task.md#inspect-a-run) and the
[dashboard API](task-api.md). The [local HTTP measurements](task-api.md#local-http-measurements)
cover the server. See the [guest results](#guest-results) for the API
and worker lanes, the [host results](#host-results) for the bridge and
the [browser results](#browser-results) for the controls.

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

Use [project navigation](task-project.md) for **Runs**, **Cache** and
**Worktrees**. Within **Runs**, provide three tabs: **Waterfall**,
**Workers** and **Logs**. Select
an attempt to inspect its timing, state, cache decision and output.
Use the Rust [query API](task-api.md#graph) for task search, filtering
and pagination. Keep graph traversal in the API and graph inspection
in the [CLI](task-runtime.md#guest-commands).

### Light and dark themes

Follow the system theme, including changes, until the user chooses
light or dark. Provide a visible, keyboard-accessible theme toggle.
Name the theme it selects. Save the choice in local browser storage
for this origin (scheme, host and port). If storage is unavailable,
keep the choice for the open page. Do not send it to the guest.

Use the [brand colors](../brand.md#color) and the correct logo for
each theme. Keep text, focus indicators, panels, logs,
waterfall bars, cursor and chart lines legible in both themes.
Changing the theme must not reset the run, view, filters, selection,
scroll position, zoom range or cursor.

### Measurements

**Guest measurements.** Sample the entire guest from run start to finish,
including idle intervals and cache-only runs. Save up to 65,536
[`guestResource` events](task-runtime.md#records), including both
endpoints. Start at about 150 ms between readings. Double the interval
after each 1,024 intermediate points. A short pause can fall between
readings. Save each event as it arrives. Use run-relative times for
live and saved runs. See the [guest results](#guest-results).

Divide the increase in guest busy CPU milliseconds by elapsed milliseconds
to get average utilization in cores. If two endpoints have the same
time, report the rate as unavailable. For memory in use, subtract
`MemAvailable` from `MemTotal` in the guest. These readings include
the operating system and other guest work. They are not the sum of
task measurements. Never substitute zero for guest usage because no
task ran.

**Per-attempt details.** Keep a separate series for each command.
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
and elapsed time. Let users find a failed task, see how long it waited
and read the relevant attempt's logs. A miss can report that no entry
matched without identifying a changed path.

Use compact waterfall rows to show when each task waited, ran, retried
or replayed a result. Overlapping rows show concurrency, not CPU use.
Compare duration, CPU time, peak memory, cache decisions and retries for
the same task across runs.

### Task labels

Use text for task names, kinds, outcomes, failures and retries. Do not
put icons, status dots, pictograms or emoji on tasks. This applies to
rows, attempt bars, tooltips, log groups and comparisons.
It also applies to the side panel, including its
heading, outcome and notes. Keep labels accessible. Use patterns and
retry curves to supplement text, not replace it. Navigation and run
controls may keep their own icons.

Center each caption on the full attempt bar, not on the part visible
in the time window. Do not change, resize or recenter the caption on
pan, zoom, focus or hover. A caption can be clipped or entirely off
screen. Keep the full task name and attempt state accessible.

### Task inspector

Select an attempt in either waterfall to open the side panel over the
timeline. Opening or closing the panel must not resize, reflow or scroll
the timeline. Keep the page, range, cursor and filters. Scroll the panel
independently.

Keep the selected task sharp. Slightly dim other tasks. If using a
soft blur, keep their labels readable and controls usable. In **Workers**,
apply the effect to tasks, not whole lanes. Keep keyboard focus visible.
Do not dim the charts or change the task colors. Remove the effect on
close. Respect reduced motion. Support Escape and a text **Close**
control. Return focus to the original control without scrolling.

Open **Activity** and **Metadata** by default. Put **Metadata** last,
below the diagnostics, comparison and all other sections. Preserve a
manual collapse through live updates. Use text labels throughout the
panel, without icons or status dots.

Show **Activity** as a chart, not an event list. Use the task's saved
times to draw each attempt on one elapsed time axis. Identify the
selected attempt. Show waiting, execution and cache replay only where
recorded. For the selected attempt only, plot CPU
use in cores and current memory in MiB from this attempt's
[cgroup samples](#measurements). Never use guest-wide readings, another
attempt's samples or final totals to draw these lines.

For a replay or an attempt without samples, keep the timed phase chart.
Distinguish missing data from zero. Provide accessible phase names,
times, values and units without requiring a pointer. Keep the outcome,
failure or retry reason, cache decision, reservations and available
fingerprints readable outside the chart. Keep access to the attempt's
[logs](#logs).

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

In **Waterfall** and **Workers**, pin the CPU chart, memory chart and
range slider together at the bottom of the viewport. Keep the divider
above the CPU chart. Use the same position for a short run, a single
row, an idle interval or a filter with no matches. Leave unused space
below the last row, not below the charts. This layout does not apply
to **Logs**.

Keep the time axis above the rows. Scroll only the rows vertically.
Do not cover the last row. Keep the cursor, rows, charts and slider
aligned when scrolling, zooming, filtering or opening the side panel.
Offer another waterfall page only when more matching tasks remain.

- Show the full run in a compact overview. Drag across it to zoom to a
  range. Drag either end to resize the range or drag inside it to pan.
  Keep the range within the run. Defer live redraws during a drag.
  Apply the latest update on release, cancellation or loss of pointer
  capture. Reset to show the full run.
- Move one vertical cursor across the bars and both charts. Show elapsed
  time, CPU use in cores and memory in MiB at that position. Identify
  the attempt under the pointer or in focus and the attempts active at
  that time. Identify the measurement source. Distinguish a measured
  zero or known idle task interval from unavailable data.
- Support mouse, touch and keyboard input. Provide visible focus and
  accessible names for the cursor, range controls and reset. Do not
  require hover or dragging to inspect a point or change the range.

Use compact rows and vivid, distinct [task colors](#filters-and-colors)
for command bars. Draw cache replay in solid very light gray. Give it
a readable boundary and an accessible label that identifies the replay.

### Focus a time range

In **Waterfall** or **Workers**, click a point on either resource plot
to inspect it without zooming. Drag across either plot to preview the
same selection band on both plots and the timeline. On release, zoom
all three to the selected interval. Show only rows with overlapping
attempts. Start at the top of the first matching page.
With the keyboard, press Enter on the time axis to set the first
endpoint, move with the arrow keys and press Enter again. Escape
cancels the selection without changing the view.

Use elapsed milliseconds from run start. The interval includes its
start but excludes its end: `[startMs, endMs)`. An attempt that ends
at the start or starts at the end does not overlap. Exclude zero-length
attempts. An open attempt matches if it started before the end. Match
retries and cache replays separately. Keep the original virtual worker
numbers. Do not shorten stored attempts or recompute resource values.

Apply [`query.timeRange`](task-api.md#time-range) and current search
filters on the Rust server before pagination. Match tasks across the
run, not just the visible page. The server returns all attempts for
each match. Show only overlapping attempts in the focused waterfall.
Keep the range out of **Logs** queries. Preserve it when switching
waterfalls or returning from **Logs**.

Drag again to narrow the interval. Pan or resize it in the overview
to update both the time axis and the matching rows. If no attempt
matches, show an empty row list, not a blank dashboard. Keep the
charts, overview and **Reset** available. Do not replace measured
guest use with zeros. **Reset** restores the full time axis and the
original page and row position without clearing search filters.

### Pan a zoomed waterfall

Drag horizontally on a bar or an empty part of a row in **Waterfall**
or **Workers**. Move the timeline content with the pointer. Drag right
to see earlier times or left to see later times. Keep the visible
duration constant. Stop at the start or end of the run. Update the
overview selection, time labels, bars and both charts during the drag.

Keep the current focus mode. If the user focused a time range, refresh
the matching rows on release, not during the drag. Otherwise pan only
the time axis. A click still selects a bar. A drag must not select it.
Allow vertical touch gestures to scroll the rows. Escape or pointer
cancellation restores the previous range and rows.

### Retries

Keep each attempt at its measured start and end. Outline the failed
bar and tint its interior. Fill its retry with the same kind color.
Use short labels such as **Failed** and **Retry 1** when they fit.
Keep the full state in the accessible name. Do not use dense hatching
or icons.

When both bars are visible, join their lower edges with a shallow
curve in the space below the row. If the retry changes worker lanes,
route the link between the rows with clear space around the bars.
Keep the gap between attempts visible. Do not stretch or move either
bar to fit the link.

Hover over or focus either bar to highlight the pair and their link.
Do not change the selection. Select either attempt independently to
read its logs.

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
In both themes, draw a prominent horizontal divider above the CPU chart
across the labels and plot. It separates the scrolling rows from the
fixed charts. Keep the other grid lines subtle.

When guest readings exist, label both charts **Guest**. Plot guest CPU
utilization in cores and memory in use in MiB throughout the run. Keep
the same source when users filter tasks or change pages. Continue both
lines through idle and cache-only intervals. Do not mix in cgroup data,
fill missing readings with zeros or invent a line across a telemetry loss.
Show `guestResourceUnavailable` as missing guest data, not as idle time.

For older runs without guest readings, label the charts **Tasks**.
Describe only the visible attempts, not the whole guest:

- Compute CPU use between consecutive `resource` points in one attempt.
  Divide the increase in `cpuMs` by the elapsed milliseconds. For example,
  225 ms of CPU time over 150 ms means 1.5 cores. Skip intervals of zero
  or negative duration. Divide `memoryKiB` by 1024 for current memory in MiB.
- Sum overlapping measurements. Never take a difference across tasks or
  retries. Where no command ran, draw a continuous zero baseline for
  visible task use, including cache-only time. This is not zero guest use.
- Where a command ran without usable measurements, mark its usage
  unavailable. Do not infer idle time from missing measurements.
  Never bridge missing active readings. For a final `sample` alone,
  show total CPU time and peak memory as text, not a time series.

Color each line with a vertical gradient: gray at the bottom of the
chart, green near the middle and red at the top. Yellow or orange can
bridge green and red. Color indicates height on that chart's scale,
not a resource limit. Keep numeric values and units visible.

## Filters and colors

Use only the task type (`kind`) from the run's
[graph snapshot](task.md#graph-metadata) for task colors. Apply the same
mapping to both waterfalls and the inspector. Do not offer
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

## Example run

In this example, run 42 has five tasks in package `web` with tag `ci`:
`prepare`, `compile`, `lint`, `bundle` and `test`. Only `compile` and
`bundle` have kind `build`. Only `compile` has the label `owner:ui`.

- Let `compile` retry after a memory limit. Expect two bars linked by a
  curve. Check the failed attempt's logs separately from the retry.
- Filter by `package:web tag:ci`. Expect all five tasks. Add `kind:build`
  to keep `compile` and `bundle`. Add `labels.owner:ui` to keep only
  `compile`.

## Graph queries

The Rust server traverses the graph. The dashboard requests pages of
tasks without traversal parameters. [API clients](task-api.md#graph)
can also query paths. Send a request ID, page limit and either a full
query or a stable view ID with a page cursor.

- A query specifies run ID, snapshot version, event sequence, selected
  task, direction, `from` and `to` if set, hop limit and filters.
  Include the optional [time range](#focus-a-time-range) for focused
  waterfalls. Reject empty or reversed intervals. After a range change,
  request a new view without the old page cursor.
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

With both anchors, find shortest hop counts forward from `from` and
backward from `to`. For each edge, add the forward count at its source,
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

The [KVM job](https://github.com/HaasStefan/yeti/actions/runs/52159091222/job/161287533392)
passed `task_02_dashboard_api` and `task_02_worker_lint_overlap` on
test merge `ebb47dc` (head `6c5c3aa`). The API returned `guestResource`
readings from run start to finish on both a cold run and a cache-only
run. Only the cold run had command samples.

The [worker test](https://github.com/HaasStefan/yeti/blob/6c5c3aa87c7fad8e9cf708a68cef27f6cec6afdb/nix/task_07_vm.py)
ran four shell syntax checks without cache hits. These times come from
each command's first and last cgroup `resource` events, relative to run
start.

| Task | Virtual lane | First sample (ms) | Last sample (ms) |
| --- | ---: | ---: | ---: |
| `lint:a` | 1 | 127 | 3301 |
| `lint:b` | 2 | 105 | 3253 |
| `lint:c` | 3 | 101 | 3208 |
| `lint:d` | 4 | 101 | 3180 |

All four intervals overlapped for **3,053 ms**, from 127 to 3180 ms.
At least one guest reading fell inside that interval. The test held
each input pipe open for three seconds to force overlap. This is not
a speed measurement. Paging one task at a time preserved the lanes.
Filtering to `lint:d` kept it on lane 4.

## Host results

The [native run at `d39aaa4`](https://github.com/HaasStefan/yeti/actions/runs/52152059586)
passed `task_02_dashboard` on Linux, macOS and Windows. The client served
the dashboard and run history on host loopback. Requests from a different
origin returned HTTP 403. The [host checks](containers.md#con-05-platform-verification)
also covered shutdown. They did not test the later chart design or the
polyglot builds.

## Browser results

Local Chrome checks used sample runs in SQLite and the Rust dashboard
server. In sample run 188, hovering at 13.25 s showed four active
attempts, 4.58 cores and 1173.57 MiB. The values matched the task
events. These were not guest-wide readings.

All 15 local range checks passed. Dragging on a chart focused the
matching rows. Both waterfalls supported mouse and touch panning.
Dragging the center of a 20.8 px selection kept its duration. Reset
restored the second page in run 185. In run 188, the caption stayed
at the full bar's midpoint when only one end was visible.

The theme toggle worked with and without browser storage. The **Logs**
console matched the API text for separate `stdout` and `stderr`
streams, including a retry. These checks used sample data, not the
four guest lints.

In both themes, Chrome showed text instead of task icons in the
waterfalls, inspector, comparisons and logs. The checks
used a 1440 × 960 desktop viewport and a 390 × 844 touch viewport.
With 65 sample tasks, returning from **Logs** restored the previous
waterfall's scroll position.

Sample run 189 had 77 tasks and 31 virtual lanes. Neither waterfall
offered an empty page after the last task.
In run 185, **Next** moved from 100 tasks to 18. **Previous** restored
the first 100 tasks.

At 39.92 s in run 189, no attempt was active. The cursor showed 0.033 cores and
742.25 MiB even when a filter hid all tasks. These were sample guest
readings, not a KVM measurement. Without guest data, run 188 showed
zero task use during idle time. Run 183 showed unavailable readings
during an active command with no samples.

Retries on one lane (run 188) and across lanes (run 186) remained
separately selectable. The inspector identified the second attempt
and the retry reason.
During live SQLite updates, the overview passed selection, resizing,
panning, cancellation and lost pointer capture checks.

### Inspector results

In Chrome on desktop and touch layouts, **Activity** matched the
35 recorded points for the first Rust attempt and 57 for its retry
in sample run 188. The retry ran from 15.15 to 23.55 s. Pressing End
showed 1.367 cores and 547.12 MiB. Replay and the unsampled attempt
in run 183 showed timing without resource lines.

**Activity** and **Metadata** opened by default. Switching attempts
kept manually collapsed sections closed. **Metadata** stayed last
when a comparison opened.

For `build:design` in sample run 189, both curves matched all 62
recorded points for the retry. Opening and closing the panel kept
the range, scroll position and bar positions unchanged in both
waterfalls. The checks covered desktop and touch layouts, both themes
and reduced motion. The selected task stayed sharp. Closing the
inspector restored keyboard focus to its bar.

In both waterfalls, the CPU and memory charts and range slider stayed
fixed on desktop and touch screens. Their positions did not change
when scrolling, opening the inspector, filtering to one or no rows,
selecting idle time or switching to a short run.

## Acceptance checks

These are test requirements. Only the results above and the
[linked checks](../feature-map.md#yeti-task) report completed work.

- Zoom and scroll each waterfall. Open the [inspector](#task-inspector),
  compare runs and close it. Expect the same row positions, plot widths,
  range and cursor. Check that other tasks recede, even on the same
  worker lane. Repeat on a phone, with both themes and reduced motion.
  Use the keyboard to close the panel and check focus restoration.
- Switch between a failure, retry and replay. Compare **Activity** with
  the saved times and readings for each attempt. Expect no guest values
  in the chart. Check phase timing without samples and read values with
  a screen reader. Expect **Activity** and **Metadata** open by default,
  with **Metadata** last even after opening a comparison.
- Fill both waterfalls with more rows than fit on screen. Scroll to
  the last row. Expect both plots and the range overview to stay
  visible and the cursor to stay aligned. Open and close the side
  panel. Repeat on a phone and desktop in both themes.
- In each waterfall, compare a full list, one row, a short run, an
  idle range and a filter with no matches. Expect the CPU divider,
  charts and slider at the same bottom positions. Zoom and pan. Check
  that the same time aligns across rows and charts. Switch to **Logs**
  and expect the full height for output.
- Use 77 tasks, 105 edges and a page limit of 100. Expect no second
  page in either waterfall. Check that the page controls fit and
  short replay bars remain easy to select on a touch screen.
- Check [task labels](#task-labels) for failures, retries and replays.
  Expect no task icons or dots. Read the outcome without color and
  check the accessible name for each attempt.
- Zoom into one end of a long attempt. Pan until its midpoint leaves
  the window. Expect the caption to leave with it. Focus or hover over
  the visible end. Expect no replacement text or position change.
  Check the full accessible name in both waterfalls.
- Change the system theme before and after using the toggle. Only the
  first change should affect the dashboard. Reload on the same origin
  and check the saved choice. Block storage and repeat. Expect the
  toggle to work for the open page. Switch themes while inspecting a
  zoomed retry. Check contrast on every panel and verify the view,
  selection and cursor did not change.
- Select a range in the overview. Resize it, pan and switch waterfalls.
  Expect the cursor, bars and charts to stay aligned. Check a measured
  point, an idle interval and an attempt with no readings. Reset to the full
  run. Repeat with touch and keyboard on wide and narrow screens.
- Select 35.5 to 36.5 seconds on a long run. Drag the center of this
  narrow range 3.9 seconds later. Expect 39.4 to 40.4 seconds, with
  no change in width. Check that both ends still resize independently.
- Start partway down a filtered list. Click a chart point, then drag
  from 2 to 4 seconds. Only the drag changes the range and rows.
  Include a match from a later page. Exclude attempts ending at 2 s
  or starting at 4 s. Check the original lanes in **Workers**. Narrow
  the range on the other chart, then pan to idle time. Expect no rows,
  continuous guest readings and a working reset. Check **Logs**
  outside the interval. Reset and verify the original
  scroll position and filters.
- Pan from both a bar and an empty row area in each waterfall. Check
  both ends of the run. Expect constant width and an aligned overview
  and charts. Test with and without time focus. Cancel a drag, then
  click a bar. Expect the original range and the clicked attempt.
  Scroll vertically by touch without moving the time range.
- Check adjacent attempts and a retry on a different worker lane.
  Expect separate bars at the recorded times and a clear link below
  them. Hover over and focus each bar. Expect both to highlight without
  changing the selected attempt. Hide one bar. Expect no stray link.
  Switch views. Expect replay to stay very light gray and retain its
  accessible label. Check each chart's gradient against its own scale.
- Start four tasks of kind `lint` at the same time. In **Workers**,
  expect four distinct lanes with the same color. Filter to one task
  and page one task at a time. Expect the original lane in each case.
  Clear the filter and start a retry when two lanes become free. Expect
  the lower free lane. Check that both charts align with each waterfall.
- Check a run with a pause between commands and a run with only cache
  hits. Expect live guest readings through both. Compare the saved series
  with the live series. Hide all tasks. Expect the same guest values.
- Open an older run without guest readings. Expect zero task use during
  known idle time. Remove measurements from an active interval. Expect
  unavailable values there, not zero or a line between adjacent attempts.
- Run a long command. Expect no `resource` events for that attempt
  until it ends. Then check both endpoints, the 256-point limit and
  the final `sample`. Do not use the last memory reading as the peak.
- Overlap two commands and retry one. Check the [chart units](#resource-charts)
  and alignment. Keep the attempt measurements separate from guest totals.
- Disconnect during a retry. Compare the reconnected view with replay.
  Restart after a crash. Check for missing or duplicate events and
  exposed secrets. Navigate all three tabs with the keyboard.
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
  Check a custom kind in both waterfalls and the inspector.
  Remove its kind and expect a neutral accent. Fail a task and retry it.
  Expect the same task color and readable outcomes without color.
- Check the [Rust API](task-api.md#graph) for stable pages, filters,
  shared paths, cancellation and rejection of stale cursors.
  Test a graph of 100,000 tasks with a chain of 10,000 and a layer
  20,000 tasks wide. Compare all pages with a serial traversal. Require
  identical nodes, edges and order across thread counts.
- Record hardware and worker limits. Measure cold and warm median (p50)
  and 95th percentile (p95) times from input to first page on screen.
  Include index creation in cold tests. Report payload bytes, peak memory,
  time to stop cancelled work and build time with and without queries.
  Proposed goals for 100 results, not measurements: warm p95 below
  100 ms, cancellation within 50 ms and less than 5% build slowdown.
