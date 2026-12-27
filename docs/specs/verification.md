# VERIFY-01: Removal safety

[Feature map](../feature-map.md) · Implemented · [#26](https://github.com/HaasStefan/yeti/issues/26)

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

## Rust model

Run `cargo test --locked -p yeti-daemon --test verify_01_removal -- --nocapture`.
The [model at `155f832`](https://github.com/HaasStefan/yeti/blob/155f832c73e360a95d75536226813b0062ea3cbd/packages/daemon/tests/verify_01_removal.rs)
calls the [daemon rules](https://github.com/HaasStefan/yeti/blob/155f832c73e360a95d75536226813b0062ea3cbd/packages/daemon/src/verify_01_removal.rs)
for requests, inspection, release, recovery and pins. It tracks edits,
copies, access and retention promises separately from the records.

- [verify_01_removal_fixed_point](https://github.com/HaasStefan/yeti/blob/155f832c73e360a95d75536226813b0062ea3cbd/packages/daemon/tests/verify_01_removal.rs#L445)
  checked 36,858 reachable states and 232,469 transitions. It stopped
  when no new state remained, not at a preset depth.
- [verify_01_detects_discarding_changes](https://github.com/HaasStefan/yeti/blob/155f832c73e360a95d75536226813b0062ea3cbd/packages/daemon/tests/verify_01_removal.rs#L450)
  deliberately treated changes as clean. The checker caught release
  without a verified copy in five steps: edit, remove, compare, unmount,
  record release.

## Service interruption

Run `nix build --no-update-lock-file -L .#checks.x86_64-linux.d_01_vm`
on a [Linux host with KVM](environment.md#test-the-service).
[verify_01_interrupted_retention](https://github.com/HaasStefan/yeti/blob/5401e05eee6a57a823ac0190412dc35afcb4c667/nix/d_01_vm.py#L462)
uses [verify_01_interrupt.py](https://github.com/HaasStefan/yeti/blob/5401e05eee6a57a823ac0190412dc35afcb4c667/nix/verify_01_interrupt.py)
to kill the daemon when it opens the shared Git pack. On restart, expect
the daemon to remove the partial copy and keep the workspaces isolated.
After retry and base removal, check both saved trees and Git histories.

The [VM passed at `5401e05`](https://github.com/HaasStefan/yeti/actions/runs/52118487593),
before the removal refactor. The [factory](factory.md) reruns the VM
and `cargo test --locked --workspace` on pull requests and main.

## Limits

The model checks removal decisions, not creation, progress or arbitrary
numbers of workspaces. It allows recovery of either record or a retry
at each request boundary. It treats partial copies as unusable and
models only the last verified copy. Assume atomic record replacement, accurate
[mount checks](overlay.md#release-and-recovery), exclusive inspection,
accurate fingerprints and independent, durable copies on successful
retention. It does not prove the service wiring, Linux, Git, storage
or actions outside the service.
