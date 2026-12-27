# Working in Yeti

Read [CONTRIBUTING.md](CONTRIBUTING.md) and the nearest `AGENTS.md` for
each path you change. Use the [feature map](docs/feature-map.md) to find
the relevant specification. Keep product requirements in the specification,
not in agent instructions.

- Start from a GitHub issue. Change the spec and map before behavior.
- Keep project-level Yeti configuration under `.yeti/`. This does not
  apply to Cargo or Nix flake build files.
- Prioritize developer and agent experience (DX/AX). Keep CLI output
  deterministic. Update schemas, examples and recovery actions together.
- Use stable IDs in code and integration test names. Follow the naming
  rule in the contributor guide. Check links in both directions by hand.
  Do not add a feature map checker.
- Add and run focused tests. Update the docs with every change. Distinguish
  proposed behavior from verified results. Never add inline comments.
- Use atomic Conventional Commits and an issue-linked PR. Get independent
  adversarial review for nontrivial changes before merge.

## Where to start

- [Software factory](docs/specs/factory.md): use the proposed check and
  release contract for build, package and GitHub Actions changes.
- [Documentation](docs/AGENTS.md): terminology, links and status.
- [Worktree](packages/worktree/AGENTS.md): source, mounts and Git.
- [Daemon](packages/daemon/AGENTS.md): ownership, requests and recovery.
- [CLI](packages/cli/AGENTS.md): commands and observable results.
- [Protocol](packages/protocol/AGENTS.md): request and reply formats.
