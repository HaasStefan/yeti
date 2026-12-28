# CI-01: Yeti CI

[Feature map](../feature-map.md) · Implemented · [#18](https://github.com/HaasStefan/yeti/issues/18)

Yeti CI extends [TASK-01](task.md) with [distributed execution](task.md#distributed-execution)
and a remote cache. `yeti task` remains local and does not read CI
settings. See the [guest results](#guest-results) for the tested revision.

## Roles and settings

- `yeti ci orchestrate [TASK...]` starts one Rust command-line process
  in a Linux guest. It resolves and validates the full graph once, selects
  the targets and their prerequisites, schedules attempts and owns results.
  With no targets, run all tasks. With no listener, do not wait for peers.
  With no peers, use the local worker. With the cache off and no listener,
  do not open a network connection or require certificates.
- `yeti ci worker` connects to the orchestrator from another guest.
  It executes only assigned tasks. It never runs the resolver, schedules
  dependencies or publishes results. The orchestrator hosts the same
  worker in process. It needs no second local service.
- `yeti ci cache` starts a separate remote cache server. It does not
  open the Task database or use a checkout.
- `yeti ci help` and `yeti ci schema` describe commands and settings
  without starting a run or connecting to a peer.

Dispatch `yeti ci` to [the `yeti-ci` binary](https://github.com/HaasStefan/yeti/blob/main/packages/ci/src/main.rs)
beside the guest CLI. For a worker or orchestrator, validate the regular
file `.yeti/ci.json` against the [CI schema](/schemas/ci-v1.schema.json)
before opening a connection.
Use the project and scheduling limits from the [Task interface](task-runtime.md).
Only the orchestrator checks task membership after resolving the graph.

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
Require version 1 and positive integer reserves (`reserveCpu`: 32 bits,
`reserveMemoryMiB`: 64 bits, both unsigned). Both task lists default
to empty. Reject unknown fields, versions, duplicate IDs within a list,
unknown task IDs and invalid cache modes. Report the field and expected
value. One task can appear in both lists.

## Runner settings

Provision the same registered repository and full Git commit in each
guest before launch. Start the orchestrator and worker at the root of a
ready daemon view as the guest agent (user and group 1001). Use
`YETI_CI_REPO` for the registered name. Provide settings outside the checkout:

| Runner variable | Value |
| --- | --- |
| `YETI_CI_HOME` | Private state directory. Default: `/var/lib/yeti/tasks/1001/.ci`. Append the repository and project names. |
| `YETI_CI_LISTEN` | Server socket address. Optional for the orchestrator, required for the cache server. |
| `YETI_CI_ORCHESTRATOR`, `YETI_CI_WORKER_ID` | Worker destination (`https://HOST:PORT`) and unique worker ID. Reserve `local` for the in-process worker. |
| `YETI_CI_CACHE` | Remote cache `https://HOST:PORT` for the orchestrator when enabled. |
| `YETI_CI_CACHE_DIR` | Cache server's own absolute storage directory outside the checkout. |
| `YETI_CI_CA`, `YETI_CI_CERT`, `YETI_CI_KEY` | Paths to the trusted CA, short-lived certificate and private key in PEM format. |
| `YETI_CI_ALLOWLIST` | Server-only path to the runner's JSON list of authorized peers. |

Never commit credentials or pass connection settings to the resolver or tasks.
Give the resolver only `PATH=/run/current-system/sw/bin` in the guest.
Use mutual TLS (client and server certificates) for all remote calls.
Authorize each call by repository, [Task project](task-runtime.md#settings-and-graph)
and role. Bind worker IDs to verified client identities in the runner's
allowlist. Verify server names. A project name or digest alone grants no
access. Keep local views, locks, cache and history private to this project
in its repository environment.
Do not expose the Task server, SQLite database or guest observer over gRPC.

Each allowlist entry requires `repo`, `project`, `role` and `sha256`.
Use the lowercase SHA-256 digest of the leaf certificate's DER bytes.
For `worker`, require `workerId` and allow only the assigned worker
calls. For `orchestrator`, omit `workerId` and allow only cache calls
and cache blob transfers. Within one repository and project, require a
unique certificate per entry and a unique ID per worker. Allow multiple
orchestrator certificates. Reject an unlisted certificate or scope.

Provision the root-owned `/etc/yeti/ci-guest-v1` with the image's lowercase
SHA-256 digest, independent of host name. Compare `image`, `kernel`, `arch`,
`tools`, `workspace` and `fspy` in `Register.guest_json` with the local
guest identity. Use `/workspace` and the same pinned tools and probe.

## Dispatch and leases

Use [gRPC package `yeti.ci.v1`](https://github.com/HaasStefan/yeti/blob/main/packages/ci/proto/ci.proto)
with `tonic`, `prost` and `rustls` in the
[transport](https://github.com/HaasStefan/yeti/blob/main/packages/ci/src/ci_01_transport.rs).
Assume trusted guests and one live orchestrator.
Reject version or identity mismatches before assignment.
With a listener, wait at most five seconds for peers. End the wait within
two seconds of the first registration. Cancel on `SIGINT` or `SIGTERM`.

| Call | Contract |
| --- | --- |
| `Coordinator.Work` | Bidirectional `WorkerEvent` and `Control` streams. First send `Register` with scope, snapshot, worker ID, guest identity and free CPU, MiB and slots. Then send `Started`, `Heartbeat` with progress and capacity, or `Stopped`. Receive `Assign`, `Renew`, `Cancel` or `Drain`. |
| `Coordinator.Complete` | Send one `Completion` with exit code, CPU milliseconds, peak KiB, resource failure status and a staged result reference or diagnostic. Return a `Decision`: `accepted`, `duplicate`, `stale` or `rejected`. |
| `Blobs.ReadBlob` | Send a `BlobRequest`. Receive a stream of `BlobChunk` messages. |
| `Blobs.WriteBlob` | Stream `BlobChunk` messages. Return the verified `BlobRef`. |
| `Cache.Find` | Send `FindRequest` with scope and weak fingerprint. Stream matching `CacheRef` records in strong fingerprint order. |
| `Cache.Commit` | Send one `CacheRef` with scope, weak and strong fingerprints and record reference. Return a `Decision`. Only the orchestrator can use the cache service. |

Scope each blob request by repository and project. Require the attempt key
for a worker. Limit reads to assigned inputs and writes to that attempt's
staging area. Repeat the request on each chunk. Start at offset zero and
require contiguous chunks of at most 64 KiB. Use one empty chunk for an
empty blob. Verify the exact byte count and lowercase hexadecimal SHA-256
digest before use. Discard incomplete transfers. Do not serialize Task's
workspace-bound cache handles.

Limit control messages to 4 MiB. Allow up to 30 seconds and 128 MiB per
blob. Limit each attempt's inputs and staged results to 4096 distinct
blobs and 256 MiB per set. Transfer optional `stdout` and `stderr` in
`Completion`, up to 1 MiB each. Redact them before saving in private
history. Exclude both streams from summaries and cache records.

Use `ci_transfer` for failed blob transfers, `ci_execution` for worker
execution failures and `ci_stage` for staging or cleanup failures.
Report the failure category, not raw command output. If the guest kept
a private view, include the view name and recovery action in `action`.

Bind each assignment and reply to a unique run ID, graph digest, task ID,
attempt number (starting at 1), worker ID and lease ID. The run key also
pins the scope, commit and tree. `Assign` carries the resolved Task v1 JSON,
input manifest, CPU and MiB reservation and lease duration in milliseconds.
Use [workspace name syntax](cli.md#local-daemon-commands) for run, worker
and lease IDs. Use a lowercase SHA-256 digest of the canonical graph JSON.
The stage blob contains Task observations and the final change manifest.
A lease limits the time to accept a result. Use the orchestrator's
monotonic clock.

1. Move `blocked` to `ready` only after all predecessors succeed. Reserve
   capacity before `leased`. `Started` moves the attempt to `running`.
   Send the first heartbeat with `Started`. Wait for the first renewal
   before execution so that `Complete` cannot arrive before `Started`.
   Renew the 30-second lease on heartbeat every 10 seconds. Report free
   capacity after active reservations, capped by current guest resources.
   A disconnect alone does not end the lease.
2. Validate the staged result. In one serialized decision, recheck the
   live lease and record the winning attempt and digest before releasing
   dependents. Release capacity once on each terminal outcome.
   A repeated identical completion returns `duplicate` with the decision.
   Reject conflicting replies. Never apply a stale result or count it twice.
3. On cancellation or expiry, revoke first, request stop and discard
   staging. Exclude unconfirmed capacity until the worker proves the
   attempt stopped. Expiry does not prove exit.
   Requeue only isolated, repeatable work within Task's `maxRetries`.
   Use a fresh attempt, lease and view. Otherwise fail with the unresolved
   IDs. Never retry cancellation, command errors or known partial writes.
   Use the [Task retry rules](task.md#scheduling) for resource failures.
   On orchestrator loss, workers stop at lease timeout. Start a new run.

## Placement

The [scheduler](https://github.com/HaasStefan/yeti/blob/main/packages/ci/src/ci_01_schedule.rs)
applies [Task reservations](task.md#scheduling) per guest, capped by actual
CPU and memory limits. Subtract the coordinator reserve from local capacity
first. Enforce `maxParallelism` across the run and each worker's slot limit.
Do not pool capacity across guests for one task. Enforce each reservation
in a Linux control group. Match the guest image, kernel, architecture,
tools, workspace path and observer before dispatch.

Keep heartbeat pressure limits while the worker holds any lease. When
a connected worker releases its last lease, restore its capped registration
capacity. Never restore capacity for a disconnected worker or an attempt
whose stop is unconfirmed.

Replan on completion, pressure and worker loss. Use comparable local
history to rank the longest remaining chains first. Prefer the earliest
predicted finish including transfer, then fewer additional virtual machine
(VM) minutes, lower retry risk, higher priority and stable task and worker
IDs. Estimate remote input transfer at 100 KiB per millisecond. For
execution, use the largest of one millisecond, the historical duration
and the historical CPU time divided by reserved cores, rounded up.
Count only extra time on a remote VM, not overlap with other tasks on
that VM. Fill spare local slots, including when peers leave. Drain idle
peers when no longer needed.
Report required and available resources if no worker can fit a task.
Only confirmed resource failures increase retry reservations, not lease loss.

## Inputs and results

The [worker](https://github.com/HaasStefan/yeti/blob/main/packages/ci/src/ci_01_worker.rs)
pins a Git commit and tree. Reject dirty, unborn or unversioned sources.
Require a real `.git` directory, file modes `0644` or `0755` and directory
mode `0755`. Reject extra files even if Git ignores them, links and paths
deeper than 255 components.
Use the same committed bytes and modes for resolution and every private
attempt, including local work. Verify the snapshot digest before execution.
Use `yeti create REPO COMMIT NAME` with a fresh name. Verify the returned
[ready guest view](task-observation.md#trust-boundary) and tree before
mounting at `/workspace`. Never mount another worker's live checkout.
Use [daemon removal](cli.md#local-daemon-commands) after the attempt stops.
Retain unexpected changes. If shutdown is unconfirmed, keep the view
and report its name for inspection.

Apply accepted predecessor changes once in dependency order, including
transitive predecessors. Each JSON manifest lists unique relative paths
in `changes`. A `file` has a blob reference and mode. A `directory` has
a mode and no blob. A `delete` has mode zero and no blob. Permit only
permission bits through `0777`. Reject links, unsafe paths and conflicts.
Verify all bytes in a hidden view. Expose the complete view
in one switch or discard it. If a required input is missing, fetch it
from the orchestrator or stop. Never start from a partial transfer.

The [orchestrator](https://github.com/HaasStefan/yeti/blob/main/packages/ci/src/ci_01_orchestrator.rs)
reconstructs the assigned view, checks the exit status
and verifies the complete `fspy` observations against the inputs before
writes and the staged changes after replay. Apply the same
[writer and dependency checks](task.md#file-observation) to hits and
executions across all workers. Recheck earlier reads as writers appear.

By default, reject two writers to the same path. With `doubleWrite`
set to `warn`, report both writers and merge their changes only if
dependencies order them. Use the last writer in dependency order for
each dependent's inputs and for the final output. Never use completion
order. If writers have no dependency order or the result cannot form a
valid tree, stop. Report the task IDs and path. Ask the author to add
the missing edge or assign distinct output paths.

Keep accepted outputs private to the run until all checks pass. Publish
them together under `results/RUN_ID` in the project's private state.
Leave the initial view unchanged. On failure, cancel outstanding work
and publish nothing.

## Remote cache

Only the orchestrator accesses the
[shared cache](https://github.com/HaasStefan/yeti/blob/main/packages/ci/src/ci_01_cache.rs).
Scope entries by repository, project and format version. `off` (default)
keeps the cache local. If `missingDependency` or `doubleWrite` is `warn`,
bypass all local and remote cache lookup and publication for the entire
run, even if no warning occurs. Keep writer evidence.
Exclude secrets, logs, environment values, absolute
workspace paths and resource history. Share only approved outputs.

- **`pull`**: Try local lookup first. On a miss, `Find(weak)` returns
  candidate references. Fetch the manifest with sorted observations,
  final listings, policy, output references and fingerprints. Recompute
  the [strong fingerprint](task.md#local-cache) from current observations
  after predecessor replay. Require the same guest, task and inherited
  exception policy before fetching output blobs. Verify the record checksum,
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

## Command results

Return one JSON object with `version: 1`, `ok` and `data` on success.
Report cache server startup when ready. Report worker `role` and `workerId`
after drain. The orchestrator returns its summary at run end, not startup.
On failure, exit nonzero and include `error`, `message`, `action` and
`retry`. Include the summary in `data` if the run started. Use exit 1
for `failed`, 2 for `invalid`, 3 for `unavailable`, 4 for `denied` and
5 for `busy`. Inspect an interrupted run before retrying it.

For `ci_execution` and `ci_stage` failures, use only a recognized worker
category or validated `fspy` code in `data.error.code`. Otherwise use
`ci_run_failed`. Describe the cause in `data.error.message` without
copying the worker payload. Never infer that a task stopped from error text.

The summary contains `version`, `runId`, `state`, `snapshot`, `graphDigest`,
`events`, `attempts`, `elapsedMs`, `criticalChainMs`, `workers`, `warnings`,
`conditional` and `error`. Include the absolute `output` path on success
and null on failure. For each worker report `workerId`, `activeMs`,
`elapsedMs`, `cpuMs` and `peakKiB`. Distinguish these times from VM
lifetimes. For `criticalChainMs`, sum the measured task times along each
dependency chain and take the longest. On a miss, count the time from
assignment through verification for each attempt, including retries.
Add `data.lookupMs` from the first attempt's `cache` event once. On a
hit, the full attempt duration already includes lookup and verification.
Do not add lookup time again. Exclude time waiting for assignment.

Emit versioned JSON [events](task-runtime.md#records) in sequence order.
Include worker and lease IDs for assigned attempts. A verified cache
hit needs no worker or lease. Include a stable error code, cause and
next action. Emit `resolved` once. Use `registered`, `disconnected`,
`assigned`, `started`, `cache`, `completed`, `expired`, `retry`, `cancel`
and `finished`.
Use `sample` and `resourceFailure` for measured use and confirmed limits.
Report the cache decision (`hit`, `miss` or `bypass`) and source (`local`,
`remote` or null).

## Acceptance checks

- [Command tests](https://github.com/HaasStefan/yeti/blob/main/packages/ci/tests/ci_01_cli.rs):
  `ci_01_cli_offline_discovery`, `ci_01_cli_requires_regular_settings_before_network`
  and `ci_01_cli_local_mode_needs_a_guest_not_tls` check discovery, early
  rejection and local-only startup.
- [Contract tests](https://github.com/HaasStefan/yeti/blob/main/packages/ci/tests/ci_01_contract.rs):
  run `cargo test --locked -p yeti-ci --test ci_01_contract` with Rust 1.87
  and the current toolchain. Expect `ci_01_contract_settings_reject_unapproved_inputs`,
  `ci_01_contract_assignment_checks_scope_and_identity`,
  `ci_01_contract_stage_requires_observed_safe_outputs`,
  `ci_01_contract_completion_checks_streams_and_stage` and
  `ci_01_contract_blob_stream_rejects_switches_gaps_and_corruption` to pass
  without a system protobuf compiler.
- [Task peer tests](https://github.com/HaasStefan/yeti/blob/main/packages/task/tests/task_01_peers.rs):
  `ci_01_guest_identity_scopes_transitive_keys` and
  `ci_01_peer_evidence_rechecks_late_writers` check guest fingerprints
  and cross-worker evidence.
- [Resolver tests](https://github.com/HaasStefan/yeti/blob/main/packages/task/tests/task_03_graph.rs):
  `ci_01_resolver_receives_only_guest_prefixed_path` and
  `ci_01_resolver_hides_output_and_validation_diagnostics` check that
  the resolver cannot inherit runner variables or publish private logs.
- [Cache transfer tests](https://github.com/HaasStefan/yeti/blob/main/packages/task/tests/task_05_cache_ci.rs):
  `ci_01_cache_manifest_roundtrip`, `ci_01_cache_rejects_changed_inputs_and_policy`
  and `ci_01_cache_rejects_corrupt_transfers_and_invalid_evidence` check
  portable records separately from the network.
  `ci_01_predecessor_delta_is_exact_and_reversible` and
  `ci_01_publishes_only_verified_final_views` check replay and publication.
- [Worker transfer tests](https://github.com/HaasStefan/yeti/blob/main/packages/ci/tests/ci_01_transfer.rs):
  `ci_01_transfer_pins_raw_bytes_index_modes_and_ignored_inputs`,
  `ci_01_transfer_rechecks_preimages_outputs_and_rolls_back`,
  `ci_01_transfer_publishes_complete_results_once` and
  `ci_01_transfer_rejects_links_escapes_and_overlapping_writers` check
  the source, inputs and output view. The
  [cleanup test](https://github.com/HaasStefan/yeti/blob/main/packages/ci/src/ci_01_worker/source.rs)
  `ci_01_cleanup_restores_only_unchanged_attempt_outputs` checks that
  cleanup preserves later edits.
  [ci_01_worker_quarantine_requires_uncertain_stop](https://github.com/HaasStefan/yeti/blob/main/packages/ci/src/ci_01_worker.rs)
  distinguishes a confirmed failure before launch from an unverified
  observer error.
- [Orchestrator tests](https://github.com/HaasStefan/yeti/blob/main/packages/ci/tests/ci_01_orchestrator.rs):
  `ci_01_orchestrator_resolves_full_graph_before_selection`,
  `ci_01_orchestrator_transfers_only_complete_predecessors` and
  `ci_01_orchestrator_times_retry_chains` check graph identity, input
  selection and critical chain timing.
  `ci_01_orchestrator_orders_warning_writers` checks that ordered writers
  supply the last change in warning mode.
- [Engine tests](https://github.com/HaasStefan/yeti/blob/main/packages/ci/src/ci_01_orchestrator/engine/tests.rs):
  `ci_01_orchestrator_excludes_queue_delay`,
  `ci_01_orchestrator_keeps_final_writer_without_cache` and
  `ci_01_orchestrator_reports_only_safe_worker_categories` check timing,
  writer evidence and safe failure reports in the local journal.
- [Placement tests](https://github.com/HaasStefan/yeti/blob/main/packages/ci/tests/ci_01_placement.rs):
  `ci_01_placement_critical_path_and_spare_capacity`,
  `ci_01_placement_transfer_time_and_pressure` and
  `ci_01_placement_rejects_incompatible_or_pooled_capacity` check
  scheduling decisions separately from VM timings.
  `ci_01_placement_budget_matrix` checks repeated completions and 256
  combinations of CPU, memory, slots and parallelism.
  `ci_01_placement_expires_pressure_only_when_idle` checks when a worker
  can regain its full capacity.
- [Lease tests](https://github.com/HaasStefan/yeti/blob/main/packages/ci/tests/ci_01_worker_loss.rs):
  `ci_01_worker_loss_reassignment`, `ci_01_worker_loss_revocation` and
  `ci_01_worker_loss_retry_policy` check expiry, cancellation and retries.
  Inject a late result after reassignment, a duplicate winner and a
  conflicting reply. Require `stale`, `duplicate` and `rejected`.
- [Transport tests](https://github.com/HaasStefan/yeti/blob/main/packages/ci/tests/ci_01_transport.rs):
  `ci_01_identity_binds_guest_scope_and_certificate`,
  `ci_01_identity_rejects_ambiguous_worker_grants` and
  `ci_01_worker_loss_stops_unrenewed_and_disconnected_attempts` check
  peer identity, grants and timeouts.
  `ci_01_transfer_scopes_staging_and_rejects_partial_blobs` and
  `ci_01_transfer_worker_reports_lost_input_before_execution_and_drains`
  check interrupted transfers and missing inputs.
  `ci_01_transfer_prelaunch_failure_is_not_a_lost_worker` checks that
  conflicting input paths return `ci_execution` with no staged output.
- [Remote cache tests](https://github.com/HaasStefan/yeti/blob/main/packages/ci/tests/ci_01_cache_sync.rs):
  `ci_01_cache_sync_verified_replay_and_offline_local_hit`,
  `ci_01_cache_atomic_winner_and_sorted_candidates`,
  `ci_01_cache_rejects_partial_and_mismatched_records` and
  `ci_01_cache_requires_orchestrator_scope_and_shareable_policy` check
  publication, access and recovery.

### Guest checks

Run `nix build --no-update-lock-file --no-link -L .#ci_01_vm` on a Linux
KVM builder. The [VM driver](https://github.com/HaasStefan/yeti/blob/56c56456d944cec46ee84b2f67635bca8612dd58/nix/ci_01_vm.py#L388)
runs one guest, then three guests with the same pinned receipt graph.
See the [workflow and fixtures](../feature-map.md#yeti-ci).

- `ci_01_identity`: Check the pinned image, tools, repository and commit.
  Check that a local-only run needs no listener or certificates.
- `ci_01_placement`: Compare cold runs of one pinned graph with the
  orchestrator alone and with two peers. Require one resolution, local
  work, identical outputs and test results, correct ordering and no budget
  overruns. Compare elapsed time, longest timed dependency chain and total
  VM minutes from boot through shutdown, including idle time. Count the
  orchestrator once.
- `ci_01_authorization`: Reject an unlisted worker, a different commit
  and a mismatched guest image. Check that the local worker completes
  the graph without these peers.
- `ci_01_worker_loss`: Suspend a worker through expiry. Resume it after
  reassignment. Require one successful result, one publication and a
  diagnostic for the lost attempt. Disable reassignment and repeat.
  Expect failure and no dependent start.
- `ci_01_cancellation`: Interrupt the orchestrator during remote work.
  Require no retry or publication, empty task control groups and no
  remaining attempt views.
- `ci_01_transfer`: Require a remote task to consume a 160 KiB predecessor
  output across several chunks. Test a double write to `disputed`
  separately. Expect no dependent start or publication on failure.
- `ci_01_cache_sync`: Push, then pull into fresh local state. Require
  remote hits without assignments. Truncate the payload blob and expect
  only its producer to rebuild and repair it. Change one input and check
  the affected chain. Deny a different project. Verify warning mode
  bypasses the cache. Stop the cache server and compare the offline
  rebuild with the cold result.

### Guest results

The [CI KVM job](https://github.com/HaasStefan/yeti/actions/runs/52174691192/job/161337782378)
passed all seven [guest checks](#guest-checks) at
[`56c5645`](https://github.com/HaasStefan/yeti/commit/56c56456d944cec46ee84b2f67635bca8612dd58).
The [independent Task KVM job](https://github.com/HaasStefan/yeti/actions/runs/52174691230/job/161337783112)
also passed. It removed an unused sibling view while an observed task
continued in its own view and verified the task's output.

Both cold runs used the same synthetic [receipt graph](https://github.com/HaasStefan/yeti/blob/56c56456d944cec46ee84b2f67635bca8612dd58/nix/ci_01_receipt.ts).
They produced identical output bytes and file modes. The orchestrator
ran tasks in both runs. Both remote workers also ran tasks in the
distributed run.

| Cold run | Elapsed (ms) | Critical chain (ms) | Total VM minutes |
| --- | ---: | ---: | ---: |
| Orchestrator alone | 10,574 | 3,074 | 0.43285 |
| Orchestrator and two workers | 7,848 | 4,390 | 1.84093333 |

The driver measured each VM from boot through shutdown. The single VM
ran for 25,971 ms. In the distributed run, the orchestrator ran for
35,893 ms, `alpha` for 36,854 ms and `beta` for 37,709 ms. The distributed
run took less elapsed time but had a longer critical chain and used more
VM minutes. This comparison applies only to this fixture and run.

The later [test-only change `efccb94`](https://github.com/HaasStefan/yeti/commit/efccb945855ff836ec05e7235151ab38404237f7)
added a wait for the cache startup reply and checks of the worktree
registry. The jobs above did not test those changes.
