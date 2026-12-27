# D-01: Daemon and recovery

[Feature map](../feature-map.md) · Implemented · [#9](https://github.com/HaasStefan/yeti/issues/9)

The [NixOS service](environment.md) owns the workspace registry, permissions,
mounts and cleanup. The [CLI](cli.md) sends requests. It cannot perform
mount operations on behalf of the service.

## Service

Run `yetid --config /etc/yeti/config.json` as root with primary group
`yeti`. Use the host mount namespace and a trusted search path for Git,
`mount` from util-linux, `setfacl` from acl and coreutils. Use a dedicated
shared ext4 mount at `/var/lib/yeti` with `nodev` and `nosuid`. Give root
control of this mount and `/run/yeti`. The service must be the only
writer of its registry and backing paths.

Require `shared:ID` and no `master:ID` in the mount information for
the data disk. This lets host unmounts reach services that use a
separate mount namespace, such as a systemd service with `PrivateTmp`.
Otherwise an unrelated service can keep a copy of every view.
The owner gate still limits access. An agent can stop propagation in
a private namespace. Require the [kernel release check](overlay.md)
and its `IN_UNMOUNT` event before deleting the layers.

Register complete local repositories in a root-controlled JSON file.
For example:

```json
{"repositories":{"demo":{"path":"/var/lib/repos/demo","uids":[1001,1002]}}}
```

Expect only users 1001 and 1002 to create views of `demo`. Give them
socket access through group `yeti`. Use nonzero user and primary group
IDs. The operator must control the repository, its parents, Git
administration files, configuration and objects. Use a bare repository
or a checkout with its own `.git` directory. Use real directories.
Require root ownership. Deny writes by the group and other users.
The repository and its parents can be read-only.
Keep the repository outside the service directories below. Do not
register an agent checkout. A grant includes all local history.
Keep each name bound to one repository. Remove the user's workspaces
before revoking access or reusing an ID. Restart to load new grants.

Expect one daemon to hold the data lock. Before it serves requests, it
tests owner access, copy-up, deletion and release on a disposable
overlay. If the test fails, check the service log. Do not use a checkout
as a substitute.

## Local protocol

Use a Unix stream socket at `/run/yeti/daemon.sock` with mode `0660`.
Send one UTF-8 JSON object per line. Each connection carries one request
and one reply. For example:

```json
{"version":1,"op":"create","repo":"demo","revision":"main","name":"fix"}
```

Use the command names and fields in [CLI-01](cli.md). Reject malformed
requests, unknown fields and unsupported versions before changing state.
Derive the UID from the kernel's `SO_PEERCRED` socket credentials. Never
accept an owner or a filesystem path from the client.

Check repository access on creation. Scope names and lookups to the
peer UID. Use service-generated IDs for paths. Keep the registry, mounts
and backing files under service-controlled roots. Do not follow agent
links during setup or cleanup. Never run Git with service privileges
against an agent's configuration.

Serialize registry operations. Process at most eight connections at a
time. Allow five seconds to read a request and five seconds to send a
reply. A lost connection does not cancel a request. Limit each user to
1,024 records so that the list reply fits in one frame.

## WT-03: Dashboard worktrees

[#47](https://github.com/HaasStefan/yeti/issues/47) · [Project pages](task-project.md#wt-03-worktrees) · Implemented

The [guest check](task-project.md#guest-results) used the live daemon.
It compared the reported disk values with `stat -f` and `du`, checked
removal refusals and verified that creation times survived a restart.

Use three additional version 1 operations on the local socket. They
do not change the CLI catalog or the workspace record in CLI replies.
`active` is the stable registry ID of the dashboard's ready view, not
its name. IDs use the workspace name syntax. Under the service lock,
look up this ID for the peer UID. Require Ready, a verified live view
and a current repository grant. Otherwise return `denied`. Keep the lock
for the whole operation. Never accept a path, repository or owner in
these requests.

| Operation | Fields | Success data |
| --- | --- | --- |
| `worktrees` | `active` | `active`, `repo`, `shared_bytes`, `worktrees` and optional `total_bytes`, `available_bytes` |
| `create_worktree` | `active`, `name`, `revision` | Same as `create` for the active repository |
| `remove_worktree` | `active`, `name`, `identity`, `retain` | Same as `remove` after the checks below |

List only the peer's records for the active repository. Sort by name.
Each row has `identity` (stable ID), `name`, `repo`, `commit`, `state`,
`created_ms` and `private_bytes`. Include the active row exactly once.
Record creation time as Unix milliseconds at reservation. Preserve it
across state changes and restarts. Return null for older records with
no timestamp. Do not infer it from the last registry write.

Read the guest data filesystem with `fstatvfs` on the open
`/var/lib/yeti` directory. Multiply `f_blocks` and `f_bavail` by
`f_frsize` for total and user-available bytes. Do not count space
reserved for root as available. Zero available bytes is valid. Omit
both fields if the query fails, the total is zero, the counts disagree
or either product overflows. Never substitute host disk statistics.
Keep these whole-disk values independent of the worktree measurements
and table filters. Other or reserved space is not private allocation.

Measure allocation from file metadata, not logical size. Count 512 bytes
per allocated block, including directory and link metadata. Count each
device and inode pair once. For private bytes, use `upper` (including
private `.git`) and `work` below the record's layers. For shared bytes,
use `tree` and `objects` once per distinct pinned base in the list.
Exclude aliases, lower mounts, merged views, retained copies and service
metadata. Never follow links or cross mounts. These are live estimates,
not a guarantee of space reclaimed. Limit a request to 250,000 entries
and a depth of 128 below each root. Stop starting new entries after one
second. If a walk fails or exceeds a limit, return null for the affected
measurement, not a partial sum.

For removal, match the target name in the same user and repository.
Return `not_found` for a missing or foreign target. Require the exact
`identity` and a different Ready record. Return `conflict` for a stale
ID, the active view or any other state. Only then start
[safe removal](#safe-removal) with the explicit boolean `retain`.
Do not downgrade retention or retry Recovery from the dashboard.
Use `inspect` and the [recovery procedure](#recovery) for blocked views.

## Lifecycle

Use these paths below `/var/lib/yeti`:

- `registry/ID.json` records the owner, name, base key, operation and
  progress. Write a new file, sync it, rename it and sync the directory.
- `layers/ID` holds private layers and [mount identity](overlay.md).
- `bases/REPO/COMMIT` holds the private base. Every record pins its key.
  Collect the base only after retirement of the last record.
- `views/ID/view` is the mount point. `views/ID/objects/pack` contains
  hard links to the sealed pack files, not to the checkout. The agent
  cannot write to the files or their parent. An access control list on
  the root-owned `views/ID` grants traversal to the owner only.
- `staging` holds private copies and bases that await deletion.
- `saved/UID` is a root-owned directory. Only that agent can list and
  traverse it. The agent owns each published copy, not its parent.

Record each transition before its destructive steps.

| State | Action |
| --- | --- |
| Creating | Reserve the name. Pin [source](source.md) and objects. Mount the [view](overlay.md) and initialize [Git](git.md) before granting access. |
| Ready | Expose the path only to the owner. Reject a second create with the same name. |
| Removing | Record the retention choice. Block new access. Keep the layers and pins until release is certain. |
| Recovery | Keep the layers and pins. Report the failed step. Do not expose or delete state that cannot be verified. |

## Safe removal

1. Close the gate. Establish exclusive service access to the layers.
   Use the [release check](overlay.md) before read-only inspection. Exclude
   active writers, open files and other mounts in **all** namespaces,
   including read-only copies. Prevent new users and mounts throughout
   inspection and teardown. If exclusivity is uncertain, stop with `busy`.
2. Inspect the read-only view. Never mount a second overlay on the same
   upper and work directories. Without `retain`, compare the tree and
   private Git state with their initial state. Ignore only disposable
   metadata such as refreshed index timestamps. Return `needs_retention`
   for changes and `failed` for inspection errors.
3. With `retain`, save the full tree and private Git state. Include the
   shared objects and remove the dependency on the alternate store.
   Verify contents, independence and agent ownership before publication.
   Use a unique path under `/var/lib/yeti/saved/UID/` that includes the
   workspace name. Publish the copy there without overwriting another.
   A retry can make a new copy. Never overwrite a previous copy.
4. After a clean check or verified retention, unmount normally. Prove
   that no surviving view or handle can use the layers before deleting
   or reusing them. If proof is missing, return `busy` and keep the layers
   and pins in Recovery. Only after release may cleanup finish and retire
   the record. Record release before deleting any layer. Never reopen a
   released workspace.

A host unmount can succeed while a private mount survives. A read-only
bind remount affects only that mount. Neither proves exclusive access or
release. Validate any kernel mechanism in the VM before relying on it.
Do not assume an OverlayFS option enforces these checks.

## Recovery

On refusal or failure, return to Ready if the original view is intact
and safe to reopen. Otherwise enter Recovery. A full disk or
failed copy verification returns `failed`. Keep the original. Never
publish an unverified copy or use it to authorize cleanup.
If storage fills, free space outside the managed paths before a retry.
Do not remove records, staging directories or layers by hand.

On restart, reconcile records with kernel mounts. Reuse a matching live
view. Remount a recorded pair only after proof of release. Use the boot
identity and the exclusive kernel checks in [WT-02](overlay.md).
Use the pinned base, not the current branch.
Never mount over or remove unknown state.

Take the exclusive data lock and read the registry before cleanup.
Remove only identified service data:

- Remove interrupted `staging/save-*` copies, `staging/retired-*`
  generations and `bases/REPO/.import-*` imports. Verify the service
  name, owner, directory layout and mount boundaries. Never follow a
  link or remove a published copy from `saved`.
- Check all records before collecting a complete base. Keep every
  referenced generation. Check the completion record and pack files.
  If a layer or view has no record, report it and stop base collection.
- For a previous `probe-*`, verify the fixture and overlay identity.
  Close its gate and check release as for a workspace. Keep the probe
  if a private mount survives or identity is uncertain.

Leave unrecognized data in place. Report the path in the service log.

An interrupted create has not granted access. Retire it only after
verified release. If identity is incomplete, keep it for operator
inspection. Never run Git setup again on a published view.

On restart or an owner's `remove` retry, recheck a Recovery record.
Restore a verified workspace to Ready or resume the recorded removal
from the last verified step. If verification fails, report the blocker
and stay in Recovery. Reject a retry without `--retain` as `conflict`
if retention was requested, even after returning to Ready. Reinspect
after renewed access. Never rely on an earlier copy after further edits.

## Local checks

Run `cargo test --locked -p yeti-daemon`.
Check mount propagation, stale copies and unreferenced bases.
Expect the tests to reject malformed records and retention downgrades.
Check that a second record keeps the base pinned. Read the retained
index and history after deletion of the original test store. These tests
do not mount a view.

Run `cargo test --locked -p yeti-protocol -p yeti-cli`. For WT-03, check
the frame scope, timestamp round trip, missing legacy time and stale
removal identity. On Linux, check sparse files, hard links, symbolic
links and partial storage failures. Use the
[guest checks](task-project.md#acceptance-checks) for live views.

## VM checks

Start a service with `PrivateTmp` after a workspace exists. Check that
it does not prevent removal. Stop the daemon during import, retention
and the startup probe. Restart it. Verify cleanup of known copies and
preservation of pinned bases, published copies and unknown paths.

Race two creates and a removal. Check that only one create can own a
name at a time. Test a second UID with the same name and a forged owner.
Restart during import, after mount, with active edits and after saving a
copy. Inject an inspection error, a full disk and a copy mismatch. Check
Ready and Recovery outcomes, reject a downgrade, fix the fault and retry.

Keep a private bind mount alive in another mount namespace. Test both a
writer and a read-only mount with no open files. Removal must not succeed,
reuse the pair or release pins, even across a service restart. Release
the mount and retry. Check the last write, ownership and reference counts.
