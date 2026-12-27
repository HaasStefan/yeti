{ pkgs, machine }:
let
  experiment = pkgs.rustPlatform.buildRustPackage {
    pname = "cache-01";
    version = "0.1.0";
    src = pkgs.lib.fileset.toSource {
      root = ../.;
      fileset = pkgs.lib.fileset.unions [
        ../Cargo.toml
        ../Cargo.lock
        ../benchmarks
        ../docs/public/schemas
        ../packages
        ../experiments/cache/Cargo.toml
        ../experiments/cache/Cargo.lock
        ../experiments/cache/src
        ../experiments/cache/tests
      ];
    };
    sourceRoot = "source/experiments/cache";
    cargoLock.lockFile = ../experiments/cache/Cargo.lock;
    nativeCheckInputs = [
      pkgs.git
      pkgs.rustfmt
      pkgs.clippy
    ];
    preCheck = ''
      cargo fmt -- --check
      cargo clippy --locked --all-targets -- -D warnings
    '';
  };
  lock = builtins.fromJSON (builtins.readFile ../flake.lock);
in
pkgs.testers.runNixOSTest {
  name = "cache_01";
  requiredFeatures.kvm = true;
  qemu.forceAccel = true;
  nodes.machine = {
    imports = [ machine ];
    virtualisation.memorySize = 2048;
    environment.systemPackages = [
      experiment
      pkgs.rustc
      pkgs.stdenv.cc
    ];
    environment.etc = {
      "cache-01/nixpkgs".text = lock.nodes.nixpkgs.locked.rev;
      "cache-01/cc".source = "${pkgs.stdenv.cc}/bin/cc";
      "cache-01/clang".source = "${pkgs.clang}/bin/clang";
    };
  };
  testScript = builtins.readFile ./cache_01_vm.py;
}
