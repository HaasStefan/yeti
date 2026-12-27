---
aside: false
pageClass: roadmap
---

# Roadmap

Yeti Worktrees runs on NixOS (`x86_64-linux`). The other three projects
are proposals.

1. [**Yeti Worktrees**](https://github.com/HaasStefan/yeti/issues/14)\
   Share one read-only copy of the source. Keep each agent's edits and
   Git commits private to its worktree.

2. [**Yeti Containers**](https://github.com/HaasStefan/yeti/issues/20)\
   Use native clients on Windows, macOS and Linux. Run one
   [NixOS virtual machine](./specs/containers.md) per named repository
   environment and share it across worktrees.

3. [**Yeti Task**](https://github.com/HaasStefan/yeti/issues/19)\
   The [build engine](./specs/task.md#task-graph) is blocked until
   Worktrees and Containers are complete. Use file access to check local
   cache hits. Use CPU and memory history to schedule tasks.

4. [**Yeti CI**](https://github.com/HaasStefan/yeti/issues/18)\
   Synchronize the local cache with an optional remote cache. Use task
   history to schedule builds in CI.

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
