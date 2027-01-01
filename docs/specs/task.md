# TASK-01: Yeti Task

[Feature map](../feature-map.md) · Implemented · [#19](https://github.com/HaasStefan/yeti/issues/19) · [Merged in #44](https://github.com/HaasStefan/yeti/pull/44)

This specification defines the local engine. See the [Task guide](../task.md)
for commands and the [v1 interface](task-runtime.md) for settings and
records. The [Task checks](https://github.com/HaasStefan/yeti/actions/runs/52174691230)
passed independently at `56c5645`. They cover the bounded scheduler model,
pinned fixtures and [Yeti's repository checks](factory.md#fact-02-repository-checks),
not every acceptance case below. [Yeti CI](ci.md) is separate.

Run the Rust build engine and its local cache only in the Linux
guest of a [repository environment](containers.md#repository-environments).
Windows, macOS and Linux hosts use the native client.

## Task graph

**TASK-03** · [#39](https://github.com/HaasStefan/yeti/issues/39) ·
[Settings and graph](task-runtime.md#settings-and-graph)

The task graph is the only source of truth for execution. A custom
resolver reads repository data. A domain-specific language (DSL) lets
authors construct tasks and edges directly. Both are TypeScript code
that produces the same graph. Neither is a configuration format.

Use JSON under `.yeti/` for Yeti settings, not TOML. Validate the JSON
against the [settings schema](/schemas/task-v1.schema.json). Validate
the result of `.yeti/tasks.ts` against the
[graph schema](/schemas/task-graph-v1.schema.json). Reject unknown
versions and invalid settings before execution. Report the failing field
and the expected value.

Resolve the graph for the current checkout before cache lookup. Give each
task a stable ID, command, arguments, working directory and environment.
An edge from A to B means B needs A. Run the requested tasks and all
their predecessors. Reject duplicate IDs, unknown tasks and cycles.
Show the offending IDs or cycle. Do not infer edges from execution order.
Authors need not list input or output files.

The guest commands `yeti task help` and `yeti task schema` must work
without a checkout. Include command syntax, examples, mutation flags,
request and reply schemas, exit codes and recovery actions in the
catalog. Keep it consistent with the [CLI schema](/schemas/task-cli-v1.schema.json).
`graph` and `run` execute trusted TypeScript before task observation.
Omit command arguments and environment values from graph replies.

Give each task a private mount namespace (its own view of mounts). Mount
its worktree at a common guest path, for example `/workspace`. Record
working directories and observed repository paths relative to that root.
Set `PWD` and other path variables from the guest view. Keep the effective
root and any other visible absolute paths in the fingerprint. Never
rewrite paths embedded in arguments, file contents or cached outputs to
force a match.

## Graph metadata

Give each node a human-readable name in addition to its stable task ID.
TypeScript resolvers and the DSL can also set the package, kind, tags
and user-defined labels (a map of string keys to string values). Use
these fields to filter tasks. Only the declared `kind` sets the
[task color](task-insights.md#filters-and-colors). If `kind` is absent,
use a neutral accent. Show cache replay in solid very light gray.

Store normalized metadata in each run's versioned SQLite graph snapshot.
Sort and deduplicate tags. Sort labels by key. Exclude secrets. Record
status and resource measurements separately for each attempt. Keep
descriptions separate from commands and scheduling controls. Never use
descriptive fields in cache keys or scheduling decisions.

## File observation

**TASK-04** · [#38](https://github.com/HaasStefan/yeti/issues/38) ·
[Guest boundary and limits](task-observation.md)

Start `fspy` before the command. Use [Aya](https://github.com/aya-rs/aya)
to observe Linux kernel events with eBPF. Attribute each access to a task,
including accesses by descendants until the last process exits. Resolve
relative paths, links and open file descriptors in the task's view.
Record reads, metadata checks, absent paths, directory listings and
changes such as writes, renames and deletions. Record results, not just
attempts. Distinguish an absent file from a denied read.

Stop the build if `fspy` cannot attach or cannot account for every
access. This includes lost events and unknown owners. Discard staged
results. Report the cause and require a new run with complete observation.
This is separate from the [optional OBS-01 diagnostic](observation.md#experiment).

Keep an index of observed writers by worktree and path for the entire
resolved graph, not just the requested tasks and their predecessors.
Include prior runs and verified replays in this worktree. Share reusable
results across worktrees, not ownership of their files. Retain writer
evidence when clearing cached outputs. Retire an obsolete claim only
when the output is absent. Check live and cached reads, probes and
directory listings against this index before accepting results. Recheck
earlier accesses as new writes appear.

When another task reads or probes an output, require a graph path from
the known writer to that task. Include writes that change a listing.
Reject two writers to the same path, even if their bytes match. Report
both IDs, the path and the operations. Ask the author to add the dependency
or assign one writer. Do not publish results until all checks pass.

By default, either violation fails the build. JSON settings or an explicit
command-line option can reduce either error to a warning. If either rule
is in warning mode, disable cache lookup and publication for the entire
run **before** the first task, even if no violation occurs.

A read alone cannot identify a writer that has never run. Check writer
records against the producer's execution settings, inputs, environment
and output digests. If a suspected generated input has unknown, stale or
incompatible records, stop even in warning mode. For example, a recorded
output whose producer left the graph is not source. Refuse reuse, report
the path and request a clean build to establish ownership.

## Exceptions

A hermetic task can use only controlled inputs. By default, check all
variables passed to the process. Distinguish unset and empty values.
Do not log values. Kernel events cannot identify every environment
variable that a process reads from memory.

For speed, users can assert that specific environment variables or paths
matching a glob (a file name pattern) cannot affect results. Omit only
those variable values and matched file contents from fingerprints. Still
observe accesses and check dependencies and writers. A wrong assertion
can cause a stale hit.

Show the active exceptions. Label reuse **conditional** for the task and
all its dependents. Include the normalized policy and inherited exceptions
in their cache keys. Reuse only under the same policy. Never mix conditional
and strict entries. Warning mode still disables all hits and publication.
Do not reuse results with other uncontrolled inputs, such as network
responses.

`ignoreEnv` lists variable names. `ignorePaths` lists exceptions relative
to the workspace root. `*` does not cross a directory separator. Reject
inverted patterns that start with `!`. For example, `logs/*.txt` selects
`logs/build.txt` but not `logs/web/build.txt`. Do not ignore the prior
contents of a file the task replaces.

## Local cache

**TASK-05** · [#37](https://github.com/HaasStefan/yeti/issues/37) ·
[Run records](task-runtime.md#records) · [Cache clearing](task-insights.md#clear-local-cache)

Use SQLite for local cache records and task history. The Rust engine
accesses the store directly. It does not require a running dashboard.
Share results only within one project in one repository environment.
A fingerprint is a digest of task inputs. Use two phases, as in BuildXL:

1. Compute a **weak fingerprint** from the task ID, command, arguments,
   working directory, dependencies, tools, platform, guest root, included
   environment values, resource overrides and versioned
   [exception policy](#exceptions).
   Use it to find candidate sets of observed paths. A match is not a hit.
2. For each candidate, check the same observations in the current private
   view after all predecessors succeed. Combine the weak fingerprint,
   paths, operations and current results into a **strong fingerprint**.
   Check file contents, relevant file metadata, link targets, absent paths
   and directory entries under that policy. Require an exact match.
   Verify the stored changes against their digests before reuse.

On a miss, run the task. Save both fingerprints, observations and final
changes together only after success. Use the input state before the
task's own writes. Reject reuse if inputs change during validation or
execution. Treat missing or corrupt cache data as a miss.

On a hit, skip the command. Replay the recorded changes, including modes,
links and deletions, only in the private view. Never overwrite unrelated
edits. If a file differs from the expected input, do not replace it
unless it matches the latest verified output of this task in this view.
On a conflict or interruption, discard the staged changes and
report the affected paths. Do not release dependent tasks.

The initial guest supports regular files and directories, not links.
Do not assume a failed command or a stopped process leaves a clean
worktree. Inspect the changes before another run. See the
[observation limits](task-observation.md#initial-implementation-limits).

For example, a bundler lists `src/` and looks for `local.json`. Adding
`src/new.ts` or creating the absent `local.json` invalidates that entry,
even if the command and all previously read files stay the same.

## Local run history

The initial engine must store run logs and metadata in SQLite. Show
current and past runs in a local web dashboard. Let users clear local
cache entries without losing history or disrupting active runs. See
[Task insights](task-insights.md) for the checks and recovery rules.

## Scheduling

**TASK-06** · [#40](https://github.com/HaasStefan/yeti/issues/40)

Record elapsed time, CPU use, peak memory, outcome and retries per task
attempt in SQLite. Use comparable runs of the same task, tools and guest
to estimate demand. Reserve conservative defaults for unknown tasks.
Estimates are not limits.

Start a task only after all predecessors succeed. Fit concurrent CPU and
memory reservations within the available guest budgets. Enforce actual
limits in Linux. Respect user limits on parallelism. Allow task weights
to adjust reservations and priority to order equal choices. No override
can bypass a hard limit. Reject impossible reservations with the required
and available capacity.

For an unknown task, reserve half of each budget, rounded up. Allow
25% above the measured memory peak. Apply `weight` to CPU and memory.
For inferred memory, reserve at least twice the largest confirmed
failed memory reservation. Cap estimates at the budget. Reject explicit
requests that exceed it after weighting.

Minimize predicted time to finish the graph. Among equal plans, prefer
lower retry risk, then higher priority, then ascending task ID.
After a confirmed memory failure, retry only if a larger memory
reservation fits and the task is safe to repeat. Otherwise report the
limiting resource.
Set `maxRetries` to 1 by default. Set it to 0 to disable retries. Do not
retry partial writes or command errors. Do not start dependents of a
failed task.

The current scheduler searches for the shortest predicted schedule
with up to four tasks left. It uses past failures and retries to estimate
the risk of running tasks together. For larger sets, it considers the
longest remaining chain first and fills spare capacity with ready tasks.
This is a heuristic, not a guarantee of the shortest build. The engine
waits for the current batch before it starts more commands. This keeps
[input capture](task-observation.md#initial-implementation-limits)
separate from writes but can leave capacity idle.

## Schedule verification

These are test bounds, not product limits. Model-check the
scheduler for all acyclic graphs of up to four tasks. Allow one retry
per task, two CPU units, two memory units and two slots. Give each task
one or two units of each resource. Explore completion orders, cache hits,
failures and retries. Check precedence, reservation limits, release on
every exit and the retry bound. Save a failing trace for each defect.

For the same bounds, assume fixed durations of one or two ticks, known
demand, no interruptions, no hits and no failures. Start tasks on whole
ticks. Compare the scheduler with an independent exhaustive search of
legal schedules, including idle slots. Stop the search at the finish time
of a serial run. Require the same minimum finish time as the search.
Check tie order on repeated runs. This does not prove optimality for
unknown durations or changing resource use.

The [Rust release tests](https://github.com/HaasStefan/yeti/actions/runs/52174691230/job/161337783543)
passed at `56c5645`. They visited 2,524,365 safety
states and compared 2,237,129 schedules with the independent optimum.
These results cover the scheduler, not guest execution or the engine's
batch timing.

```sh
cargo test --release --locked -p yeti-task --test task_06_schedule task_06_exhaustive -- --nocapture
```

Expect `task_06_exhaustive_small` and `task_06_exhaustive_four` to pass.
On the Linux builder, `nix build --no-update-lock-file --no-link -L .#task_06_schedule`
runs the same checks.

## Acceptance checks

**TASK-07** · [#41](https://github.com/HaasStefan/yeti/issues/41) ·
[Repository fixtures and test commands](task-fixtures.md)

Use real JavaScript, TypeScript, Angular and React repositories and
polyglot repositories that build both native code and JavaScript. Pin
tools and dependencies. Run each build and its tests in the guest.

- Add only the `ts` tag to `web:compile`. Filter by that tag in both
  waterfalls and **Logs**. Expect a match only in the new run. With
  the same inputs and resource history, expect unchanged cache keys,
  scheduling decisions and task type color.
- Compare a clean run without cache reuse with a cold run, a repeat run
  and a second worktree at a different host mount path. With the same
  guest path, expect hits and identical bytes, modes and test results.
  Verify that hits skip commands and preserve isolation. Embed `PWD` in
  an output. Change the guest path and expect a miss.
- Run a generator. Request only its consumer without the edge. Expect
  a missing dependency error even if the generator did not run this time.
  Make its writer record stale and verify that reuse stops.
- Exclude a log level variable and diagnostic files selected by a glob.
  Change only the value and file contents. Expect conditional hits for
  the task and its dependent. Remove the policy. Neither may use those
  entries.
- Change a child process input, an absent path, a listing, an environment
  value and a tool separately. Compare each rebuild with a clean control.
  Verify unaffected independent tasks still hit.
- Test invalid graphs, missing edges, double writes, lost events and
  interrupted replay. Check the diagnostics and recovery. Seed the cache
  before testing both warning controls and exceptions. Verify that even
  an earlier, valid task cannot get a hit in warning mode.
- Compare runs with and without history. Report time, CPU use, peak memory
  and retries. Force resource pressure and check overrides against the
  [schedule verification](#schedule-verification) rules.

## Distributed execution

**[CI-01: Yeti CI](ci.md)** · Implemented · [#18](https://github.com/HaasStefan/yeti/issues/18)

Use [`yeti ci`](../ci.md) for distributed execution and remote cache
access. `yeti task` stays local and ignores `.yeti/ci.json`. A separate
[CI guest run](ci.md#guest-results) passed all seven checks at `56c5645`.

Start one orchestrator CLI. It builds the graph once, owns scheduling
and accepts results. It assigns ready tasks to worker CLIs over gRPC.
Reserve CPU and memory for coordination. To reduce idle virtual machine
(VM) minutes, the orchestrator also runs tasks with spare capacity.
Use the same worker interface and resource limits for local work.

Match each task to a worker's installed tools, guest image, architecture,
`fspy` support and free resources. Each attempt needs a private worktree
with the same source snapshot and verified predecessor outputs. Reject
a mismatch before execution. Report the missing capability or input.

Use gRPC with mutual TLS for assignments, progress, cancellation and
result references. Transfer file contents separately. Stage outputs per attempt.
The orchestrator checks observations across workers and authorizes
publication only after the [local checks](#file-observation) pass.
Only the orchestrator can [pull, push or synchronize](ci.md#remote-cache)
approved results. Restrict access by repository, project and role.
Apply the same [fingerprint and integrity checks](#local-cache) on reuse.
Keep secrets and private logs out of shared entries. If the cache is
offline, use verified local data or rebuild. Stop if required inputs
cannot be obtained.

Give each assignment a lease, a time limit on the worker's right to
return a result. Bind it to run, task, worker and attempt IDs. Renew it
on heartbeats. Revoke it on cancellation or expiry. Accept at most one
result per task, only from the current lease. Ignore duplicate and stale
replies. A lost heartbeat does not prove the worker stopped. After expiry,
reassign only isolated, repeatable work within the retry limit. Use a new
attempt ID. Otherwise stop and report the unresolved attempt.

Emit versioned, machine-readable events for assignments, utilization,
cache decisions, retries and outcomes, including local work. Include
the IDs in each event. Give the reason and next action on errors.

**Acceptance checks:** Compare the orchestrator alone with a run using
multiple workers. Require identical outputs and respect all dependencies.
Measure the critical path (the longest chain of dependent tasks by time)
and total VM minutes. Disconnect a worker and deliver its reply after
reassignment. Verify one accepted result, no stale publication and a
diagnostic that identifies the attempt.
