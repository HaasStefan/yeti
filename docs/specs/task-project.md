# Dashboard project pages

[Feature map](../feature-map.md) · In progress · [Project API](task-api.md#project-pages)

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

Count hits, misses and bypasses over the project's retained history,
not just the selected run or server lifetime. Divide hits by hits plus
misses. For example, three hits, one miss and two bypasses give 75%.
Show no rate when there are no hits or misses. An empty cache can still
have a history.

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

## Local checks

Local Rust tests used a disposable SQLite store and the loopback API.
Two entries shared one six-byte artifact. Evicting one freed no bytes.
Evicting the remaining cache freed six bytes. The API refused stale
previews and active leases. Outside a registered guest, worktree requests
returned `unavailable`. The [named checks](../feature-map.md#yeti-task)
do not substitute for a guest run.

Chrome checks used a disposable local cache on desktop and touch screens.
Ten entries referenced 11 distinct artifacts (17.93 MiB). Evicting
`build:web` freed 4.5 MiB and kept 1.5 MiB of shared content. Evicting
the remaining nine entries left the **Workers** filter and zoom intact.

Worktrees browser checks used simulated inventory and changes on
desktop and mobile in both themes. The local Rust service returned
HTTP 503 for the unavailable daemon case. No live worktree changed.

## Acceptance checks

The [guest checks](https://github.com/HaasStefan/yeti/blob/main/nix/task_07_vm.py)
are pending. Use disposable data and the real SQLite store.

- `task_08_project_cache`: Share an artifact between two results.
  Evict one. Expect only its unshared bytes to be reclaimed.
  Verify the other entry still hits. Check a stale preview and
  refusal of foreign or unconfirmed requests.
  Check retained bytes, actual reclamation, logs and writer evidence.
  Separately test an active run, lease and failed deletion.
- `wt_03_dashboard_worktrees`: Create two worktrees at one commit.
  Edit one. Check private and shared allocations and age after restart.
  Test a second owner and repository, replacement, busy and dirty
  refusals, retention, the active tree and an offline daemon. Separately
  test recovery and unknown values on older records.
- Check both themes, keyboard and touch. Cancel each confirmation.
  Reject a foreign origin, invalid JSON and oversized requests before
  any change. Verify the run tabs still work after each operation.
