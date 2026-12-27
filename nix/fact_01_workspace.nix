{
  lib,
  rustPlatform,
  rustfmt,
  clippy,
  git
}:
let
  manifest = builtins.fromTOML (builtins.readFile ../Cargo.toml);
in
rustPlatform.buildRustPackage {
  pname = "yeti";
  version = manifest.workspace.package.version;
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../yeti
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
  ];
  checkPhase = ''
    runHook preCheck
    export HOME="$NIX_BUILD_TOP/home"
    mkdir -p "$HOME"
    rustc --version
    cargo --version
    cargo fmt --version
    cargo clippy --version
    git --version
    cargo fmt --all -- --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo test --locked --workspace
    runHook postCheck
  '';

  meta.mainProgram = "yeti";
}
