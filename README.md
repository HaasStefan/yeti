# Yeti

Yeti is a design for agents that edit the same project on one NixOS machine.
There is no runnable software yet.

Git linked worktrees already share Git objects. Each worktree still needs
a checkout, and the worktrees share branch names. Yeti would keep one
read-only copy of the source at a commit. Each agent would see a writable
view with private files, branches and commits.

Linux OverlayFS can copy a whole file for a one-byte edit. Builds can also
produce large private files. We plan to [measure disk use](docs/specs/storage.md)
before we claim savings.

Start with the [feature map](docs/feature-map.md). It links each proposal
to its specification and GitHub issue.

[Contributing](CONTRIBUTING.md) · [MIT license](LICENSE)
