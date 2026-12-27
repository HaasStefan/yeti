# Yeti feature map

Release goal: a working Yeti stack for NixOS ([#14](https://github.com/HaasStefan/yeti/issues/14)).
**In progress** means work has started. It does not mean the feature
passed its tests or shipped. **Research** means the experiment has no
result yet.

| ID | Specification | State | Issue |
| --- | --- | --- | --- |
| FACT-01 | [Software factory](specs/factory.md) | In progress | [#15](https://github.com/HaasStefan/yeti/issues/15) |
| DOCS-01 | [Website brand](specs/brand.md) | In progress | [#16](https://github.com/HaasStefan/yeti/issues/16) |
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

DOCS-01: [docs_01_brand.css](https://github.com/HaasStefan/yeti/blob/main/docs/.vitepress/theme/docs_01_brand.css)
and [manual checks](specs/brand.md#manual-checks).
