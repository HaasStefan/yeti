# Yeti feature map

Release goal: a working Yeti stack for NixOS ([#14](https://github.com/HaasStefan/yeti/issues/14)).
**In progress** means work has started. **Verified** means the specified
checks passed. It does not mean the feature shipped. **Research** means
the experiment has no result yet.

| ID | Specification | State | Issue |
| --- | --- | --- | --- |
| FACT-01 | [Software factory](specs/factory.md) | In progress | [#15](https://github.com/HaasStefan/yeti/issues/15) |
| DOCS-01 | [Website brand](specs/brand.md) | Verified | [#16](https://github.com/HaasStefan/yeti/issues/16) |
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

**DOCS-01:** [docs_01_brand.css](https://github.com/HaasStefan/yeti/blob/main/docs/.vitepress/theme/docs_01_brand.css)
passed the [manual checks](specs/brand.md#manual-checks) in both themes.

The D-01 and CLI-01 tests cover the protocol and local sockets. Both
features still need tests with the real service.

**D-01:** [d_01_protocol](https://github.com/HaasStefan/yeti/blob/main/yeti/protocol/src/d_01_protocol.rs)
and [d_01_protocol.rs integration tests](https://github.com/HaasStefan/yeti/blob/main/yeti/protocol/tests/d_01_protocol.rs):

- `d_01_requests_reject_extra_fields_and_bad_types`
- `d_01_checks_peer_names_and_revisions`
- `d_01_limits_frames_and_requires_a_line_feed`
- `d_01_replies_match_the_operation_and_recovery_state`
- `d_01_replies_reject_inconsistent_records_and_unknown_fields`

**CLI-01:** [cli_01_client](https://github.com/HaasStefan/yeti/blob/main/yeti/cli/src/cli_01_client.rs)
and [cli_01_commands.rs integration tests](https://github.com/HaasStefan/yeti/blob/main/yeti/cli/tests/cli_01_commands.rs):

- `cli_01_sends_each_command_and_prints_success`
- `cli_01_preserves_daemon_errors_and_exit_status`
- `cli_01_rejects_bad_arguments_before_connection`
- `cli_01_reports_missing_service_lost_reply_and_malformed_reply`
