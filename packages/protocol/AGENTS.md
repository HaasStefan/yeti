# Working on the local protocol

Follow the [root instructions](../../AGENTS.md). Check the
[CLI](../../docs/specs/cli.md) and [daemon](../../docs/specs/daemon.md)
contracts together. Keep the wire format and input checks here.
Keep repository lookup and ownership checks in the daemon.

Use `read_request`, `write_request`, `read_reply` and `write_reply` at
the socket boundary. Do not call Serde directly there. The frame reader
checks the original fields for duplicates. It then compares the input
with the typed JSON to reject alternate forms such as numeric commands
or arrays in place of records.

Run `cargo test --locked -p yeti-protocol -p yeti-cli`. Test the bytes
from a peer as well as requests from the CLI. Include incomplete lines,
unknown fields and invalid replies. Check both ends before you change
the protocol version.

Check [WT-03](../../docs/specs/daemon.md#wt-03-dashboard-worktrees) in
`tests/wt_03_worktrees.rs`. Compare the dashboard frames with the
unchanged CLI catalog and the [project API](../../docs/specs/task-api.md#worktrees).
