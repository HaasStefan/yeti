# Working on Yeti Task

Follow the [root instructions](../../AGENTS.md). Start with the
[execution contract](../../docs/specs/task-runtime.md) and the
[shared records](src/model.rs).

- [Task CLI](src/task_01_cli.rs): compare `yeti task schema` with the
  [published interface](../../docs/public/schemas/task-cli-v1.schema.json).
  Check [guest dispatch](../cli/src/main.rs) separately.
- [Engine](src/task_01_engine.rs): trace a run through the
  [resolver](src/task_03_graph.rs), [scheduler](src/task_06_schedule.rs),
  [observer](src/task_04_spy.rs) and [cache](src/task_05_cache.rs).
  Check [TASK-01](../../docs/specs/task.md) in the Linux guest.
- [History](src/task_05_history.rs) and [server](src/task_02_server.rs):
  compare saved runs with [TASK-02](../../docs/specs/task-insights.md)
  and the [dashboard API](../../docs/specs/task-api.md).
- [Yeti CI](../ci/AGENTS.md): check [peer identity and evidence](tests/task_01_peers.rs)
  and [cache transfers](tests/task_05_cache_ci.rs) against the
  [CI contract](../../docs/specs/ci.md). Keep the [runner guide](../../docs/ci.md)
  separate from local Task commands.

Run `cargo test --locked -p yeti-task --test task_01_cli` with Node.js
22.23 or newer for [command tests](tests/task_01_cli.rs). Select the
matching [integration test](tests/) for each module you change. Report
local tests and guest checks separately.
