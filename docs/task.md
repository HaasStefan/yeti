# Yeti Task

Run two tasks in a Yeti worktree and reuse the results in another.
**In progress:** [guest checks are pending](feature-map.md#yeti-task).
The examples show expected results.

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
  task({ id: "count", command: ["sh", "-ec", "wc -l < README.md > lines.txt"] }),
  task({ id: "show", deps: ["count"], command: ["cat", "lines.txt"] })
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

**Inside the NixOS guest**, `yeti task serve --port 0` in the worktree
prints a guest-only URL. For host access, use
[`yeti dashboard`](specs/task-api.md#guest-forwarding), not `yeti exec`.

The [task graph](specs/task-insights.md#graph-inspector) shows one edge
from `count` to `show`. Each node shows the name, state and duration
as text, without icons. Select `show` to compare the runs. Expect a
command in the first run and a cache replay in the second.

Use the task waterfall to follow a task and its retries. Switch to
[**Workers**](specs/task-insights.md#workers) to see which tasks ran
together. Four concurrent `lint` tasks occupy four lanes with the same
color by default. The lanes show overlap, not CPU or thread identity.

Below either waterfall, expect two [line charts](specs/task-insights.md#resource-charts)
on the same time axis: CPU use in cores and current memory in MiB.
The guest samples about every 150 ms and keeps up to 256 points per
attempt, including the start and end. Points appear **after the command
ends**. A gap means no measurement, not zero use. A replay has no
samples. Older runs may show only total CPU time and peak memory as text.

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
