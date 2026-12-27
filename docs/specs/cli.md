# CLI-01: Command line

[Feature map](../feature-map.md) · Planned

These commands describe a proposed interface. They do not run yet.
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
revision. Reject an ambiguous revision. Never interpret a revision as a
Git option.

Send `version: 1` and the command as `op` with the fields above to the
[daemon](daemon.md). Print one JSON reply on standard output. A record
contains `name`, `repo`, `commit` (full ID), `state` and `path`. The path
is null unless ready. A recovery record also reports the failed step.

```json
{"ok":true,"data":{"name":"fix","retained_path":null}}
```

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

## VM checks

Run all commands against the real service as two agents. Parse each
reply and check its exit status. Verify list and inspect hide the other
agent's work. Test each failure above, including an interrupted reply.
Remove one changed workspace with retention. Check the saved copy and
make another commit in the other view. A repeated removal must not
delete the saved copy.
