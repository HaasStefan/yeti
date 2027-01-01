---
aside: false
pageClass: roadmap
---

# Roadmap

Yeti Worktrees runs directly on NixOS (`x86_64-linux`). Yeti Containers
runs the same service and the local Task engine in a guest.
Local Task merged in [#44](https://github.com/HaasStefan/yeti/pull/44).
Yeti CI passed its guest checks on this branch.

1. [**Yeti Worktrees**](https://github.com/HaasStefan/yeti/issues/14)\
   Share one read-only copy of the source. Keep each agent's edits and
   Git commits private to its worktree.

2. [**Yeti Containers**](https://github.com/HaasStefan/yeti/issues/20)\
   [Start a NixOS virtual machine](./containers.md) from a Git checkout.
   Share it across worktrees. See the [verified hosts and accelerators](./specs/containers.md#con-05-platform-verification)
   for Linux, macOS and Windows.

3. [**Yeti Task**](https://github.com/HaasStefan/yeti/issues/19)\
   [Define tasks in TypeScript](./task.md), reuse local results and
   inspect runs. The [scheduler and guest checks](./feature-map.md#yeti-task)
   passed for the bounded model and five pinned samples.

4. [**Yeti CI**](https://github.com/HaasStefan/yeti/issues/18)\
   [Run the orchestrator](./ci.md) alone or with workers and a remote
   cache. All seven [CI guest checks](./specs/ci.md#guest-results)
   passed at `56c5645`.

## Related work

- [**Large repository benchmarks**](https://github.com/HaasStefan/yeti/issues/11)\
  Automate a release check that compares disk use and build time for
  Yeti and Git worktrees on 50,000 files.
- [**Write diagnostics**](https://github.com/HaasStefan/yeti/issues/1)\
  Test whether optional eBPF tracing can identify which process tried
  to write to the shared source.
- [**Sealed prebuilt outputs**](https://github.com/HaasStefan/yeti/issues/10)\
  Test whether agents can reuse read-only build outputs without
  changing the build result.

<style src="./.vitepress/theme/docs_02_roadmap.css"></style>
