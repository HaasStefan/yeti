# Working on the CLI

Follow the [root instructions](../../AGENTS.md). Compare the
[command contract](../../docs/specs/cli.md) with the
[service protocol](../../docs/specs/daemon.md) before changing either.

Test commands as an agent, not as the service user. Capture standard
output, standard error and exit status separately. Parse the JSON and
check the actual workspace state. Include an unavailable service and
a lost reply. Update command examples with the tested results.
