# Building and testing Yeti

Follow the [root instructions](../AGENTS.md). Read
[FACT-01](../docs/specs/factory.md) and [ENV-01](../docs/specs/environment.md).

- Keep the package and the tests on the same locked Nixpkgs input.
  Update `flake.lock` with Nix. Review the revision and tool versions.
- Use `fact_01_workspace.nix` for Cargo build and check steps. Use
  `env_01_machine.nix` for machine settings. Add a module to a test
  node for optional tools.
- Use the NixOS test driver in `env_01_vm.py`. Run agent commands as
  the specified user. Reserve root for setup and inspection.
- Run `nix flake check --no-update-lock-file -L` on a Linux KVM builder.
  Expect the workspace and the VM checks to pass. Record any check
  that you cannot run.
