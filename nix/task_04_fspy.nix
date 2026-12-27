{
  lib,
  stdenv,
  rustPlatform,
  bpf-linker,
  rustfmt,
  clippy,
  binutils
}:
let
  manifest = builtins.fromTOML (builtins.readFile ../packages/fspy/Cargo.toml);
in
rustPlatform.buildRustPackage {
  pname = "yeti-fspyd";
  version = manifest.package.version;
  src = lib.fileset.toSource {
    root = ../packages/fspy;
    fileset = lib.fileset.unions [
      ../packages/fspy/Cargo.toml
      ../packages/fspy/Cargo.lock
      ../packages/fspy/src
      ../packages/fspy/probe
    ];
  };
  cargoLock.lockFile = ../packages/fspy/Cargo.lock;
  cargoBuildFlags = [ "--locked" "-p" "yeti-fspyd" ];
  auditable = false;
  nativeBuildInputs = [ bpf-linker binutils ];
  nativeCheckInputs = [ rustfmt clippy ];
  postBuild = ''
    (
      for crate in ${rustPlatform.rustVendorSrc}/*; do
        ln -s "$crate" "$NIX_BUILD_TOP/cargo-vendor-dir/std-''${crate##*/}"
      done
      export __CARGO_TESTS_ONLY_SRC_ROOT=${rustPlatform.rustLibSrc}
      export RUSTC_BOOTSTRAP=1
      export AYA_BPF_TARGET_ARCH=${stdenv.hostPlatform.parsed.cpu.name}
      rustc -vV
      bpf-linker --version
      cargo build --frozen --release -Z build-std=core \
        --target bpfel-unknown-none -p task_04_probe
    )
  '';
  checkPhase = ''
    runHook preCheck
    cargo fmt --all -- --check
    cargo clippy --frozen -p yeti-fspyd --all-targets -- -D warnings
    cargo test --frozen -p yeti-fspyd
    readelf -h target/bpfel-unknown-none/release/task_04_probe | grep -i 'Machine:.*BPF'
    runHook postCheck
  '';
  postInstall = ''
    test -x "$out/bin/yeti-fspyd"
    install -Dm444 target/bpfel-unknown-none/release/task_04_probe "$out/share/yeti/task_04_probe.o"
  '';
  meta.platforms = [ "x86_64-linux" "aarch64-linux" ];
}
