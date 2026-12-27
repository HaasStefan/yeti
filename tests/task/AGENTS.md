# Checking Yeti Task samples

Follow the [root instructions](../../AGENTS.md). Start with
[TASK-07](../../docs/specs/task-fixtures.md). Use the native command
for sample changes and the Linux test machine for Yeti behavior.

Keep the [graph](workspace/.yeti/tasks.ts), package tests and
[runner](task_07.mjs) in sync. After dependency changes, regenerate
the pnpm lock from `workspace/`. Compare the installed package paths
with [the fixture build](fixtures.nix). Check nested package versions.
Do not add installed dependencies or generated output to Git.
