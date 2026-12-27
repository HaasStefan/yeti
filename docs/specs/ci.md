# CI-01: Yeti CI

[Feature map](../feature-map.md) · Planned · [#18](https://github.com/HaasStefan/yeti/issues/18)

Start implementation only after [TASK-01](task.md) ([#19](https://github.com/HaasStefan/yeti/issues/19)).
This proposal extends [distributed execution](task.md#distributed-execution).
The commands, schema, protocol and checks below do not exist yet.

## Roles and settings

- `yeti ci orchestrate [TASK...]` starts one Rust command-line process
  in a Linux guest. It resolves and validates the full graph once, selects
  the targets and their prerequisites, schedules attempts and owns results.
  With no targets, run all tasks. With no peers, use the local worker.
- `yeti ci worker` connects to the orchestrator from another guest.
  It executes only assigned tasks. It never runs the resolver, schedules
  dependencies or publishes results. The orchestrator hosts the same
  worker in process. It needs no second local service.

Validate the committed `.yeti/ci.json` against `ci-v1.schema.json` before
opening a connection. Publish the schema from this repository with the
[Task interface](task-runtime.md).

```json
{
  "version": 1,
  "reserveCpu": 1,
  "reserveMemoryMiB": 512,
  "repeatable": ["web:test"],
  "shareable": ["web:compile"],
  "cache": "sync"
}
```

This reserves one CPU and 512 MiB for coordination. Only `web:test` can
retry after worker loss. Only `web:compile` can use the remote cache.
Require version 1 and positive integer reserves. Both task lists default
to empty. Reject unknown fields, versions, duplicate or unknown task IDs
and invalid cache modes. Report the field and expected value.

The CI runner supplies approved endpoints, trust roots and short-lived
credentials outside the checkout. Never commit them or pass them to tasks.
Use mutual TLS (client and server certificates) for all remote calls.
Authorize each call by repository, [Task project](task-runtime.md#settings-and-graph)
and role. A project name alone grants no access. Keep local views, locks,
cache and history private to this project in its repository environment.
Do not expose the Task server, SQLite database or guest observer over gRPC.

## Dispatch and leases

Start at the Task engine's `execute_batch` call. Separate one attempt from
the batch: pass a task, reservation and input references to a worker
and return measurements, observations and a staged result reference.
`Execution` alone has no output bytes. `Build::accept` currently reads
the local root. Validate against an orchestrator-owned private view
instead. Retain Task's graph checks, evidence index and final publication
step. Add a checked manifest import and export to the cache. Do not
serialize a workspace-bound `Hit` or `Pending`.

Use a versioned gRPC service, for example `yeti.ci.v1` with Rust `tonic`,
`prost` and `rustls`. Assume trusted guests and one live orchestrator.
Reject version or identity mismatches before assignment.

| Call | Contract |
| --- | --- |
| `Work` | Worker opens a bidirectional stream. `Register` advertises worker ID, guest and tool identities, architecture, `fspy`, free CPU, MiB and slots. The orchestrator sends `Assign`, `Renew`, `Cancel` or `Drain`. Workers send `Started`, `Heartbeat` with progress and capacity, or `Stopped`. |
| `Complete` | Worker submits exit code, CPU time, peak memory, resource failure status and references to evidence and outputs. Return `accepted`, `duplicate`, `stale` or `rejected` with a reason. |
| `ReadBlob`, `WriteBlob` | Stream bounded chunks separately from control messages. Check length and SHA-256 digest before use. Limit workers to assigned inputs and their own staging area. |

Bind each assignment and reply to a unique run ID, graph digest, task ID,
attempt number, worker ID and lease ID. `Assign` carries the resolved task,
input manifest, reservation and lease duration. A lease limits the time
to accept a result. Use the orchestrator's monotonic clock.

1. Move `blocked` to `ready` only after all predecessors succeed. Reserve
   capacity before `leased`. `Started` moves the attempt to `running`.
   Renew a current lease on heartbeat, for example every 10 seconds for
   a 30-second lease. A disconnect alone does not end it.
2. Validate the staged result. In one serialized decision, recheck the
   live lease and record the winning attempt and digest before releasing
   dependents. Release capacity once on each terminal outcome.
   A repeated identical completion returns `duplicate` with the decision.
   Reject conflicting replies. Never apply a stale result or count it twice.
3. On cancellation or expiry, revoke first, request stop and discard
   staging. Exclude unconfirmed capacity
   until the worker proves the attempt stopped. Expiry does not prove exit.
   Requeue only isolated, repeatable work within Task's `maxRetries`.
   Use a fresh attempt, lease and view. Otherwise fail with the unresolved
   IDs. Never retry cancellation, command errors or known partial writes.
   Use the [Task retry rules](task.md#scheduling) for resource failures.
   On orchestrator loss, workers stop at lease timeout. Start a new run.

## Placement

Apply [Task reservations](task.md#scheduling) per guest, capped by actual
CPU and memory limits. Subtract the coordinator reserve from local capacity
first. Enforce `maxParallelism` across the run and each worker's slot limit.
Do not pool capacity across guests for one task. Enforce each reservation
in a Linux control group. Match the guest image, kernel, architecture,
tools, workspace path and observer before dispatch.

Replan on completion, pressure and worker loss. Use comparable local
history to rank the longest remaining chains first. Prefer the earliest
predicted finish including transfer, then fewer additional virtual machine
(VM) minutes, lower retry risk, higher priority and stable task and worker
IDs. Fill spare local slots, including when peers leave. Drain idle peers
when no longer needed.
Report required and available resources if no worker can fit a task.
Only confirmed resource failures increase retry reservations, not lease loss.

## Inputs and results

Pin a Git commit and tree. Reject dirty, unborn or unversioned sources.
Use the same committed bytes and modes for resolution and every private
attempt, including local work. Verify the snapshot digest before execution.
Use a fresh [ready guest view](task-observation.md#trust-boundary) at
`/workspace`. Never mount another worker's live checkout.

Apply accepted predecessor changes once in dependency order, including
transitive predecessors. Each manifest lists relative paths, file digests,
sizes, modes, directories and deletions. Reject links, unsafe paths and
conflicts. Verify all bytes in a hidden view. Expose the complete view
in one switch or discard it. If a required input is missing, fetch it
from the orchestrator or stop. Never start from a partial transfer.

The orchestrator reconstructs the assigned view, checks the exit status
and verifies the complete `fspy` observations against the inputs before
writes and the staged changes after replay. Apply the same
[writer and dependency checks](task.md#file-observation) to hits and
executions across all workers. Recheck earlier reads as writers appear.
Keep accepted outputs private to the run until all checks pass. On failure,
cancel outstanding work and publish nothing.

## Remote cache

Only the orchestrator accesses the shared cache. Scope entries by repository,
project and format version. `off` (default) keeps the cache local. Either
Task warning policy bypasses **all** lookup and publication for the run.
Keep writer evidence. Exclude secrets, logs, environment values, absolute
workspace paths and resource history. Share only approved outputs.

- **`pull`**: Try local lookup first. On a miss, `Find(weak)` returns
  candidate manifests with sorted observations, final listings, policy,
  output references and fingerprints. Recompute the
  [strong fingerprint](task.md#local-cache)
  from current observations after predecessor replay. Require the same
  guest, task and inherited exception policy. Verify record checksum,
  blobs and replay preconditions before reuse. A changed probe, listing,
  input, tool or policy invalidates the match. Never mix conditional and
  strict results.
- **`push`**: After run success, upload missing blobs first. `Commit`
  atomically adds the manifest under the weak and strong fingerprints.
  Repeating the same digest is safe. Reject different results for the
  same key. Never replace a winner by upload time.
- **`sync`**: Pull on demand and push eligible successful misses. Do not
  mirror SQLite, copy writer claims or propagate local cache clears.
  Missing or corrupt candidates are misses. On outage use verified local
  data or rebuild. Report skipped uploads. Never relax authentication.

## Acceptance checks

Emit versioned JSON [events](task-runtime.md#records) in sequence order.
Include worker and lease IDs for attempts, reservations, utilization,
cache decisions, retries and outcomes. Include a stable error code, cause
and next action. Keep task streams separate. Verify independently:

- `ci_01_placement`: Compare cold runs of one pinned graph with the
  orchestrator alone and with two peers. Require one resolution, local
  work, identical outputs and test results, correct ordering and no budget
  overruns. Compare elapsed time, longest timed dependency chain and total
  VM minutes from VM lifetimes, including idle time. Count the orchestrator
  once.
- `ci_01_worker_loss`: Drop heartbeats, reassign and deliver the old result
  late. Repeat the winner's reply. Require one acceptance, one publication
  and a diagnostic for the lost attempt. Repeat with retries disabled.
  Expect failure and no dependent start.
- `ci_01_transfer`: Interrupt predecessor transfer and send inconsistent
  writer evidence separately. Expect no partial view or publication.
- `ci_01_cache_sync`: Push, then pull into a clean project view. Verify
  skipped execution. Change an observed input, corrupt a blob and disconnect
  the cache separately. Compare each rebuild with a clean control. Reject
  cross-project access and verify warning mode makes no cache calls.
