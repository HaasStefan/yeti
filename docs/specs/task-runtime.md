# TASK-01: Task execution interface v1

[Feature map](../feature-map.md) · Implemented · [#19](https://github.com/HaasStefan/yeti/issues/19) · [#28](https://github.com/HaasStefan/yeti/issues/28)

This contract connects the [local engine](task.md) to
[run history](task-insights.md). It specifies expected behavior, not
verified results. Use JSON with case-sensitive field names. Reject unknown
fields and versions before execution. Identify the field and expected value.

## Settings and graph

`.yeti/task.json` requires `version` and `project`. For example:

```json
{"version":1,"project":"web-app"}
```

This selects the `web-app` trust boundary. Share results and history only
within the same project and repository environment. Use a project slug
that matches `^[a-z0-9][a-z0-9_-]{0,63}$`. The defaults are `cpu: 2`,
`memoryMiB: 2048`, `maxParallelism: 2`, `maxRetries: 1`,
`missingDependency: "error"` and `doubleWrite: "error"`. Use positive
integer capacities and a nonnegative retry count. Either policy can be
`"warn"`. A warning policy disables cache lookup and publication for the
entire run.

Reject symbolic links at `.yeti`, `.yeti/task.json` and `.yeti/tasks.ts`.
`.yeti/tasks.ts` exports a graph or a resolver as its default export.
The resolver returns the same graph format. For example:

```json
{"version":1,"tasks":[{"id":"web:test","name":"Test web","command":["npm","test"]}]}
```

This defines one task. A resolved task requires `id`, `name` and `command`.
Use an ID that matches `^[A-Za-z0-9_@][A-Za-z0-9_@.:/+\-]*$` and a nonblank
name. The TypeScript `task()` helper uses the ID if the author omits the
name. Use nonblank names, packages, kinds, tags, label keys and label
values. Reject Unicode control characters in these fields. Normalize
them to Unicode Normalization Form C (NFC). The first command element
is the executable. The rest are arguments. `deps` lists
prerequisite IDs. Reject duplicate IDs, unknown prerequisites and cycles.
Use `cwd: "."` for the workspace root. Use workspace-relative guest paths
without `..` for working directories and observed inputs and outputs.
`cwd` must name an existing directory. Reject drive prefixes, backslashes
and symbolic links in any component of `cwd`.

`deps`, `tags`, `ignoreEnv` and `ignorePaths` default to empty string
lists. `env` and `labels` default to empty string maps. Environment names
must match `^[A-Za-z_][A-Za-z0-9_]*$`. `package` and `kind` are optional
strings. `cpu` and `memoryMiB` are optional positive integer reservations.
Omit these four optional fields or use `null` when unset. The scheduler
checks reservations against guest capacity.
`weight` defaults to 1 and must be positive.
`priority` defaults to 0 and can be negative. Sort tasks by ID, sort and
deduplicate tags, and sort map keys. Never expose environment values in
replies, logs or history.

## Guest commands

Use deterministic JSON for commands and queries. Keep task output separate
from the CLI reply. Report the cause and corrective action on failure.
If a run fails, keep its generated ID and `yeti task logs RUN` command
intact. Redact environment values in diagnostic details and saved streams,
not in the generated ID, recovery command or observer code (`TASK-04`).

| `yeti task` command | Expected result |
| --- | --- |
| `graph` | Resolve and validate the checkout graph. |
| `run [TASK...] [--warn-missing] [--warn-double-write]` | Run the selected IDs and their prerequisites, or all tasks if omitted. Each flag sets the corresponding warning policy for this run. |
| `history [--limit N] [--before RUN]` | List runs for this project. |
| `inspect RUN [--limit N] [--after SEQUENCE]` | Show the saved graph, attempts and events. |
| `logs RUN [--limit N] [--after TASK:ATTEMPT]` | Read the saved output streams. |
| `cache clear` | Clear unused results. Keep history and writer evidence. |
| `serve [--port N]` | Serve the local dashboard on guest loopback. |
| `help` | List syntax, examples and mutation flags. |
| `schema` | Describe the versioned JSON interface. |

## Records

Run timestamps use milliseconds since the Unix epoch. Attempt spans and
event times use milliseconds since run start. States are `running`,
`succeeded`, `failed` and `interrupted`. Cache decisions are `hit`,
`miss` and `bypass`. `?` marks a value that can be absent or null.

| Record | Fields |
| --- | --- |
| Run | `id`, `project`, `revision`, `state`, `startedMs`, `finishedMs?`, `graph` |
| Attempt | `runId`, `taskId`, `attempt`, `state`, `startMs`, `endMs?`, `cpuMs`, `peakKiB`, `cache`, `reason?`, `exitCode?`, `stdout`, `stderr` |
| Event | `sequence`, `runId`, `taskId?`, `attempt?`, `elapsedMs`, `kind`, `data` |
| Scheduling history | `durationMs`, `cpuMs`, `peakKiB`, `failures`, `pressureMiB` |
| Observation | `path`, `kind`, `digest?` |

Identify an attempt by run ID, task ID and attempt number. Order events
by sequence within a run. Observation kinds are `read`, `metadata`,
`absent`, `enumerate`, `write` and `delete`. A denied operation is not
an absent path. Stop if observation is incomplete.

Enable [guest measurements](task-insights.md#measurements) only on
Linux with the guest marker and agent user and group IDs of 1001.
The engine reads `/proc/stat` and `/proc/meminfo` outside the command's
private view. Do not mount `/proc` for the command. For `guestResource` events,
set `taskId` and `attempt` to `null`.
Record `elapsedMs` from 0 to `finishedMs - startedMs`. `data.cpuMs`
is cumulative busy CPU time in milliseconds since the first reading.
Count user, nice, system, IRQ and soft IRQ time once. Exclude idle,
I/O wait and steal time. `data.memoryKiB` is `MemTotal` minus
`MemAvailable` in KiB. Record both endpoints, even for cache-only runs.
Equal timestamps give no CPU rate. On a sampling error, record
`guestResourceUnavailable` with `data.reason`. Include the reason
in `warnings` on a successful run. Never invent a final reading.
Keep each attempt's `resource` points and final `sample` for its own
details. Older runs can lack guest data.

For a confirmed memory failure, record a `resourceFailure` event for the
attempt. Its `data` contains the actual reservation, `cpu` and `memoryMiB`.
Use the largest failed memory reservation across comparable attempts as
`pressureMiB`, even if a retry succeeds. Use zero if no evidence exists
or an older record omits this field. Do not infer pressure from log text.
Limit extra memory for later attempts to the available guest capacity.
