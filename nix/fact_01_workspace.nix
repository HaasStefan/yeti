{
  lib,
  rustPlatform,
  rustfmt,
  clippy,
  git,
  nodejs_22,
  jq
}:
let
  manifest = builtins.fromTOML (builtins.readFile ../Cargo.toml);
in
rustPlatform.buildRustPackage {
  pname = "yeti";
  version = manifest.workspace.package.version;
  outputs = [
    "out"
    "benchmarks"
    "overlayTests"
    "taskTests"
  ];
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../benchmarks
      ../docs/public
      (lib.fileset.difference ../packages ../packages/fspy)
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;
  dontCargoUseSystemLibs = true;
  cargoBuildFlags = [
    "--locked"
    "--workspace"
  ];

  nativeCheckInputs = [
    rustfmt
    clippy
    git
    nodejs_22
    jq
  ];
  checkPhase = ''
    runHook preCheck
    export HOME="$NIX_BUILD_TOP/home"
    export TMPDIR="$NIX_BUILD_TOP/test-work"
    export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
    mkdir -p "$HOME" "$TMPDIR"
    rustc --version
    cc --version
    cargo --version
    cargo fmt --version
    cargo clippy --version
    git --version
    node --experimental-strip-types --version
    node --test packages/task/web/tests/*.test.mjs
    cargo fmt --all -- --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo test --locked --workspace
    overlayTest=$(cargo test --locked -p yeti-worktree --test wt_02_overlay \
      --no-run --message-format=json | jq -er '
        select(.reason == "compiler-artifact" and .target.name == "wt_02_overlay")
        | .executable')
    install -Dm755 "$overlayTest" "$overlayTests/bin/wt_02_overlay"
    taskTest=$(cargo test --locked -p yeti-task --test task_04_spy \
      --no-run --message-format=json | jq -er '
        select(.reason == "compiler-artifact" and .target.name == "task_04_spy")
        | .executable')
    install -Dm755 "$taskTest" "$taskTests/bin/task_04_spy"
    runHook postCheck
  '';

  postInstall = ''
    test -x "$out/bin/yeti"
    test -x "$out/bin/yetid"
    test -x "$out/bin/yeti-guest"
    test -x "$out/bin/yeti-task"
    test -x "$out/bin/yeti-ci"
    mkdir -p "$benchmarks/bin"
    mv "$out/bin/yeti-bench" "$benchmarks/bin/"
    test -x "$benchmarks/bin/yeti-bench"
  '';

  meta.mainProgram = "yeti";
  meta.outputsToInstall = [ "out" ];
}
