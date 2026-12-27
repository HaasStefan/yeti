# Yeti feature map

Release goal: a working Yeti stack for NixOS ([#14](https://github.com/HaasStefan/yeti/issues/14)).
**In progress** means work has started. **Verified** means the specified
checks passed. It does not mean the feature shipped. **Research** means
the experiment has no result yet.

| ID | Specification | State | Issue |
| --- | --- | --- | --- |
| FACT-01 | [Software factory](specs/factory.md) | In progress | [#15](https://github.com/HaasStefan/yeti/issues/15) |
| DOCS-01 | [Website brand](specs/brand.md) | Verified | [#16](https://github.com/HaasStefan/yeti/issues/16) |
| DOCS-02 | [Roadmap](specs/brand.md#docs-02-roadmap) | Verified | [#21](https://github.com/HaasStefan/yeti/issues/21) |
| ENV-01 | [NixOS machine](specs/environment.md) | In progress | [#4](https://github.com/HaasStefan/yeti/issues/4) |
| WT-01 | [Committed source](specs/source.md) | In progress | [#5](https://github.com/HaasStefan/yeti/issues/5) |
| WT-02 | [Writable views](specs/overlay.md) | In progress | [#3](https://github.com/HaasStefan/yeti/issues/3) |
| GIT-01 | [Private Git state](specs/git.md) | In progress | [#6](https://github.com/HaasStefan/yeti/issues/6) |
| D-01 | [Daemon and recovery](specs/daemon.md) | In progress | [#9](https://github.com/HaasStefan/yeti/issues/9) |
| CLI-01 | [Command line](specs/cli.md) | In progress | [#8](https://github.com/HaasStefan/yeti/issues/8) |
| OBS-01 | [Optional eBPF observation](specs/observation.md) | Research | [#1](https://github.com/HaasStefan/yeti/issues/1) |
| PERF-01 | [Large repository benchmarks](specs/storage.md) | In progress | [#11](https://github.com/HaasStefan/yeti/issues/11) |
| CACHE-01 | [Prebuilt outputs](specs/cache.md) | Research | [#10](https://github.com/HaasStefan/yeti/issues/10) |

Read ENV-01 through CLI-01 in order to follow one workspace from a Git
commit to a command. The research questions do not change the contracts.

## Code and checks

The service virtual machine ([d_01_vm.nix](https://github.com/HaasStefan/yeti/blob/main/nix/d_01_vm.nix))
runs [d_01_vm.py](https://github.com/HaasStefan/yeti/blob/main/nix/d_01_vm.py).
Find each service subtest next to its Rust test suite.

| ID | Code | Checks |
| --- | --- | --- |
| FACT-01 | [fact_01_workspace.nix](https://github.com/HaasStefan/yeti/blob/main/nix/fact_01_workspace.nix) | [fact_01_check](https://github.com/HaasStefan/yeti/blob/main/.github/workflows/factory.yml) |
| DOCS-01 | [docs_01_brand.css](https://github.com/HaasStefan/yeti/blob/main/docs/.vitepress/theme/docs_01_brand.css) | [Manual checks](specs/brand.md#manual-checks) passed in both themes |
| DOCS-02 | [Roadmap](roadmap.md) · [docs_02_roadmap.css](https://github.com/HaasStefan/yeti/blob/main/docs/.vitepress/theme/docs_02_roadmap.css) | [Roadmap checks](specs/brand.md#roadmap-checks) passed in both themes |
| ENV-01 | [env_01_machine.nix](https://github.com/HaasStefan/yeti/blob/main/nix/env_01_machine.nix) · [env_01_vm.nix](https://github.com/HaasStefan/yeti/blob/main/nix/env_01_vm.nix) | [env_01_vm.py](https://github.com/HaasStefan/yeti/blob/main/nix/env_01_vm.py) · `env_01_extension`, `env_01_unavailable`, `env_01_overlay` |
| WT-01 | [wt_01_source](https://github.com/HaasStefan/yeti/blob/main/packages/worktree/src/wt_01_source.rs) | [wt_01_source](https://github.com/HaasStefan/yeti/blob/main/packages/worktree/tests/wt_01_source.rs) · `wt_01_shared_commit` |
| WT-02 | [wt_02_overlay](https://github.com/HaasStefan/yeti/blob/main/packages/worktree/src/wt_02_overlay.rs) · [kernel](https://github.com/HaasStefan/yeti/blob/main/packages/worktree/src/wt_02_overlay/kernel.rs) | [wt_02_overlay](https://github.com/HaasStefan/yeti/blob/main/packages/worktree/tests/wt_02_overlay.rs) · `wt_02_overlay_privileged` |
| GIT-01 | [git_01_private](https://github.com/HaasStefan/yeti/blob/main/packages/worktree/src/git_01_private.rs) | [git_01_private](https://github.com/HaasStefan/yeti/blob/main/packages/worktree/tests/git_01_private.rs) · `git_01_private_commits`, `git_01_independent_retention_and_cleanup` |
| D-01 | [d_01_service.nix](https://github.com/HaasStefan/yeti/blob/main/nix/d_01_service.nix) · [d_01_service](https://github.com/HaasStefan/yeti/blob/main/packages/daemon/src/d_01_service.rs) · [d_01_protocol](https://github.com/HaasStefan/yeti/blob/main/packages/protocol/src/d_01_protocol.rs) | [d_01_protocol](https://github.com/HaasStefan/yeti/blob/main/packages/protocol/tests/d_01_protocol.rs) · `d_01_service_start` |
| D-01 | [d_01_registry](https://github.com/HaasStefan/yeti/blob/main/packages/daemon/src/d_01_registry.rs) · [d_01_retention](https://github.com/HaasStefan/yeti/blob/main/packages/daemon/src/d_01_retention.rs) | [d_01_recovery](https://github.com/HaasStefan/yeti/blob/main/packages/daemon/tests/d_01_recovery.rs) · `d_01_busy_file_and_clean_removal`, `d_01_failed_retention`, `d_01_private_bind_restart` |
| CLI-01 | [cli_01_client](https://github.com/HaasStefan/yeti/blob/main/packages/cli/src/cli_01_client.rs) | [cli_01_commands](https://github.com/HaasStefan/yeti/blob/main/packages/cli/tests/cli_01_commands.rs) · `cli_01_invalid_and_denied` |
