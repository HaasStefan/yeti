# Working on TASK-04

Read the [root instructions](../../AGENTS.md) and
[observation contract](../../docs/specs/task-observation.md).
This is a separate Cargo workspace. Check `yeti-fspyd` and
`task_04_probe` with its own lock file. Use the pinned guest build:
`nix build --no-update-lock-file --no-link -L .#task_07_vm`.
Run live checks only in a disposable dedicated NixOS guest.
