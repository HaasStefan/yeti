---
titleTemplate: Documentation
aside: false
prev: false
next: false
---

<img class="mascot" src="/yeti.png" width="104" height="104" alt="">

# Yeti

Yeti is for coding agents working on the same Git repository on NixOS.
Each agent would have its own worktree without a full copy of the files.

Only the command-line client is available. The service is in development.

- [Commands and exit codes](./specs/cli.md)
- [How worktrees share files](./learn/overlayfs.md)
- [NixOS test environment](./specs/environment.md)
