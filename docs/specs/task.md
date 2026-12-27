# TASK-01: Yeti Task

[Feature map](../feature-map.md) · Blocked · [#19](https://github.com/HaasStefan/yeti/issues/19)

This is a proposal. Do not start implementation until both Yeti Worktrees
([#14](https://github.com/HaasStefan/yeti/issues/14)) and Yeti Containers
([#20](https://github.com/HaasStefan/yeti/issues/20)) are complete.

Run the Rust build engine and its local cache server only in the Linux
guest of a [repository environment](containers.md#repository-environments).
Windows, macOS and Linux hosts use the native client.

## Task graph

The task graph is the only source of truth for execution. A custom
resolver reads repository data. A domain-specific language (DSL) lets
authors construct tasks and edges directly. Both are TypeScript code
that produces the same graph. Neither is a configuration format.

Use JSON under `.yeti/` for Yeti settings, not TOML. Validate the JSON
against versioned JSON Schemas from this repository. Reject unknown
versions and invalid settings before execution. Report the failing field
and the expected value.

Resolve the graph for the current checkout before cache lookup. Give each
task a stable ID, command, arguments, working directory and environment.
An edge from A to B means B needs A. Run the requested tasks and all
their predecessors. Reject duplicate IDs, unknown tasks and cycles.
Show the offending IDs or cycle. Do not infer edges from execution order.
Authors need not list input or output files.

## File observation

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

Check accesses across the whole run, including records from cached tasks.
If one task reads or probes another task's output, require a graph path
from writer to reader. Include changes to a directory listing. Reject
two writers to the same path, even if their bytes match. Check both
rules regardless of which task finishes first. Report both IDs, the path
and the operations. Ask the author to add the dependency or assign one
writer. Do not publish results until all checks pass.

By default, either violation fails the build. JSON settings or an explicit
command-line option can reduce either error to a warning. If either rule
is in warning mode, disable cache lookup and publication for the entire
run **before** the first task, even if no violation occurs.

## Exceptions

A hermetic task can use only controlled inputs. By default, check all
variables passed to the process. Distinguish unset and empty values.
Do not log values. Kernel events cannot identify every environment
variable that a process reads from memory.

For speed, let users explicitly exclude named variables or paths that
match a glob (a file name pattern) from fingerprinting. Show the active
exceptions. Keep access checks. Skip cache lookup and publication for
these tasks and their dependents. Do not reuse results that depend on
uncontrolled inputs, such as an untracked network response.

Open question: Does an inverted pattern select the exceptions or the
inputs to keep? Reject ambiguous patterns until this rule is specified.

## Local cache

Use a Rust server with SQLite for local cache records and task history.
Share results across private worktrees in the same repository environment.
A fingerprint is a digest of task inputs. Use two phases, as in BuildXL:

1. Compute a **weak fingerprint** from the task definition, dependencies,
   tools, platform, effective environment and policy version. Use it to
   find candidate sets of observed paths. A match is not a hit.
2. For each candidate, check the same observations in the current private
   view after all predecessors succeed. Combine the weak fingerprint,
   paths, operations and current results into a **strong fingerprint**.
   Include file contents, relevant metadata, link targets, absent paths
   and directory entries. Require an exact match. Verify the stored
   changes against their digests before reuse.

On a miss, run the task. Save both fingerprints, observations and final
changes together only after success. Use the input state before the
task's own writes. Reject reuse if inputs change during validation or
execution. Treat missing or corrupt cache data as a miss.

On a hit, skip the command. Replay the recorded changes, including modes,
links and deletions, only in the private view. Never overwrite unrelated
edits. On a conflict or interruption, discard the staged changes and
report the affected paths. Do not release dependent tasks.

For example, a bundler lists `src/` and looks for `local.json`. Adding
`src/new.ts` or creating the absent `local.json` invalidates that entry,
even if the command and all previously read files stay the same.

Remote pull, push and synchronization over gRPC or a similar low-latency
transport belong to [Yeti CI (#18)](https://github.com/HaasStefan/yeti/issues/18),
not the initial engine.

## Scheduling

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

Minimize predicted time to finish the graph. Among equal plans, prefer
fewer predicted retries, then higher priority, then ascending task ID.
Replan on completion or resource pressure. On a confirmed resource
failure, discard partial work and retry at most once with a larger
reservation if it fits. Otherwise report the limiting resource. Do not
retry command errors or start dependents of a failed task.

## Schedule verification

Model-check the scheduler's decisions for all acyclic graphs of up to
four tasks. Use two CPU units, two memory units and two slots. Give each
task one or two units of each resource. Explore completion orders, cache
hits, failures and retries. Check precedence, reservation limits, release
on every exit and the retry bound. Save a failing trace for each defect.

For the same bounds, assume fixed durations of one or two ticks, known
demand, no interruptions, no hits and no failures. Start tasks on whole
ticks. Compare the scheduler with an independent exhaustive search of
legal schedules, including idle slots. Stop the search at the finish time
of a serial run. Require the same minimum finish time as the search.
Check tie order on repeated runs. This does not prove optimality for
unknown durations or changing resource use.

## Acceptance checks

Use real JavaScript, TypeScript, Angular and React repositories and
polyglot repositories that build both native code and JavaScript. Pin
tools and dependencies. Run each build and its tests in the guest.

- Compare a clean run without cache reuse with a cold run, a repeat run
  and a run in another private worktree. Require identical output bytes,
  modes and test results. Verify hits skip commands and preserve isolation.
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
