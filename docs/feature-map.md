# Yeti feature map

Yeti Worktrees runs on [NixOS](getting-started.md) or in a
[Yeti Container](containers.md). Both prerequisites for Yeti Task are
complete: [Worktrees (#14)](https://github.com/HaasStefan/yeti/issues/14)
and [Containers (#20)](https://github.com/HaasStefan/yeti/issues/20).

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
| OBS-01 | [Optional eBPF observation](specs/observation.md) | Tested experiment | [#1](https://github.com/HaasStefan/yeti/issues/1) |
| CACHE-01 | [Prebuilt outputs](specs/cache.md) | Tested experiment | [#10](https://github.com/HaasStefan/yeti/issues/10) |
| CON-01 | [Yeti Containers](specs/containers.md) · [Setup](containers.md) | Verified | [#20](https://github.com/HaasStefan/yeti/issues/20) |
| CON-02 | [Boot image](specs/containers.md#con-02-boot-image) | Verified | [#30](https://github.com/HaasStefan/yeti/issues/30) |
| CON-03 | [Host lifecycle](specs/containers.md#con-03-host-lifecycle) · [Commands](specs/cli.md#container-commands) | Verified | [#31](https://github.com/HaasStefan/yeti/issues/31) |
| CON-04 | [Git exchange](specs/containers.md#con-04-git-exchange) | Verified | [#32](https://github.com/HaasStefan/yeti/issues/32) |
| CON-05 | [Platform verification](specs/containers.md#con-05-platform-verification) | Verified | [#33](https://github.com/HaasStefan/yeti/issues/33) |
| TASK-01 | [Yeti Task](specs/task.md) | In progress | [#19](https://github.com/HaasStefan/yeti/issues/19) |
| TASK-02 | [Run history and task graph inspector](specs/task-insights.md) | In progress | [#28](https://github.com/HaasStefan/yeti/issues/28) |
| CI-01 | [Yeti CI: remote cache and distributed execution](specs/task.md#distributed-execution) | Planned after TASK-01 | [#18](https://github.com/HaasStefan/yeti/issues/18) |

## Code and checks

The [factory run for `10576e0`](https://github.com/HaasStefan/yeti/actions/runs/52121447361)
passed the build, Rust tests and both virtual machine (VM) checks.
The [service VM](https://github.com/HaasStefan/yeti/blob/main/nix/d_01_vm.nix)
passed all 14 [subtests](https://github.com/HaasStefan/yeti/blob/main/nix/d_01_vm.py).
The table lists these after the Rust suites for WT-01 through VERIFY-01.

PERF-01 runs separately. The [full run for `cab4d2f`](https://github.com/HaasStefan/yeti/actions/runs/52117766201)
produced 18 records. See [measured disk use](specs/storage.md#measured-disk-use).

The [OBS-01](https://github.com/HaasStefan/yeti/actions/runs/52138726338)
and [CACHE-01](https://github.com/HaasStefan/yeti/actions/runs/52138726357)
VM trials passed at `a3aa495` in [#42](https://github.com/HaasStefan/yeti/pull/42).
Neither experiment is part of the Yeti service.

For CON-01 through CON-05, the [factory](https://github.com/HaasStefan/yeti/actions/runs/52134102788)
and [native workflow](https://github.com/HaasStefan/yeti/actions/runs/52134102799)
passed at `ec3d055`. See the [verified hosts and accelerators](specs/containers.md#con-05-platform-verification).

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
| OBS-01 | [Loader](https://github.com/HaasStefan/yeti/blob/main/experiments/observation/src/main.rs) · [Probe](https://github.com/HaasStefan/yeti/blob/main/experiments/observation/probe/src/main.rs) · [obs_01.sh](https://github.com/HaasStefan/yeti/blob/main/experiments/observation/obs_01.sh) · [VM](https://github.com/HaasStefan/yeti/blob/main/nix/obs_01_vm.nix) | [Workflow](https://github.com/HaasStefan/yeti/blob/main/.github/workflows/observation.yml) · [obs_01_vm.py](https://github.com/HaasStefan/yeti/blob/main/nix/obs_01_vm.py): `obs_01_prerequisites`, `obs_01_off`, `obs_01_on`, `obs_01_unavailable`, `obs_01_loss` |
| CACHE-01 | [cache_01](https://github.com/HaasStefan/yeti/blob/main/experiments/cache/src/cache_01.rs) · [Manifest](https://github.com/HaasStefan/yeti/blob/main/experiments/cache/src/cache_01_manifest.rs) · [VM](https://github.com/HaasStefan/yeti/blob/main/nix/cache_01.nix) | [cache_01_requires_complete_manifest_and_cold_digest](https://github.com/HaasStefan/yeti/blob/main/experiments/cache/tests/cache_01.rs) · [Workflow](https://github.com/HaasStefan/yeti/blob/main/.github/workflows/cache-experiment.yml) · [cache_01_vm.py](https://github.com/HaasStefan/yeti/blob/main/nix/cache_01_vm.py): `cache_01_source_control`, `cache_01_reuse_and_invalidation` |
| CON-01 | [Native client](https://github.com/HaasStefan/yeti/blob/main/packages/cli/src/main.rs) · [Host lifecycle](https://github.com/HaasStefan/yeti/blob/main/packages/containers/src/con_03_host.rs) · [Git exchange](https://github.com/HaasStefan/yeti/blob/main/packages/exchange/src/con_04_exchange.rs) | [con_05_native_lifecycle](https://github.com/HaasStefan/yeti/blob/main/tests/containers/con_05.rs): two worktrees, restart, rebuild and return of a commit |
| CON-02 | [containerImage](https://github.com/HaasStefan/yeti/blob/main/flake.nix) · [con_02_image.nix](https://github.com/HaasStefan/yeti/blob/main/nix/con_02_image.nix) · [con_02_guest.nix](https://github.com/HaasStefan/yeti/blob/main/nix/con_02_guest.nix) · [con_02_volume.nix](https://github.com/HaasStefan/yeti/blob/main/nix/con_02_volume.nix) | [con_02_volume](https://github.com/HaasStefan/yeti/blob/main/nix/con_02_volume.nix) in [fact_01_check](https://github.com/HaasStefan/yeti/blob/main/.github/workflows/factory.yml) · [image](https://github.com/HaasStefan/yeti/blob/main/.github/workflows/containers.yml) · [con_05_native_lifecycle](https://github.com/HaasStefan/yeti/blob/main/tests/containers/con_05.rs) |
| CON-03 | [CLI](https://github.com/HaasStefan/yeti/blob/main/packages/cli/src/con_03_host.rs) · [con_03_schema](https://github.com/HaasStefan/yeti/blob/main/packages/cli/src/con_03_schema.rs) · [con_03_config](https://github.com/HaasStefan/yeti/blob/main/packages/cli/src/con_03_config.rs) · [JSON Schema v1](https://github.com/HaasStefan/yeti/blob/main/docs/public/schemas/container-v1.schema.json) | [CLI tests](https://github.com/HaasStefan/yeti/blob/main/packages/cli/tests/con_03_host.rs): `con_03_offline_catalog`, `con_03_config_before_host_changes`, `con_03_rebuild_validates_current_settings_but_start_uses_saved_settings`, `con_03_lifecycle_without_image`, `con_03_non_unix_local_service` |
| CON-03 | [con_03_host](https://github.com/HaasStefan/yeti/blob/main/packages/containers/src/con_03_host.rs) · [state](https://github.com/HaasStefan/yeti/blob/main/packages/containers/src/state.rs) · [platform](https://github.com/HaasStefan/yeti/blob/main/packages/containers/src/platform.rs) · [boot](https://github.com/HaasStefan/yeti/blob/main/packages/containers/src/boot.rs) · [SSH](https://github.com/HaasStefan/yeti/blob/main/packages/containers/src/ssh.rs) | [Host tests](https://github.com/HaasStefan/yeti/blob/main/packages/containers/tests/con_03_host.rs): `con_03_rejects_untrusted_images_and_invalid_resources`, `con_03_preserves_disks_and_refuses_uncertain_transitions`, `con_03_isolates_names_and_rejects_changed_keys`, `con_03_reports_keygen_failure_without_disclosing_output` |
| CON-03 | [Guest launch](https://github.com/HaasStefan/yeti/blob/main/packages/containers/src/boot.rs) · [Process ownership](https://github.com/HaasStefan/yeti/blob/main/packages/containers/src/platform.rs) · [Rebuild](https://github.com/HaasStefan/yeti/blob/main/packages/containers/src/con_03_host.rs) | [Lifecycle tests](https://github.com/HaasStefan/yeti/blob/main/packages/containers/tests/con_03_host.rs) with a [simulated guest](https://github.com/HaasStefan/yeti/blob/main/packages/containers/tests/support/guest.rs): `con_03_detached_guest_releases_launcher_output`, `con_03_retries_unverified_boot_and_ignores_reused_pids`, `con_03_rebuilds_explicit_settings_and_pins_start_image` |
| CON-04 | [CLI](https://github.com/HaasStefan/yeti/blob/main/packages/cli/src/con_04_exchange.rs) · [con_04_exchange](https://github.com/HaasStefan/yeti/blob/main/packages/exchange/src/con_04_exchange.rs) · [guest](https://github.com/HaasStefan/yeti/blob/main/packages/exchange/src/guest.rs) | [CLI tests](https://github.com/HaasStefan/yeti/blob/main/packages/cli/tests/con_04_exchange.rs): `con_04_rejects_invalid_commands_before_connection`, `con_04_requires_running_guest` · [con_04_vm_errors_exec_status_and_bounded_replies](https://github.com/HaasStefan/yeti/blob/main/packages/exchange/tests/con_04_exchange.rs) |
| CON-04 | [Git packs and references](https://github.com/HaasStefan/yeti/blob/main/packages/exchange/src/git.rs) · [Transfer limits](https://github.com/HaasStefan/yeti/blob/main/packages/exchange/src/process.rs) | [Exchange tests](https://github.com/HaasStefan/yeti/blob/main/packages/exchange/tests/con_04_exchange.rs): `con_04_sync_pins_committed_or_explicit_dirty_input`, `con_04_rejects_unsupported_object_format_and_ambiguous_revisions`, `con_04_export_verifies_complete_pack_and_creates_only_one_ref` · [con_04_import_refuses_live_changes_and_divergence](https://github.com/HaasStefan/yeti/blob/main/packages/exchange/src/git.rs) |
| CON-05 | [containers.yml](https://github.com/HaasStefan/yeti/blob/main/.github/workflows/containers.yml): `image`, `con_05` | [con_05_native_lifecycle](https://github.com/HaasStefan/yeti/blob/main/tests/containers/con_05.rs): [Linux KVM](https://github.com/HaasStefan/yeti/actions/runs/52134102799/job/161208643114), [macOS TCG](https://github.com/HaasStefan/yeti/actions/runs/52134102799/job/161208643145), [Windows TCG](https://github.com/HaasStefan/yeti/actions/runs/52134102799/job/161208643109) and [local macOS HVF](specs/containers.md#con-05-platform-verification) |
