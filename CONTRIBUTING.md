# Contribute to Yeti

## Start with a specification

1. Find or open a [GitHub issue](https://github.com/HaasStefan/yeti/issues).
   State the problem and how to check the result.
2. Find the specification in the [feature map](docs/feature-map.md).
   Before you change behavior, update the specification and the map.
   Specify the expected result, rejected inputs, recovery and tests.
3. Give each new feature a stable ID. Link its issue and specification
   in the map. Record its status and any blockers. Keep the ID when
   names change. Never reuse an ID.

## Repository configuration

Put all repository-local Yeti configuration under `.yeti/`. Use JSON
only, not TOML. Validate it against versioned JSON Schemas that we
maintain and publish from this repository.

Keep native tool files such as `Cargo.toml` and `flake.nix` in their
own formats and locations. The proposed [Yeti Task resolvers and graph
language](docs/specs/task.md#task-graph) build the graph. They are
TypeScript code, not configuration.

## Connect code and tests

Find the runtime crates in [packages/](packages/) and the benchmark
runner in [benchmarks/](benchmarks/). Each crate has a `src/` directory
for code and a `tests/` directory for integration tests.

Use the ID in an implementation module or file name and in the matching
integration test names. For example, `WT-02` becomes `wt_02` in
[wt_02_overlay](packages/worktree/src/wt_02_overlay.rs) and
[wt_02_overlay_copy_up](packages/worktree/tests/wt_02_overlay.rs).

In the same pull request (PR), update the map status and link the
source and named integration tests. Include applicable virtual machine
(VM) subtests. Link only to files that exist.

Check both directions by hand: from the map to the files, then from
each ID back to the specification and issue. Do not mark a feature
complete until the links work and the tests pass. Do not add a CI
check for the map.

## Submit a change

- Add focused tests for changed behavior. Cover success and failure.
  Run the affected integration tests in the [NixOS VM](docs/specs/environment.md)
  when available. For documentation changes, check links and examples.
- Update affected documentation and scoped `AGENTS.md` files in the
  same PR. Use agent instructions for navigation and checks. Keep
  product requirements in the specifications.
- Use ASD-STE100 style: use short sentences, active verbs and one term
  for each concept. Do not use inline comments.
- Make atomic [Conventional Commits](https://www.conventionalcommits.org/).
  Give each commit one purpose, such as `docs: define removal errors`.
- Open a PR and link the issue. Describe the change, the tests you ran
  and any checks you could not run.
- For a nontrivial change, get an independent adversarial review before
  merge. Ask the reviewer to find a counterexample, such as an interrupted
  removal that loses work. Resolve findings and repeat affected checks.
