# Working in Yeti

Read [CONTRIBUTING.md](CONTRIBUTING.md) and the nearest `AGENTS.md` for
each path you change. Use the [feature map](docs/feature-map.md) to find
the relevant specification. Keep product requirements in the specification,
not in agent instructions.

- Start from a GitHub issue. Update the specification and map before
  you change behavior. In the same PR, update the status, documentation,
  source links, named integration tests and affected `AGENTS.md` files.
- Use JSON under `.yeti/` for [repository-local Yeti configuration](CONTRIBUTING.md#repository-configuration),
  not TOML. Validate it against versioned JSON Schemas maintained and
  published from this repository.
- Prioritize developer and agent experience (DX/AX). Keep CLI output
  deterministic. Update schemas, examples and recovery actions together.
- Use stable IDs in code and integration test names. Follow the naming
  rule in the contributor guide. Check links in both directions by hand.
  Do not add a feature map checker.
- Add and run focused tests. Distinguish proposed behavior from verified
  results. Never add inline comments.
- Use atomic Conventional Commits and an issue-linked PR. Get independent
  adversarial review for nontrivial changes before merge.

## Where to start

- [Documentation](docs/AGENTS.md): terminology, links and status.
- [Nix](nix/AGENTS.md): builds, virtual machines and [release checks](docs/specs/factory.md).
- [Benchmarks](benchmarks/AGENTS.md): disk use and build time.
- [Worktree](packages/worktree/AGENTS.md): source, mounts and Git.
- [Daemon](packages/daemon/AGENTS.md): ownership, requests and recovery.
- [CLI](packages/cli/AGENTS.md): commands and observable results.
- [Protocol](packages/protocol/AGENTS.md): request and reply formats.
- [Task](packages/task/AGENTS.md): graph, execution, cache and dashboard.
- [CI](packages/ci/AGENTS.md): [runner setup](docs/ci.md), workers and remote cache.
- [File observation](packages/fspy/AGENTS.md): guest service and Aya probe.
- [Task fixtures](tests/task/AGENTS.md): native controls and guest checks.
