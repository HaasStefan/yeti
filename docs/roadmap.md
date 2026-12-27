---
aside: false
pageClass: roadmap
---

# Roadmap

Yeti Worktrees runs directly on NixOS (`x86_64-linux`). Yeti Containers
runs the same service in a guest. Yeti Task is in progress.
Yeti CI depends on Yeti Task.

1. [**Yeti Worktrees**](https://github.com/HaasStefan/yeti/issues/14)\
   Share one read-only copy of the source. Keep each agent's edits and
   Git commits private to its worktree.

2. [**Yeti Containers**](https://github.com/HaasStefan/yeti/issues/20)\
   [Start a NixOS virtual machine](./containers.md) from a Git checkout.
   Share it across worktrees. See the [verified hosts and accelerators](./specs/containers.md#con-05-platform-verification)
   for Linux, macOS and Windows.

3. [**Yeti Task**](https://github.com/HaasStefan/yeti/issues/19)\
   Both prerequisites for the [build engine](./specs/task.md#task-graph)
   are complete. Track file access for cache reuse.
   Use CPU and memory history to schedule tasks. Show current
   and past runs in a local dashboard.

4. [**Yeti CI**](https://github.com/HaasStefan/yeti/issues/18)\
   [Distribute tasks](./specs/task.md#distributed-execution) across worker
   CLIs and the orchestrator. Synchronize results with a remote cache.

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
