# Dashboard project pages

[Feature map](../feature-map.md) · Implemented · [Project API](task-api.md#project-pages) · [Guest results](#guest-results)

Use **Runs**, **Cache** and **Worktrees** in the sidebar. Use compact
navigation on small screens. Keep **Waterfall**, **Workers** and **Logs**
inside [Runs](task-insights.md#run-dashboard). Opening a project page
must not require a run or change its selection, filters or time range.

## TASK-08: Local cache

[#46](https://github.com/HaasStefan/yeti/issues/46) · [Local store](task.md#local-cache)

An artifact is a stored output file. Show the active Task project,
its current cache entries and the local Rust server's uptime.
Count each stored artifact once, even if several entries use it.
Label the units and distinguish stored bytes from the
amount an eviction could free. Do not infer remote service statistics.

### Decisions and active runs

Count one cache decision per task per run. Use only attempt 1 for
hits, misses and bypasses in project totals and trends. Retries do not
perform another lookup. Keep runs with no attempts in the trend with
zero counts. Divide hits by hits plus misses. Three hits, one miss and
two bypasses give 75%, even if the miss required a retry. Show no rate
when there are no hits or misses. An empty cache can still have history.

`activeRunCount` counts records marked `running`. An interrupted run
can leave such a record. Do not disable preview or eviction because of
this count. Require the exclusive project `run.lock` and check artifact
leases at both steps. With the lock free and no active lease, allow
both steps without changing or deleting the interrupted run's history.

### Eviction

Eviction removes cached results. Select entries or the whole project
cache. Preview the selection, removable bytes and shared bytes that must
stay. Require a separate confirmation. Bind it to the active project,
exact selection and previewed state. Recheck under the project lock.
Refuse stale previews, foreign or inactive projects and active builds.
Protect leased results and files still in use. Leave symbolic links,
hard links and files with mismatched digests untouched. Report each
failure. If a retained record cannot be read, skip the entire selective
eviction. Only a whole-cache eviction can remove unreferenced files.
Never remove source, worktree files, writer evidence, history, logs
or scheduling data.

Report the actual removed entries, reclaimed bytes, skips and failures.
Refresh the inventory. If a result changed or a reply was lost, check
the new inventory and preview again. Never retry a deletion automatically.

## WT-03: Worktrees

[#47](https://github.com/HaasStefan/yeti/issues/47) · [Daemon](daemon.md#wt-03-dashboard-worktrees) · [Safe removal](daemon.md#safe-removal)

Use the live guest daemon. Verify the dashboard's active worktree,
registered repository and owner. Show only that user's worktrees in
that repository. A Task project name is not a repository identity.
Never list host Git worktrees or accept a filesystem path from a client.

Show the name, base commit, state, creation age and private allocated
bytes for each worktree. Mark the current worktree. Keep the creation
time across restarts. Show unavailable values as unknown, not zero.
Use allocated 512-byte blocks, not file lengths. Count the private upper
and work directories, including private Git data, for each worktree.
Count the shared tree and objects once per base commit. Deduplicate by
device and inode. Count symbolic links without following them. Do not
scan the merged checkout or multiply shared bytes by the worktree count.

### Disk space

Show a compact donut chart for the guest filesystem at `/var/lib/yeti`.
Use its full `totalBytes` as the denominator. Compute capacity
from total blocks and `availableBytes` from blocks available to an
unprivileged user. Multiply both block counts by the filesystem
fragment size. Do not use the host disk, apparent checkout size or
free blocks reserved for the system.

Show available space, private allocations by worktree, shared bases
once and the remainder as **Other / reserved**. Subtract only known,
nonoverlapping values from the total. Show up to four of the largest
private allocations. Combine smaller worktrees in one slice. Keep
the exact private sizes in the list. Filtering rows must not change
the chart's totals, allocations or denominator.

Give each slice a text label and byte value. Make all values readable
without color or hover, with keyboard and touch in both themes. Show
a measured zero as zero. If no worktrees exist, do not draw a private
allocation. For unknown values, zero capacity or inconsistent totals,
show the known figures and explain why the breakdown is unavailable.
Do not fill in missing values, plot negative space or rescale the
parts to fit. Offer a refresh for a changing filesystem.

### Create and remove

Require an explicit create action with a name and revision. For removal,
show the target and retention choice. Confirm before sending. Recheck
the active and target worktree IDs, names, owner and repository in
the daemon under the same lock as removal. Only another verified
`ready` worktree is eligible. Refuse the active worktree, a replacement
with the same name and any worktree in recovery. Keep the
daemon's ownership, busy, change, recovery and retention checks. Do not
offer force removal. Report whether the daemon retained a copy.

After a change, refresh the list. If the daemon is unavailable, show
how to check the guest service. Do not present an empty list as success.
If the reply is lost, check the current state before another request.

## Guest results

The [KVM job](https://github.com/HaasStefan/yeti/actions/runs/52165014722/job/161306535410)
passed both project page checks on the x86-64 NixOS guest. GitHub
tested merge `160fcad751d4e3dcbbbda811db76a6ab5b49e7fe` for head
[`bbc9c7f`](https://github.com/HaasStefan/yeti/commit/bbc9c7f3faf21b242a271d8940b4d8d319bc4ed0).
These checks used the HTTP API, not a browser.

- [task_08_project_cache](https://github.com/HaasStefan/yeti/blob/bbc9c7f3faf21b242a271d8940b4d8d319bc4ed0/nix/task_07_vm.py#L477)
  recorded two hits, two misses and two bypasses across three runs.
  Reuse was 50%. Evicting `alpha` reclaimed seven bytes. The shared
  output, worktree files, history, logs and writer evidence remained.
  On the next build, `alpha` missed and `beta` hit.
- [wt_03_dashboard_worktrees](https://github.com/HaasStefan/yeti/blob/bbc9c7f3faf21b242a271d8940b4d8d319bc4ed0/nix/task_07_vm.py#L565)
  checked disk capacity and user-available space against `stat -f`.
  Private allocations and the shared base matched `du -B1`. A one-byte
  edit increased private allocation by 1,048,576 bytes in that worktree
  only. The daemon created worktrees, preserved IDs and creation times
  across restart and retained the changed file on request. It excluded
  another user's worktree. The API refused a different repository,
  the active worktree, a busy target, a stale ID and removal of changes
  without retention.

## Local checks

Local Rust tests used a disposable SQLite store and the loopback API.
Two entries shared one six-byte artifact. Evicting one freed no bytes.
Evicting the remaining cache freed six bytes. The API refused stale
previews, a held project lock and active leases. A `running` record
alone did not block eviction or change the saved history.
Outside a registered guest, worktree requests returned `unavailable`.

Chrome checks used a disposable local cache on desktop and touch screens.
In sample runs 183 to 189, first attempts gave 25 hits, 132 misses
and no bypasses (15.9% reuse). The three retries did not count.
Ten entries referenced 11 distinct artifacts (17.93 MiB). Evicting
`build:web` freed 4.5 MiB and kept 1.5 MiB of shared content. Evicting
the remaining nine entries left the **Workers** filter and zoom intact.

Worktrees browser checks used simulated inventory and changes on
desktop and mobile. The 32 GiB test disk showed 18,432 MiB available,
2,880 MiB shared, 2,618 MiB private and 8,838 MiB other or reserved.
The smaller worktrees accounted for 130 MiB of the private total.
The local Rust service returned HTTP 503 for the unavailable daemon
case. These browser checks did not change a live worktree.

## Acceptance checks

Use disposable data and the real SQLite store. The results above cover
the named cases, not every possible failure.

- `task_08_project_cache`: Share an artifact between two results.
  Evict one. Expect only its unshared bytes to be reclaimed.
  Verify the other entry still hits. Check a stale preview and
  refusal of foreign or unconfirmed requests.
  Check retained bytes, actual reclamation, logs and writer evidence.
  Separately test a held lock, an active lease and a failed deletion.
- Retry a missed task. Expect one miss in both totals and the trend.
  Leave a `running` record without a lock. Preview and evict an unused
  entry. Expect the run and its history to remain unchanged.
- `wt_03_dashboard_worktrees`: Create two worktrees at one commit.
  Edit one. Check private and shared allocations and age after restart.
  Test a second owner and repository, replacement, busy and dirty
  refusals, retention, the active tree and an offline daemon. Separately
  test recovery and unknown values on older records.
- Compare capacity and available bytes with the guest filesystem.
  Use two worktrees on one base. Check the shared slice only once.
  Filter to one row and verify the same disk denominator. Test grouped
  slices, unknown measurements, zero space available and inconsistent
  totals. Require a usable text equivalent of the chart.
- Check both themes, keyboard and touch. Cancel each confirmation.
  Reject a foreign origin, invalid JSON and oversized requests before
  any change. Verify the run tabs still work after each operation.
