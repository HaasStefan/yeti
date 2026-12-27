# VERIFY-01: Removal safety

[Feature map](../feature-map.md) · In progress · [#26](https://github.com/HaasStefan/yeti/issues/26)

Check the [daemon](daemon.md#safe-removal) from two Ready workspaces
that share one base. Serialize requests. Let each owner edit a writable
view. Track whether the revision matches the baseline and whether a
verified copy is current. Each edit makes previous copies stale.

Record Removing before inspection. Interrupt or fail inspection, copying,
publication, unmount, registry updates and cleanup. A failed registry
update can leave the old or the new record visible. Restart from the
records, not the interrupted request. Retry either removal choice, even
if the reply was lost.

Require these results:

- Reject a downgrade after the daemon records retention, even after
  recovery. Recheck the revision after renewed access.
- Never release on a busy or unknown mount, a failed check or an
  incomplete save. Changes require a verified copy of this revision.
- Record Released before deleting layers. Never reopen Released.
  Keep the base until both records are gone.

## Checks and limits

Run `cargo test --locked -p yeti-daemon --test verify_01_removal -- --nocapture`.
The checker calls the daemon's request, inspection, release, recovery
and pin rules. It tracks edits, copies, access and retention promises
separately from the records. It explores transitions until no new state
remains. Expect counts, recovery examples and a trace for a deliberate
fault that treats changes as clean. The [factory](factory.md) runs
`cargo test --locked --workspace` on pull requests and main.

The model checks removal decisions, not creation, progress or arbitrary
numbers of workspaces. It allows recovery of either record or a retry
at each request boundary. It treats partial copies as unusable and
models only the last verified copy. Assume atomic record replacement, accurate
[mount checks](overlay.md#release-and-recovery), exclusive inspection,
accurate fingerprints and independent, durable copies on successful
retention. It does not prove the service wiring, Linux, Git, storage
or actions outside the service. Use the [VM checks](environment.md#test-the-service)
to test real interruption, saved content, isolation and cleanup.
