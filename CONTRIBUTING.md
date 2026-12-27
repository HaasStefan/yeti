# Contribute to Yeti

## Start with a specification

1. Find or open a [GitHub issue](https://github.com/HaasStefan/yeti/issues).
   State the problem and how to check the result.
2. Read the [feature map](docs/feature-map.md). For a behavior change,
   write or revise the specification before you write code. Include the
   expected result, rejected inputs, recovery and integration tests.
3. Update the map in the same pull request (PR). Give a new feature a
   stable ID. Keep the ID when names change. Never reuse an ID.

## Connect code and tests

Find the Rust crates in [packages/](packages/). Each crate has a `src/`
directory for code and a `tests/` directory for integration tests.

Use the ID in an implementation module or file name and in the matching
integration test names. For example, `WT-02` becomes `wt_02`. A module
named `wt_02_overlay` can have a test named `wt_02_overlay_copy_up`.
These are naming examples, not existing code.

Link the named implementation and integration tests from the map when
they exist. List their names next to the file links. From either name,
use the ID to find the map row, its specification, issue and counterpart.
Do not mark a feature complete until these links work and the tests pass.
Review the map by hand. Do not add a CI check for it.

## Submit a change

- Add focused tests for changed behavior. Cover success and failure.
  Run the affected integration tests in the [NixOS VM](docs/specs/environment.md)
  when available. For documentation changes, check links and examples.
- Update affected documentation with each change. Use ASD-STE100 style:
  use short sentences, active verbs and one term for each concept.
  Do not use inline comments.
- Make atomic [Conventional Commits](https://www.conventionalcommits.org/).
  Give each commit one purpose, such as `docs: define removal errors`.
- Open a PR and link the issue. Describe the change, the tests you ran
  and any checks you could not run.
- For a nontrivial change, get an independent adversarial review before
  merge. Ask the reviewer to find a counterexample, such as an interrupted
  removal that loses work. Resolve findings and repeat affected checks.
