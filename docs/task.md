# Yeti Task

Run two tasks in a Yeti worktree and reuse the results in another.
The local engine runs in a NixOS guest. See the
[tested configurations](feature-map.md#yeti-task) and
[file access limits](specs/task-observation.md#initial-implementation-limits).

## Define two tasks

Start in a trusted Git repository with `README.md` and no `lines.txt`.
Create `.yeti/task.json` at the root:

```json
{"version":1,"project":"readme"}
```

The project name selects the guest's local cache and history.
Keep [settings](specs/task-runtime.md#settings-and-graph) in JSON.
Write the task graph in `.yeti/tasks.ts`:

```ts
export default ({ graph, task }) => graph([
  task({
    id: "count",
    kind: "build",
    command: ["sh", "-ec", "wc -l < README.md > lines.txt"]
  }),
  task({ id: "show", kind: "report", deps: ["count"], command: ["cat", "lines.txt"] })
])
```

`show` reads the line count that `count` writes. List that dependency
in `deps`, not the files. Review the TypeScript first. `graph` and
`run` execute it before file observation starts.

## Run from the host

Build the [native client](containers.md#build-the-native-client) and
[guest image](containers.md#build-the-guest-image) from the same Yeti
revision with Task. [Set `YETI_IMAGE_DIR`](containers.md#extract-the-image).
Commit both `.yeti` files. From the project checkout, start a new
virtual machine (VM):

```sh
yeti up
yeti vm -- create repo main fix
yeti exec fix -- yeti task graph
yeti exec fix -- yeti task run show
```

Expect `fix` to be `ready`. The graph lists both IDs. `count` runs
before `show`. Omit `show` to run the whole graph.

**Read both replies.** A successful `yeti exec` does not mean the task
passed. Check `data.exit_code` and parse `data.stdout` as JSON. In the
Task reply, save `data.runId` and check `data.attempts[].cache`:

| Value | Meaning |
| --- | --- |
| `miss` | Yeti ran the command. |
| `hit` | Yeti reused the result and skipped the command. |
| `bypass` | Yeti disabled the cache for this run. |

To check reuse in a clean worktree, run:

```sh
yeti vm -- create repo main check
yeti exec check -- yeti task run show
```

With unchanged inputs, expect two hits and a separate `lines.txt` in `check`.
Yeti's [own repository checks](specs/factory.md#repository-check-results)
used the same two-worktree pattern. Editing a Rust source file reran
`rust:fmt` but reused `dashboard:test`.

## Inspect a run

```sh
yeti exec fix -- yeti task history --limit 5
yeti exec fix -- yeti task inspect RUN
yeti exec fix -- yeti task logs RUN
```

Replace `RUN` with an ID from `data.runs[].id`. `inspect` shows the
saved graph, attempts and events. In the first run's logs, look for
the line count in `stdout` for `show`. A hit produces no new output.

For older runs, pass `nextBefore` to `history --before`. For more
events or logs, pass that command's `nextAfter` to `--after`. Stop at
`null`. Use `--limit` from 1 to 100. `yeti exec` limits replies to
1 MiB and commands to five minutes.

## Open the dashboard

On the host, with the VM running:

```sh
yeti dashboard fix
```

Open `data.url` in a host browser. The dashboard serves its logo and
fonts locally. Keep the client running. Press Ctrl+C to stop it.
The [host connection](specs/task-insights.md#host-results) passed checks
on Linux, macOS and Windows.

The dashboard follows your system theme until you choose light or dark.
Switching themes keeps your place. The browser remembers your choice
for that address and port if local storage is available.

**Inside the NixOS guest**, `yeti task serve --port 0` in the worktree
prints a guest-only URL. For host access, use
[`yeti dashboard`](specs/task-api.md#guest-forwarding), not `yeti exec`.

The dashboard has three tabs: **Waterfall**, **Workers** and **Logs**.
In **Waterfall**, select `show` and choose
[**Dependencies**](specs/task-insights.md#graph-inspector). Expect one
edge from `count` to `show`. Each node shows the name, state and duration
as text. Choose **Back** to return to the same point in the run.

Open [**Logs**](specs/task-insights.md#logs) for plain text output
grouped by task and attempt. In the first run, look for the line count
under `show` in `stdout`. A replay shows saved output or a note if
none exists. Page through `stdout` and `stderr` separately. Choose
**Refresh** for new output. The inspector's **Logs** action opens one attempt.
Choose **All tasks** to return to all matching tasks.

### Read the timeline

Each bar represents one attempt. Select it to read its logs. A
[curve](specs/task-insights.md#retries) links the outlined failure
to its solid retry. Hover over or focus either bar to highlight
both without changing your selection.

The task's [declared `kind`](specs/task-insights.md#filters-and-colors)
sets its color in both waterfalls, the graph and the inspector. Custom
kinds such as `report` keep their color across runs. A missing kind is
neutral. Failures and retries keep the task color. Cache replay is
solid very light gray. Filter by `kind:build` to see only `count`.

Switch to [**Workers**](specs/task-insights.md#workers) to see which
tasks ran together. Four concurrent `lint` tasks occupy four lanes
with the same color. A lane is not a CPU or thread.

Drag across the [overview](specs/task-insights.md#waterfall-controls)
to zoom. Drag an end to resize or the middle to pan. Choose **Reset**
for the full run. Move the cursor or focus the time axis and use the
arrow keys to inspect active attempts and readings at the same time.

Scroll the rows to see more tasks. The [charts](specs/task-insights.md#resource-charts)
and overview stay below the list. The charts show CPU use in cores
and memory in MiB. Gray, green and red indicate low, middle and high
values on each scale, not budget limits.

- **Guest** shows the whole VM, including idle time and cache replay.
  Readings start about 150 ms apart. Longer runs use wider intervals.
  The [cache-only check](specs/task-insights.md#guest-results) recorded
  guest use without command samples. If sampling stops, check `data.warnings`
  or the `guestResourceUnavailable` event in `inspect`.
- **Tasks** shows visible commands in older runs. Known idle time
  shows zero task use. Missing readings during execution are unavailable.
  Per-attempt measurements appear after the command ends. A replay
  has no command measurements.

## Clear the local cache

```sh
yeti exec fix -- yeti task cache clear
```

This clears results for `readme` across worktrees. It keeps worktree
files, SQLite history, logs, resource measurements and output ownership.
Check `entries`, `reclaimedBytes`, `skipped` and `failures`. If `busy`,
wait for the run to finish. Fix file errors before retrying. Do not
delete the database.

## Command discovery and errors

```sh
yeti exec fix -- yeti task help
yeti exec fix -- yeti task schema
```

`help` lists syntax, examples and which commands make changes. `schema`
adds [requests and replies](/schemas/task-cli-v1.schema.json),
[settings](/schemas/task-v1.schema.json), the
[graph](/schemas/task-graph-v1.schema.json) and exit codes. On failure,
read `error`, `message`, `action` and `retry` in the Task reply.
If the host lost the reply, check history before repeating a run.

- **Missing dependency or two writers:** Add the prerequisite to `deps`
  or give the output one writer. `--warn-missing` and `--warn-double-write`
  on `run` disable both cache lookup and publication for the entire run.
- **Incomplete observation:** Check `yeti-fspyd` in the guest. Use regular
  files and directories, not links. Commands have no network or `/proc`.
  Inspect partial writes before retrying. See the
  [observer limits](specs/task-observation.md#initial-implementation-limits).
- **Unexpected reuse:** Check `data.conditional`. A task with
  [input exceptions](specs/task.md#exceptions) and its dependents can
  reuse a result even when an excluded value changes.
