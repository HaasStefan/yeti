# D-01: Daemon and recovery

[Feature map](../feature-map.md) · Planned

The [NixOS service](environment.md) owns the workspace registry, permissions,
mounts and cleanup. The [CLI](cli.md) sends requests. It cannot perform
mount operations on behalf of the service.

## Local protocol

Use a group-restricted Unix stream socket at `/run/yeti/daemon.sock`.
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

## Lifecycle

Persist the owner, name, base key, layer paths, mount identity and intended
operation. Record each transition before its destructive steps. Serialize
changes per workspace. Protect base references against concurrent collection.

| State | Action |
| --- | --- |
| Creating | Reserve the name. Pin [source](source.md) and objects. Mount the [view](overlay.md) and initialize [Git](git.md) before granting access. |
| Ready | Expose the path only to the owner. Reject a second create with the same name. |
| Removing | Record the retention choice. Block new access. Keep the layers and pins until release is certain. |
| Recovery | Keep the layers and pins. Report the failed step. Do not expose or delete state that cannot be verified. |

## Safe removal

1. Establish exclusive service access to the existing view. Exclude
   active writers, open files and other mounts in **all** namespaces,
   including read-only copies. Prevent new users and mounts throughout
   inspection and teardown. If exclusivity is uncertain, stop with `busy`.
2. Inspect the existing view. Never mount a second overlay on the same
   upper and work directories. Without `retain`, compare the tree and
   private Git state with their initial state. Ignore only disposable
   metadata such as refreshed index timestamps. Return `needs_retention`
   for changes and `failed` for inspection errors.
3. With `retain`, save the full tree and private Git state. Include the
   shared objects and remove the dependency on the alternate store.
   Verify contents, independence and agent ownership before publication.
   Record a unique path under `/var/lib/yeti/saved/UID/` that includes
   the workspace name. Publish the copy there without overwriting another.
4. After a clean check or verified retention, unmount normally. Prove
   that no surviving view or handle can use the layers before deleting
   or reusing them. If proof is missing, return `busy` and keep the layers
   and pins in Recovery. Only after release may cleanup finish and retire
   the record.

A host unmount can succeed while a private mount survives. A read-only
bind remount affects only that mount. Neither proves exclusive access or
release. Validate any kernel mechanism in the VM before relying on it.
Do not assume an OverlayFS option enforces these checks.

## Recovery

On refusal or failure, return to Ready if the original view is intact
and safe to reopen. Otherwise enter Recovery. A full disk or
failed copy verification returns `failed`. Keep the original. Never
publish an unverified copy or use it to authorize cleanup.

On restart, reconcile records with kernel mounts. Reuse a matching live
view. Remount the recorded pair only after proof of release, for example
after a verified VM reboot. Use the pinned base, not the current branch.
Never mount over or remove unknown state.

On restart or an owner's `remove` retry, recheck a Recovery record.
Restore a verified workspace to Ready or resume the recorded removal
from the last verified step. If verification fails, report the blocker
and stay in Recovery. Reject a retry without `--retain` as `conflict`
if retention was requested, even after returning to Ready. Reinspect
after renewed access. Never rely on an earlier copy after further edits.

## VM checks

Race two creates and a removal. Check that only one create can own a
name at a time. Test a second UID with the same name and a forged owner.
Restart during import, after mount, with active edits and after saving a
copy. Inject an inspection error, a full disk and a copy mismatch. Check
Ready and Recovery outcomes, reject a downgrade, fix the fault and retry.

Keep a private bind mount alive in another mount namespace. Test both a
writer and a read-only mount with no open files. Removal must not succeed,
reuse the pair or release pins, even across a service restart. Release
the mount and retry. Check the last write, ownership and reference counts.
