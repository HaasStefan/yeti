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
- For [CON-02](../docs/specs/containers.md#con-02-boot-image), use
  `con_02_image.nix` and `con_02_guest.nix`. Run
  `nix build --no-update-lock-file -L .#container-image` on each Linux
  architecture. Check disk handling with `.#checks.x86_64-linux.con_02_volume`.
  Run the [platform tests](../docs/specs/containers.md#con-05-platform-verification)
  before you report a successful boot.
- Use the NixOS test driver in `env_01_vm.py` and `d_01_vm.py`. Run
  agent commands as the specified user. Use root for setup, inspection
  and the privileged Rust tests.
- For the [Task checks](../docs/specs/factory.md#task-checks), run
  `node --test packages/task/web/tests/*.test.mjs` with Node.js 22.
  `fact_01_workspace.nix` runs all matching suites too.
  Run `nix build --no-update-lock-file -L .#task_06_schedule .#task_07_vm`
  on a Linux KVM builder. Check `task_07_vm.py` for guest failures.
  To request both jobs before a pull request, put `[task-check]` in
  the head commit message of the branch push.
- For [FACT-02](../docs/specs/factory.md#fact-02-repository-checks),
  use the Git flake source in `task_07_vm.nix`. Keep the checkout
  revision separate from the new guest commit. Check the
  `fact_02_yeti_self_test` log in `.#task_07_vm` for the cold run,
  replay, selective rerun and expected formatting failure. Compare
  the package checks with `cargo metadata --no-deps --offline --locked --format-version=1`.
- Run `nix build --no-update-lock-file --no-link -L .#ci_01_vm` for
  [CI-01](../docs/specs/factory.md#ci-01-distributed-guest-checks).
  Check the identity inputs in `ci_01_guest.nix` and the guest roles
  in `ci_01_vm.nix` and `ci_01_vm.py`. Keep private keys in the
  disposable guests. Use `[ci-check]` for an opt-in branch run.
- Run the [PERF-01 comparisons](../docs/specs/storage.md#automatic-runs)
  separately. `perf_01.nix` uses `perf_01_vm.py` for each trial.
- Run `nix flake check --no-update-lock-file -L` on a Linux KVM builder.
  Expect the workspace and the VM checks to pass. Record any check
  that you cannot run.
