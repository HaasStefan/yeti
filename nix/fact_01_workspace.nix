{
  lib,
  rustPlatform,
  rustfmt,
  clippy,
  git,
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
  ];
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../benchmarks
      ../docs/public/schemas
      ../packages
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [
    "--locked"
    "--workspace"
  ];

  nativeCheckInputs = [
    rustfmt
    clippy
    git
    jq
  ];
  checkPhase = ''
    runHook preCheck
    export HOME="$NIX_BUILD_TOP/home"
    export TMPDIR="$NIX_BUILD_TOP/test-work"
    mkdir -p "$HOME" "$TMPDIR"
    rustc --version
    cc --version
    cargo --version
    cargo fmt --version
    cargo clippy --version
    git --version
    cargo fmt --all -- --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo test --locked --workspace
    overlayTest=$(cargo test --locked -p yeti-worktree --test wt_02_overlay \
      --no-run --message-format=json | jq -er '
        select(.reason == "compiler-artifact" and .target.name == "wt_02_overlay")
        | .executable')
    install -Dm755 "$overlayTest" "$overlayTests/bin/wt_02_overlay"
    runHook postCheck
  '';

  postInstall = ''
    test -x "$out/bin/yeti"
    test -x "$out/bin/yetid"
    test -x "$out/bin/yeti-guest"
    mkdir -p "$benchmarks/bin"
    mv "$out/bin/yeti-bench" "$benchmarks/bin/"
    test -x "$benchmarks/bin/yeti-bench"
  '';

  meta.mainProgram = "yeti";
  meta.outputsToInstall = [ "out" ];
}
