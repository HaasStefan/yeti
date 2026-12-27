# Working on the CLI

Follow the [root instructions](../../AGENTS.md). Compare the
[command contract](../../docs/specs/cli.md) with the
[service protocol](../../docs/specs/daemon.md) before changing either.

Keep [AX-01](../../docs/specs/cli.md#ax-01-offline-discovery) offline.
Check help and schema output byte for byte. Test service replies against
the schemas in the VM. Keep recovery actions usable without parsing text.

Test commands as an agent, not as the service user. Capture standard
output, standard error and exit status separately. Parse the JSON and
check the actual workspace state. Include an unavailable service and
a lost reply. Update command examples with the tested results.

Use `cargo test --locked -p yeti-cli` for local socket tests. Keep
protocol validation in [yeti-protocol](../protocol/AGENTS.md). Check
workspace state in the VM, not with a simulated service.

For [Yeti Containers](../../docs/specs/containers.md), compare
[host commands](src/con_03_host.rs) and [guest commands](src/con_04_exchange.rs)
with the [catalog](src/con_03_schema.rs). Check `yeti schema containers`
against the [published configuration schema](../../docs/public/schemas/container-v1.schema.json).
Run [host](tests/con_03_host.rs) and [exchange](tests/con_04_exchange.rs)
tests with the CLI suite. Check Windows and Linux targets separately.
Keep cross-build results separate from native VM results.
