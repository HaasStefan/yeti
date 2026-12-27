# TASK-02: Local dashboard API

[Feature map](../feature-map.md) · [Run history](task-insights.md) ·
[Issue 28](https://github.com/HaasStefan/yeti/issues/28) · Implemented

Use the URL in the startup line `{"version":1,"ok":true,"data":{"url":"http://127.0.0.1:PORT/"}}`.
Use the same origin for every request. Scope Task data to the current
project. Non-browser clients must send `Origin` with the printed scheme,
address and port (no trailing slash). Send `Content-Type: application/json`
on POST. Each reply has
`{"ok":true,"data":...}` or `{"ok":false,"error":"code","message":"action"}`.
The fields below describe `data`. Use [v1 records](task-runtime.md#records).
Use URL encoding for query values. Omit optional parameters when unset.

## Project pages

[TASK-08 and WT-03](task-project.md) are implemented. See the
[guest results](task-project.md#guest-results) for the API checks.
Neither page requires a selected run.

Require the printed `Host` and same-origin evidence
for reads. Reject conflicting origin, referrer or fetch metadata.
Never change state on GET. Require the exact `Origin`, `Content-Length`
and `Content-Type: application/json` on project POST requests. Limit
JSON requests to 64 KiB and replies to 8 MiB. Reject unknown fields, paths
and identity overrides. The server establishes the project, guest
user and repository. Request fields can confirm, not change, that scope.
Give a bounded error and a recovery action on failure.

### Cache

`GET /api/cache?offset=0&limit=50` returns `project`, `server`, `history`
and `inventory`. Use `inventory.nextOffset` as the next `offset`.
Stop at `null`.
The maximum page size is 100.

- `server.uptimeMs` measures this local server process.
- `history` contains `runCount`, `activeRunCount`, `hit`, `miss`,
  `bypass`, `reuseRate` and `trend`. Totals cover the project's retained
  history. Count only attempt 1 of each task in each run. `reuseRate`
  is the fraction of hits among hits and misses, or `null` if neither
  occurred. `trend` lists up to 20 recent runs, oldest first, with
  `runId`, `startedMs`, `hit`, `miss` and `bypass`. Exclude retries
  here too. Keep runs without attempts with zero counts.
- `inventory` contains `entryCount`, `artifactCount`, `artifactBytes`,
  `logicalBytes`, `missingCount`, `corruptCount`, `orphanCount`,
  `orphanBytes`, `entries` and `nextOffset`. Count distinct stored
  artifact files once, including unreferenced files. Logical bytes
  count known bytes per output. Each entry has `id`, `taskId`,
  `artifactCount`, `logicalBytes`, `missingCount` and `corruptCount`.
  `taskId` can be `null` for damaged records.

`inventory.corruptCount` counts damaged records and distinct invalid
or unsafe artifacts. If a record cannot be decoded, the server cannot
prove which artifacts have no references. It reports zero confirmed
orphans and zero orphan bytes. Do not interpret this as a clean cache.

`history.activeRunCount` counts records marked `running`, including
possible interruptions. It is informational. Preview and eviction
require an exclusive `run.lock` and no active artifact leases. A stale
run record neither blocks these operations nor changes as a result.

Send `POST /api/cache/preview` with `{project,ids}` for 1 to 100
unique entry IDs across pages, or `{project,all:true}` for the whole
cache. Do not combine the two. The reply has `token`, `entries`,
`artifactCount`, `reclaimableBytes`, `sharedBytes`, `skipped` and
`failures`. `entries` and `artifactCount` count only removable items,
not skips. `sharedBytes` must stay for other entries. Only a whole
cache eviction can remove unreferenced artifacts. Treat IDs and the
token as opaque strings of 64 lowercase hexadecimal characters.

After confirmation, repeat the same selection with `token` and
`confirm:true` in `POST /api/cache/evict`. A token is valid once for
up to five minutes. The server keeps at most 32 previews. The reply
has `entries`, `reclaimedBytes`, `skipped` and
`failures`. In both replies, `entries` and `skipped` are counts.
`failures` lists individual errors. Refresh even after partial success.

For HTTP 400 `invalid_request`, check the selection and confirmation.
For HTTP 403 `forbidden`, check the printed origin and active project.
For HTTP 409 `busy` or `stale_preview`, wait for active work, refresh
and request a new preview. Never retry eviction without another
confirmation.

### Worktrees

Require a [ready worktree](task-project.md#wt-03-worktrees) in the
guest. The project root containing `.yeti/task.json` must resolve to
`/var/lib/yeti/views/ID/view`. Use the root daemon at
`/run/yeti/daemon.sock`. The [daemon](daemon.md#wt-03-dashboard-worktrees)
checks the active identity, registered repository and peer user ID
on every request.

`GET /api/worktrees` returns `project`, `repo`, `active`, `totalBytes`,
`availableBytes`, `sharedBytes` and `worktrees`. The
[disk totals](task-project.md#disk-space) apply to the Yeti data
filesystem in the guest. `totalBytes` counts all blocks and
`availableBytes` counts blocks available to unprivileged users, both
in bytes. Return both as `null` if the filesystem counters are
unavailable or inconsistent. Never use host measurements.

`active` is the current worktree **name**. Each row has `id`, `name`,
`repo`, `commit`, `state`, `createdMs`, `ageMs` and `privateBytes`.
`id` is the stable daemon identity, not the name. It uses 1 to 64
ASCII letters, digits, underscores or hyphens and starts with a letter
or digit. Pass it unchanged. Unknown IDs or measurements are `null`.
Creation time uses Unix milliseconds. Age uses elapsed
milliseconds. Count each shared base once in `sharedBytes`.

- `POST /api/worktrees/create` takes `{repo,name,revision}`. Use the
  [CLI name and revision rules](cli.md#local-daemon-commands). Expect
  `{name,repo,commit,state}`.
- `POST /api/worktrees/remove` takes `{repo,name,id,retain,confirm:true}`.
  Set `retain` to a boolean. Only another verified `ready` worktree
  can be removed. Match the name and ID against the current inventory.
  The daemon rechecks both under its lock. Expect `{name,retained}`.
  `retained` is a boolean, not a path. Do not send a path, project
  name or force flag on either POST.

| HTTP error | Action |
| --- | --- |
| 400 `invalid_request` | Correct the request fields. |
| 403 `forbidden` | Use the printed origin, the active repository and a target other than the active worktree. |
| 409 `conflict` | The target may be missing, replaced or no longer ready. Refresh before confirming again. |
| 409 `busy` | Release open files and mounts. Check the worktree again. |
| 409 `needs_retention` | Keep the worktree or confirm removal with retention. |
| 500 `failed` | Inspect the daemon state before another change. |
| 503 `unavailable` | Check the guest, active worktree and daemon. Do not assume the operation failed. |

## Guest forwarding

See the [host results](task-insights.md#host-results) for the native
bridge checks on Linux, macOS and Windows.

For a direct connection, `yeti task serve` listens on IPv4 loopback.
For forwarding, the native client binds the host loopback port first.
The guest bridge sets both `YETI_DASHBOARD_SOCKET` and
`YETI_DASHBOARD_HOST_PORT` for `yeti task serve` without a port option.
Give the socket a new absolute path in a private directory owned by
the guest user (mode `0700`). Set the host port to 1 through 65535.
The guest listens only on that Unix socket. It prints and checks the
host loopback origin. Port 80 uses `http://127.0.0.1/` without `:80`.
The bridge removes the socket after the server stops. If startup fails,
check both variables and use a fresh path. Never replace an existing
socket.

## History

- `GET /api/runs?limit=25&before=ID` returns `{runs,next}`. Each run
  omits `graph`. Use `next` as `before` for older runs. Stop at `null`.
  The maximum limit is 100.
- `GET /api/runs/ID` returns `{run,snapshotVersion,sequence,taskCount,attempts}`.
  `run` omits `graph`. Attempts omit `stdout` and `stderr`. `sequence` is
  the last event number, or zero before the first event. Add `?attempts=0`
  to get an empty attempt list and use paged graph nodes instead.
- `GET /api/runs/ID/events?after=0&limit=100` returns `{events,next}`.
  Read events in ascending order after the supplied sequence. Resume
  with `next` (the last returned sequence, or `after` for an empty page).
  The maximum limit is 500.
  Use `elapsedMs` to place [measurements](task-insights.md#measurements)
  on the timeline. `guestResource` applies to the run. `resource` and
  `sample` apply to an attempt. Do not add the two sources together.
- `GET /api/runs/ID/logs?task=TASK&attempt=1&stream=stdout&offset=0&limit=16384`
  returns `{text,next}`. Use `stdout` or `stderr`. `next` is the next
  UTF-8 byte offset or `null`. Set `limit` to 4 through 65536 bytes.
  Defaults for numeric page parameters are as shown.

### Virtual workers

See the [guest results](task-insights.md#guest-results) for measured
overlap and the filter and pagination checks.

Each attempt in run details and graph nodes has a numeric `worker`.
It identifies a virtual timeline row, not a CPU or an execution thread.
The server assigns rows across the entire run before filters and paging.
It sorts attempts by `startMs`, task ID and attempt number. Each attempt
uses the lowest free row, starting at 1. Four simultaneous lints use
four rows even if a filter shows only one lint.

A row is busy from `startMs` up to but not including `endMs`. The next
attempt can reuse it at `endMs`. A zero-duration attempt releases its
row immediately. An attempt with no known end holds its row. Assign
retries and cache replays independently. Show `cache: "hit"` as replay,
not execution. A frozen view keeps its rows. A new view can reassign
rows when an end time becomes known. Deltas include those changes.

## Graph

The dashboard uses this endpoint to filter and page tasks in both
waterfalls and **Logs**. Read command output through the [log endpoint](#history).
The Rust API also supports graph traversal for programmatic clients.

Send a full query to `POST /api/graph`. For example:

```json
{"requestId":"q1","limit":100,"query":{"runId":"42","snapshotVersion":1,"sequence":"latest","selected":"compile","direction":"both","from":"prepare","to":"test","depth":3,"filters":[{"field":"package","value":"web"}],"expanded":[],"collapsed":[{"taskId":"compile","direction":"downstream"}]}}
```

Expect the web tasks on paths of at most three hops from `prepare` to
`test`. Hide the outgoing edges of `compile`. Keep shared tasks reached
through `lint`. Use `direction` of `upstream`, `downstream` or `both`
(default). A `from` or `to` anchor overrides selection and direction.
Without anchors, start at `selected`. Omit all three to page all tasks
for the waterfall. `depth` defaults to 1 and accepts 0 through 100000.
`expanded` opens one more hop at a visible task in the given direction.
`collapsed` closes that direction. Branch directions cannot be `both`.
With both anchors, keep the path budget. Omit unused lists and anchors.

Use `sequence:"latest"` or the sequence from the current run detail.
If the latter changed, refresh the detail or use `latest`. Filters use
exact values for `id`, `name`, `kind`, `package`, `tag`, `labels.KEY`,
`state` or `cache`. Use `null` for missing values. `search` matches a
substring of ID or name. Require every filter. Use the latest attempt
per task for `state` and `cache`.

Read `{requestId,viewId,snapshotVersion,sequence,nodes,edges,next,empty}`.
Each node has `id`, `name`, `kind`, `package`, `tags`, `labels`, `state`,
`cache`, `attempts` (without logs), `rank` (zero-based column), `upstream`
and `downstream` (immediate neighbor counts before filters).
Use the snapshot's `kind` for [task colors](task-insights.md#filters-and-colors).
Custom kinds are valid. A missing kind is neutral. `cache: "hit"`
indicates a very light gray replay. Filters do not change this mapping.
Each edge has `from` and `to` task IDs. The page limit
(default 100, maximum 500) applies separately to nodes and edges. Append
both lists in order. Edges can reference nodes on other pages. `empty`
is `no_path`, `no_matches` or `null`. Increase depth for `no_path` or
clear filters for `no_matches`.

To continue the frozen result, send only:

```json
{"requestId":"q2","limit":100,"viewId":"VIEW","cursor":"NEXT"}
```

Replace `VIEW` and `NEXT` with `viewId` and `next` from the last page.
Stop at `next:null`. For changes from a complete view of the same run,
add `previousViewId` beside `query`. The reply adds `previousViewId`,
`removedNodes` (IDs) and `removedEdges` (edges). Upsert returned nodes
and edges and delete removals only on that base. Apply all pages together.

Use a unique `requestId` per page. Send `{"requestId":"q1"}` to
`POST /api/cancel` to stop that pending query. Expect `{cancelled:true}`
if found. Ignore late replies. On HTTP 409 refresh the query without a
cursor or delta base. On HTTP 429 retry later. Reduce the request on
HTTP 413. Limit JSON requests to 64 KiB.

### Time range

For [waterfall focus](task-insights.md#focus-a-time-range), add
`"timeRange":{"startMs":2000,"endMs":4000}` inside `query`. This
selects tasks with an attempt that overlaps the interval from 2 seconds
up to but not including 4 seconds. Omit `timeRange` for the full run.
Omit it for **Logs**.

Require both fields as nonnegative integer milliseconds from run start.
Reject `null`, extra fields and an end at or before the start. Correct
the interval or omit it. A closed attempt must have positive duration,
start before the range ends and end after the range starts. An open
attempt must start before the range ends. Count cache replay and retries.

Combine the range with all filters before pagination. Return all attempts
for each matching task with their original `worker` numbers. A new
interval needs a full query, not the previous view's cursor.

## Local limits

Use up to 100000 tasks and 1000000 edges per snapshot. The graph JSON
and attempt metadata each have a 64 MiB limit. Use up to 32 filters and
request IDs of 1 through 128 bytes. Each response has an 8 MiB limit.
Use a smaller page or `?attempts=0` on a large run. Keep at most eight
views. Views expire after five minutes of inactivity.

The graph pool uses at most four workers. It leaves one logical processor
free when possible. Set `RAYON_NUM_THREADS` to a smaller positive value
to reduce the worker count. One graph query runs at a time. The queue
holds up to eight more. History and cancellation use separate workers.

## Local HTTP measurements

Run `cargo test --release -p yeti-task --test task_02_server -- --nocapture`.
The [server tests](https://github.com/HaasStefan/yeti/blob/main/packages/task/tests/task_02_server.rs) exercise
the [Rust service](https://github.com/HaasStefan/yeti/blob/main/packages/task/src/task_02_server.rs) through its
loopback URL. `task_02_project_history_events_and_logs` checks project
scope, event replay and log boundaries. `task_02_diamond_frozen_pages_filters_and_delta`
checks a shared branch and a live update between pages.

On an Apple M2 Max (12 logical processors, 32 GiB, Rust 1.99.1),
`task_02_large_dag_serial_oracle_and_cancellation` matched the serial
traversal on every page at both worker limits. The run had 100000 tasks,
159999 edges, a chain of 10000 tasks, a layer of 20000 tasks and no
attempts. The first page contained 100 nodes and 100 edges (19154 JSON
bytes). Times in milliseconds include a new connection, request, reply
and client JSON parsing. They do not include browser rendering.

| Worker limit | Cold p50 / p95 | Warm p50 / p95 | Cancel p95 | Highest sampled server RSS (KiB) |
| --- | --- | --- | --- | --- |
| 1 | 75.74 / 103.35 | 3.48 / 3.82 | 0.85 | 184400 |
| 4 | 76.18 / 100.39 | 3.09 / 3.42 | 0.96 | 184544 |

Cold times cover the first query in each of 20 new processes. They
include index creation, not process startup or a cold OS file cache.
Warm values are the medians of each process's 50th and 95th percentiles
over 20 more queries. Cancellation covers an immediate stop request on
a warm index through receipt of the cancelled reply. Sampled resident
set size (RSS) used `ps` with a 20 ms pause between samples. This can
miss peaks. Browser latency, cold cancellation, guest performance and
concurrent build impact were not measured here.
