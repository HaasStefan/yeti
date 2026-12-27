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
| Removing | Block new access. Use a normal unmount to exclude active writers. On a busy mount, restore access and return `busy`. |
| Recovery | Keep the layers and pins. Report the failed step. Do not expose or delete state that cannot be verified. |

After unmount, mount the same layers in a service-only location for
inspection. Compare the files and private Git state with the initial
state. Ignore only disposable metadata such as refreshed index timestamps.
Without `retain`, restore the view and return `needs_retention` if changes
exist or the check is inconclusive.

With `retain` set, save the full merged tree and private Git state instead.
Include the shared objects and remove the dependency on the alternate
store in the copy. Verify the copy before publishing it in the owner's
`/var/lib/yeti/saved/UID/` directory. Use a unique name that includes
the workspace name. If this fails, keep the original. Never overwrite
a previous copy.

Unmount the inspection view. Only after a clean check or verified retention
may the service remove private layers, release references and retire the
record. Record the retained path before cleanup.

## Restart and VM checks

Reconcile records with kernel mounts before accepting requests. Reuse a
matching live mount. If the VM rebooted, remount the recorded pair with
the same base, not the current branch. Resume only verified steps. In
case of a mismatch, enter recovery. Never mount over an unknown directory
or delete an unknown mount.

Race two creates and a removal. Check that only one create can own a
name at a time. Test a second UID with the same name and a forged owner.
Restart during import, after mount, with active edits and after saving a
copy. Simulate a full disk during retention. Retry removal after recovery.
Check file contents, ownership, mount count and reference counts each time.
