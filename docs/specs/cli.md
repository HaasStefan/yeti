# CLI-01: Command line

[Feature map](../feature-map.md) · Implemented · [#8](https://github.com/HaasStefan/yeti/issues/8)

Use the command-line interface (CLI) to send one request to the daemon
or [discover commands offline](#ax-01-offline-discovery). Each invocation
prints one compact JSON object and a line feed on standard output.
The CLI needs no prompts, elevated privileges or direct access to layers.

| Command | Request fields | Success data |
| --- | --- | --- |
| `yeti create REPO REVISION NAME` | `repo`, `revision`, `name` | Workspace record |
| `yeti list` | None | Array of the caller's records, sorted by name |
| `yeti inspect NAME` | `name` | Workspace record |
| `yeti remove NAME [--retain]` | `name`, `retain` (boolean, default false) | Name and `retained_path`, or a null path for clean removal |

Use a registered repository name. For repository and workspace names,
use 1 to 64 ASCII letters, digits, hyphens or underscores. Start with a
letter or digit. Use a branch name, tag or full Git commit ID for the
revision. Use a short branch or tag name, for example `topic/fix`. To
select one of two equal names, use `refs/heads/NAME` or `refs/tags/NAME`.
Do not start a revision with `-`. Do not use a revision expression such
as `main~1`. The daemon [resolves the name](source.md) and rejects an
ambiguous revision.
Never interpret a revision as a Git option.

Send `version: 1` and the command as `op` with the fields above to the
[daemon](daemon.md). Include `retain` even when it is false. Use one
UTF-8 JSON object and one line feed for each request and reply. Limit
each line to 1 MiB including the line feed. Reject extra fields.

The CLI connects to `/run/yeti/daemon.sock`. For local tests, set
`YETI_SOCKET` to the path of a test socket. Leave it unset in service
use. The CLI stops waiting after 60 seconds. A timeout, lost connection,
invalid reply or reply for another request gives `unavailable`. This does
not cancel the operation. The CLI does not retry.

A record contains `name`, `repo`, `commit` (40 or 64 hexadecimal digits),
`state` and `path`. Use `creating`,
`ready`, `removing` or `recovery` for `state`. Use an absolute path for
`ready` and null for all other states. Include `failed_step` only in
`recovery`. List records in ascending order by name. Do not repeat a name.

For example, `yeti remove fix` returns this reply and exits with status
0 after a clean removal:

```json
{"ok":true,"data":{"name":"fix","retained_path":null}}
```

If the workspace has changes, expect status 6 and a reply like this:

```json
{"ok":false,"error":"needs_retention","message":"Save the changes with yeti remove fix --retain."}
```

## Exit status

| Exit | Result | Action |
| --- | --- | --- |
| 0 | Success | Use `data`. An empty list is valid. |
| 2 | `invalid` | Correct the command, revision, request or unsupported source entry. |
| 3 | `unavailable` | Check the service. If the reply was lost, inspect state before retrying. |
| 4 | `not_found` or `denied` | Check the name or repository access. Do not reveal other owners' records. |
| 5 | `conflict` or `busy` | Check the name and retention choice. Release files and private mounts before retrying. |
| 6 | `needs_retention` | Keep the workspace or use `--retain` for an independent copy. |
| 1 | `failed` | Read the error. Inspect the workspace for recovery details. |

After a failed removal, use `inspect` to check the state. Correct the
reported fault and retry `remove`. Keep `--retain` on all retries if
you requested it once. If a retained removal loses its reply, check the
workspace with `inspect`.
Look for the copy under `/var/lib/yeti/saved/UID/`, where `UID` is the
caller's numeric user ID.

## AX-01: Offline discovery

[Feature map](../feature-map.md) · Implemented · [#25](https://github.com/HaasStefan/yeti/issues/25)

Run `yeti --help` or `yeti help` for usage and examples. Run `yeti schema`
for all four service commands or `yeti schema create` for only `create`.
These local commands need no service or network. Expect identical bytes
for the same arguments and binary. An unknown command or extra argument
returns `invalid` (exit 2).

On success, read `data.version` (1) before using the catalog. For example,
`yeti schema remove` returns `data.commands.remove` with `usage`, `example`,
`mutates` and two standalone [JSON Schemas (Draft 2020-12)](https://json-schema.org/draft/2020-12):

- `request` validates the socket request. For `yeti remove fix --retain`,
  expect `{"version":1,"op":"remove","name":"fix","retain":true}`.
- `response` validates the complete CLI reply, including `ok` and either
  `data` or `error` and `message`. The Rust client also checks frame sizes,
  list order, unique names and agreement with the request.

Use `data.success_exit` for success. On failure, look up the `error` code
in `data.errors`. Use `exit`, `action` and `retry`, not the text in `message`
or `guidance`. Never retry automatically. For example, `unavailable`
gives `check_service_and_inspect` and `after_inspection`. The outcome of
a change is unknown. Check the service and run `yeti inspect NAME` before
deciding what to do. A timeout does not cancel the request.

## Local checks

Run `cargo test --locked -p yeti-cli -p yeti-protocol`. The tests use
local sockets and do not require mounts. Check the request fields and
the reply for each command. Reject invalid input before connection.
Test a missing service, an interrupted reply and a stalled service.
Compare repeated help and schema output. Check the examples, errors
and exit statuses without a service.
These checks do not verify workspace state.

## VM checks

Run all commands against the real service as two agents. Parse each
reply and check its exit status. Verify list and inspect hide the other
agent's work. Test each failure above, including an interrupted reply.
Remove one changed workspace with retention. Check the saved copy and
make another commit in the other view. A repeated removal must not
delete the saved copy.
Validate actual requests and CLI replies against the published schemas.
Check that invalid requests and replies fail validation.
