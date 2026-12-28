# Yeti CI

The orchestrator resolves the [Task graph](task.md#define-two-tasks),
runs tasks locally or assigns them to workers, and checks the results.

All seven [guest checks](specs/ci.md#guest-results) passed on this
branch at `56c5645`. They used a receipt build in isolated NixOS
guests, not a production deployment. The example below uses a smaller
graph. `yeti task` stays local and does not read CI settings.

## Run in one guest

Start with the `readme` project in the [Task guide](task.md#define-two-tasks).
Commit `README.md`, `.yeti/task.json`, `.yeti/tasks.ts` and this
[`.yeti/ci.json`](/schemas/ci-v1.schema.json):

```json
{"version":1,"reserveCpu":1,"reserveMemoryMiB":256,"cache":"off"}
```

This reserves one CPU and 256 MiB for coordination. Leave capacity for
tasks. Use a trusted, clean worktree. CI rejects links and extra files,
including ignored files.

Build the [client](containers.md#build-the-native-client) and
[guest image](containers.md#build-the-guest-image) from the same Yeti
revision with CI support. [Set `YETI_IMAGE_DIR`](containers.md#extract-the-image).
From the project checkout on the host, start a new environment:

```sh
yeti up --name ci
yeti vm --name ci -- create repo main source
yeti exec --name ci source -- env YETI_CI_REPO=repo yeti ci orchestrate show
```

Expect a ready `source` worktree. Check `data.exit_code` for zero and
parse `data.stdout` as JSON. The equivalent command at the root of
the ready guest worktree is:

```sh
YETI_CI_REPO=repo yeti ci orchestrate show
```

`repo` is the registered guest repository. Leave other `YETI_CI_*`
variables unset. No listener, certificates or peers are needed.
Expect `count` before `show`. Omit `show` to run all tasks. On success,
`data.output` names a new guest directory with `lines.txt`. The
starting worktree stays clean.

## Add a worker and remote cache

Use a private runner network. The host commands above do not connect
guests. Give the orchestrator and worker two CPUs each. Set `cpu: 2`
on `show` in `.yeti/tasks.ts` so it needs the worker. The orchestrator
has only one CPU left after its reserve. Commit this change with the
following `.yeti/ci.json`:

```json
{
  "version": 1,
  "reserveCpu": 1,
  "reserveMemoryMiB": 256,
  "repeatable": ["show"],
  "shareable": ["count"],
  "cache": "sync"
}
```

Only `show` can retry after worker loss. Only `count` can use the remote
cache. Approve only outputs safe to share. `sync`
pulls on a local miss and uploads eligible results after success.
Use `pull` or `push` for one direction. Task warning mode bypasses
both caches.

### Authorize the runners

Prepare a clean, ready worktree at that commit on each build guest.
Use the same [guest image, tools and registered repository](specs/ci.md#runner-settings).
Run each role as the guest agent (user and group 1001) in a clean
environment.

Use mutual TLS: each side verifies the other's certificate. Replace
the paths and host names below with runner values. On each runner:

```sh
export YETI_CI_CA=/run/ci/ca.pem
export YETI_CI_CERT=/run/ci/leaf.pem
export YETI_CI_KEY=/run/ci/leaf.key
```

Use regular PEM files for the trusted certificate authority, this
runner's short-lived certificate and its private key. Use distinct identities.
The orchestrator needs both server and client authentication. Match
server names to certificates. Keep keys private and all credentials
and grants outside the checkout and Nix store.

On the orchestrator, `/run/ci/workers.json` permits worker `alpha`:

```json
[{"repo":"repo","project":"readme","role":"worker","workerId":"alpha","sha256":"WORKER_LEAF_SHA256"}]
```

On the cache server, `/run/ci/clients.json` permits the orchestrator:

```json
[{"repo":"repo","project":"readme","role":"orchestrator","sha256":"ORCHESTRATOR_LEAF_SHA256"}]
```

Replace each placeholder with the peer's SHA-256 fingerprint: 64
lowercase hexadecimal digits from the leaf certificate's DER bytes,
not the PEM text. Workers need no allowlist or cache credentials.

### Start the three roles

Set `CACHE_IP` and `ORCHESTRATOR_IP` to the respective private
interface addresses. Use separate runner-owned state directories
outside checkouts with mode `0700`.

**Cache server.** Start outside a checkout. Wait for `data.role` to
be `cache` and check `data.listen`. Leave the server running.

```sh
YETI_CI_LISTEN="${CACHE_IP:?}:9444" \
YETI_CI_CACHE_DIR=/var/lib/yeti/tasks/1001/.ci-cache \
YETI_CI_ALLOWLIST=/run/ci/clients.json \
yeti ci cache
```

**Orchestrator.** Start at the ready worktree root with fresh CI state.
The summary arrives at the end, not when the listener starts.

```sh
YETI_CI_REPO=repo \
YETI_CI_HOME=/var/lib/yeti/tasks/1001/.ci-first \
YETI_CI_LISTEN="${ORCHESTRATOR_IP:?}:9443" \
YETI_CI_ALLOWLIST=/run/ci/workers.json \
YETI_CI_CACHE=https://cache.example:9444 \
yeti ci orchestrate show
```

**Worker.** Start in the other ready worktree as soon as the listener
is ready. The orchestrator waits up to five seconds for workers.

```sh
YETI_CI_REPO=repo \
YETI_CI_WORKER_ID=alpha \
YETI_CI_ORCHESTRATOR=https://orchestrator.example:9443 \
yeti ci worker
```

Expect `data.workerId: "alpha"` in the worker's final reply and the
`assigned` event for `show` in the orchestrator's `data.events`.
With an empty cache, check the `upload` event for `count`. After a
successful upload, restart the orchestrator and worker. Set a fresh
`YETI_CI_HOME` on the orchestrator only.
Expect the `cache` event for `count` to report `data.source: "remote"`.

## Inspect a result

In the guest, `yeti ci help` lists commands and examples. `yeti ci schema`
returns the settings schema, reply formats, exit codes and recovery
actions. Neither command needs a checkout or a network connection.

Check `ok`, `data.state`, `data.runId` and `data.warnings`. A remote
cache outage can cause a rebuild or a skipped upload. On failure,
read `error`, `message`, `action` and `retry`. If the run started,
inspect `data.error` and the ordered events before starting again.
Do not remove a retained worktree until you inspect it.
See [command results](specs/ci.md#command-results) and
[worker loss](specs/ci.md#dispatch-and-leases).
