# Working on Git exchange

Follow the [root instructions](../../AGENTS.md). Check the
[CON-04 contract](../../docs/specs/containers.md#con-04-git-exchange)
and the [Git isolation rules](../../docs/specs/git.md).

Run `cargo test --locked -p yeti-exchange`. Compare the host index,
files and refs before and after each exchange. Check failures as well
as success. Test privilege changes and live views in the guest.
