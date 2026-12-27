# Building and testing Yeti

Follow the [root instructions](../AGENTS.md). Read
[FACT-01](../docs/specs/factory.md) and [ENV-01](../docs/specs/environment.md).

- Keep the package and the tests on the same locked Nixpkgs input.
  Update `flake.lock` with Nix. Review the revision and tool versions.
- Use `fact_01_workspace.nix` for Cargo build and check steps. Use
  `env_01_machine.nix` for machine settings. Add a module to a test
  node for optional tools.
- Keep the public service in `d_01_service.nix`. Do not import the
  disposable disk settings there. Keep the `overlayTests` output
  separate from the user package.
- Use the NixOS test driver in `env_01_vm.py` and `d_01_vm.py`. Run
  agent commands as the specified user. Use root for setup, inspection
  and the privileged Rust tests.
- Run the [PERF-01 comparisons](../docs/specs/storage.md#automatic-runs)
  separately. `perf_01.nix` uses `perf_01_vm.py` for each trial.
- Run `nix flake check --no-update-lock-file -L` on a Linux KVM builder.
  Expect the workspace and the VM checks to pass. Record any check
  that you cannot run.
