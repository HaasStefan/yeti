# Yeti feature map

Yeti Worktrees runs on [NixOS](getting-started.md).
**TASK-01 and TASK-02 are blocked** until both [Worktrees (#14)](https://github.com/HaasStefan/yeti/issues/14)
and [Containers (#20)](https://github.com/HaasStefan/yeti/issues/20) are complete.

**Implemented** means the code exists. **Verified** means the specified
checks passed. Neither status confirms a release.

| ID | Specification | State | Issue |
| --- | --- | --- | --- |
| FACT-01 | [Software factory](specs/factory.md) | Implemented | [#15](https://github.com/HaasStefan/yeti/issues/15) |
| DOCS-01 | [Website brand](specs/brand.md) | Verified | [#16](https://github.com/HaasStefan/yeti/issues/16) |
| DOCS-02 | [Roadmap](specs/brand.md#docs-02-roadmap) | Verified | [#21](https://github.com/HaasStefan/yeti/issues/21) |
| ENV-01 | [NixOS machine](specs/environment.md) | Implemented | [#4](https://github.com/HaasStefan/yeti/issues/4) |
| WT-01 | [Committed source](specs/source.md) | Implemented | [#5](https://github.com/HaasStefan/yeti/issues/5) |
| WT-02 | [Writable views](specs/overlay.md) | Implemented | [#3](https://github.com/HaasStefan/yeti/issues/3) |
| GIT-01 | [Private Git state](specs/git.md) | Implemented | [#6](https://github.com/HaasStefan/yeti/issues/6) |
| D-01 | [Daemon and recovery](specs/daemon.md) | Implemented | [#9](https://github.com/HaasStefan/yeti/issues/9) |
| CLI-01 | [Command line](specs/cli.md) | Implemented | [#8](https://github.com/HaasStefan/yeti/issues/8) |
| AX-01 | [Offline discovery](specs/cli.md#ax-01-offline-discovery) | Implemented | [#25](https://github.com/HaasStefan/yeti/issues/25) |
| VERIFY-01 | [Removal safety and crash recovery](specs/verification.md) | Implemented | [#26](https://github.com/HaasStefan/yeti/issues/26) |
| PERF-01 | [Large repository benchmarks](specs/storage.md) | Implemented | [#11](https://github.com/HaasStefan/yeti/issues/11) |
| PERF-02 | [Benchmark charts](specs/storage.md#perf-02-benchmark-charts) | Verified | [#34](https://github.com/HaasStefan/yeti/issues/34) |
| OBS-01 | [Optional eBPF observation](specs/observation.md) | Research | [#1](https://github.com/HaasStefan/yeti/issues/1) |
| CACHE-01 | [Prebuilt outputs](specs/cache.md) | Research | [#10](https://github.com/HaasStefan/yeti/issues/10) |
| CON-01 | [Yeti Containers](specs/containers.md) | In progress | [#20](https://github.com/HaasStefan/yeti/issues/20) |
| CON-02 | [Boot image](specs/containers.md#con-02-boot-image) | In progress | [#30](https://github.com/HaasStefan/yeti/issues/30) |
| CON-03 | [Host lifecycle](specs/containers.md#con-03-host-lifecycle) | In progress | [#31](https://github.com/HaasStefan/yeti/issues/31) |
| CON-04 | [Git exchange](specs/containers.md#con-04-git-exchange) | In progress | [#32](https://github.com/HaasStefan/yeti/issues/32) |
| CON-05 | [Platform verification](specs/containers.md#con-05-platform-verification) | In progress | [#33](https://github.com/HaasStefan/yeti/issues/33) |
| TASK-01 | [Yeti Task](specs/task.md) | **Blocked** | [#19](https://github.com/HaasStefan/yeti/issues/19) |
| TASK-02 | [Run history and task graph inspector](specs/task-insights.md) | **Blocked** | [#28](https://github.com/HaasStefan/yeti/issues/28) |
| CI-01 | [Yeti CI: remote cache and distributed execution](specs/task.md#distributed-execution) | Planned after TASK-01 | [#18](https://github.com/HaasStefan/yeti/issues/18) |

## Code and checks

The [factory run for `10576e0`](https://github.com/HaasStefan/yeti/actions/runs/52121447361)
passed the build, Rust tests and both virtual machine (VM) checks.
The [service VM](https://github.com/HaasStefan/yeti/blob/main/nix/d_01_vm.nix)
passed all 14 [subtests](https://github.com/HaasStefan/yeti/blob/main/nix/d_01_vm.py).
The table lists these after the Rust suites for WT-01 through VERIFY-01.

PERF-01 runs separately. The [full run for `cab4d2f`](https://github.com/HaasStefan/yeti/actions/runs/52117766201)
produced 18 records. See [measured disk use](specs/storage.md#measured-disk-use).

| ID | Code | Checks |
| --- | --- | --- |
| FACT-01 | [flake.nix](https://github.com/HaasStefan/yeti/blob/main/flake.nix) · [fact_01_workspace.nix](https://github.com/HaasStefan/yeti/blob/main/nix/fact_01_workspace.nix) | [fact_01_check](https://github.com/HaasStefan/yeti/blob/main/.github/workflows/factory.yml) |
| DOCS-01 | [docs_01_brand.css](https://github.com/HaasStefan/yeti/blob/main/docs/.vitepress/theme/docs_01_brand.css) | [Manual checks](specs/brand.md#manual-checks) passed in both themes |
| DOCS-02 | [Roadmap](roadmap.md) · [docs_02_roadmap.css](https://github.com/HaasStefan/yeti/blob/main/docs/.vitepress/theme/docs_02_roadmap.css) | [Roadmap checks](specs/brand.md#roadmap-checks) passed in both themes |
| ENV-01 | [env_01_machine.nix](https://github.com/HaasStefan/yeti/blob/main/nix/env_01_machine.nix) · [env_01_vm.nix](https://github.com/HaasStefan/yeti/blob/main/nix/env_01_vm.nix) | [env_01_vm.py](https://github.com/HaasStefan/yeti/blob/main/nix/env_01_vm.py) · `env_01_extension`, `env_01_unavailable`, `env_01_overlay` |
| WT-01 | [wt_01_source](https://github.com/HaasStefan/yeti/blob/main/packages/worktree/src/wt_01_source.rs) | [wt_01_source](https://github.com/HaasStefan/yeti/blob/main/packages/worktree/tests/wt_01_source.rs) · `wt_01_shared_commit` |
| WT-02 | [wt_02_overlay](https://github.com/HaasStefan/yeti/blob/main/packages/worktree/src/wt_02_overlay.rs) · [kernel](https://github.com/HaasStefan/yeti/blob/main/packages/worktree/src/wt_02_overlay/kernel.rs) | [wt_02_overlay](https://github.com/HaasStefan/yeti/blob/main/packages/worktree/tests/wt_02_overlay.rs) · `wt_02_overlay_privileged` |
| GIT-01 | [git_01_private](https://github.com/HaasStefan/yeti/blob/main/packages/worktree/src/git_01_private.rs) | [git_01_private](https://github.com/HaasStefan/yeti/blob/main/packages/worktree/tests/git_01_private.rs) · `git_01_private_commits`, `git_01_independent_retention_and_cleanup` |
| D-01 | [d_01_service.nix](https://github.com/HaasStefan/yeti/blob/main/nix/d_01_service.nix) · [d_01_service](https://github.com/HaasStefan/yeti/blob/main/packages/daemon/src/d_01_service.rs) · [d_01_protocol](https://github.com/HaasStefan/yeti/blob/main/packages/protocol/src/d_01_protocol.rs) | [d_01_protocol](https://github.com/HaasStefan/yeti/blob/main/packages/protocol/tests/d_01_protocol.rs) · `d_01_service_start`, `d_01_concurrent_create`, `d_01_private_tmp_unmount` |
| D-01 | [d_01_registry](https://github.com/HaasStefan/yeti/blob/main/packages/daemon/src/d_01_registry.rs) · [d_01_retention](https://github.com/HaasStefan/yeti/blob/main/packages/daemon/src/d_01_retention.rs) · [recovery](https://github.com/HaasStefan/yeti/blob/main/packages/daemon/src/d_01_service/recovery.rs) · [d_01_cleanup](https://github.com/HaasStefan/yeti/blob/main/packages/daemon/src/d_01_cleanup.rs) | [d_01_recovery](https://github.com/HaasStefan/yeti/blob/main/packages/daemon/tests/d_01_recovery.rs) · `d_01_busy_file_and_clean_removal`, `d_01_failed_retention`, `d_01_disk_full_retention_retry`, `d_01_private_bind_restart` |
| CLI-01 | [cli_01_client](https://github.com/HaasStefan/yeti/blob/main/packages/cli/src/cli_01_client.rs) | [cli_01_commands](https://github.com/HaasStefan/yeti/blob/main/packages/cli/tests/cli_01_commands.rs) · `cli_01_invalid_and_denied` |
| AX-01 | [ax_01_schema](https://github.com/HaasStefan/yeti/blob/main/packages/cli/src/ax_01_schema.rs) | [cli_01_commands](https://github.com/HaasStefan/yeti/blob/main/packages/cli/tests/cli_01_commands.rs): `ax_01_offline_discovery`, `ax_01_invalid_discovery_is_local` · [ax_01_schema](https://github.com/HaasStefan/yeti/blob/main/nix/d_01_vm.py) |
| VERIFY-01 | [verify_01_removal](https://github.com/HaasStefan/yeti/blob/main/packages/daemon/src/verify_01_removal.rs) | [verify_01_removal](https://github.com/HaasStefan/yeti/blob/main/packages/daemon/tests/verify_01_removal.rs): `verify_01_removal_fixed_point`, `verify_01_detects_discarding_changes` · [verify_01_interrupted_retention](https://github.com/HaasStefan/yeti/blob/main/nix/d_01_vm.py) · [verify_01_interrupt.py](https://github.com/HaasStefan/yeti/blob/main/nix/verify_01_interrupt.py) |
| PERF-01 | [perf_01](https://github.com/HaasStefan/yeti/blob/main/benchmarks/src/perf_01.rs) · [disk.rs](https://github.com/HaasStefan/yeti/blob/main/benchmarks/src/disk.rs) · [report.rs](https://github.com/HaasStefan/yeti/blob/main/benchmarks/src/report.rs) | [perf_01](https://github.com/HaasStefan/yeti/blob/main/benchmarks/tests/perf_01.rs): `perf_01_linked_worktrees`, `perf_01_full_source`, `perf_01_rejects_incomplete_release` |
| PERF-01 | [perf_01.nix](https://github.com/HaasStefan/yeti/blob/main/nix/perf_01.nix) · [benchmarks.yml](https://github.com/HaasStefan/yeti/blob/main/.github/workflows/benchmarks.yml) | [perf_01_vm.py](https://github.com/HaasStefan/yeti/blob/main/nix/perf_01_vm.py) · `perf_01_smoke`, `perf_01_full` · [Reports](https://github.com/HaasStefan/yeti/actions/workflows/benchmarks.yml) |
| PERF-02 | [Perf02Charts.vue](https://github.com/HaasStefan/yeti/blob/main/docs/.vitepress/theme/Perf02Charts.vue) | [Chart checks](specs/storage.md#chart-checks) passed in both themes |
