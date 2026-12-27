let
  repo = builtins.getFlake (toString ../.);
  pkgs = repo.inputs.nixpkgs.legacyPackages.x86_64-linux;
  loader = pkgs.rustPlatform.buildRustPackage {
    pname = "obs_01";
    version = "0.1.0";
    src = ../experiments/observation;
    cargoLock.lockFile = ../experiments/observation/Cargo.lock;
    cargoBuildFlags = [
      "--locked"
      "-p"
      "obs_01"
    ];
    doCheck = false;
    preBuild = "rustc --version";
  };
in
pkgs.testers.runNixOSTest {
  name = "obs_01_vm";
  requiredFeatures.kvm = true;
  qemu.forceAccel = true;

  nodes.machine = { config, ... }: {
    imports = [ repo.nixosModules.env_01_machine ];
    virtualisation.cores = 1;
    boot.kernelParams = [ "yeti.obs_01=1" ];
    environment.systemPackages = [
      loader
      pkgs.diffutils
      pkgs.procps
    ];
    environment.etc."obs_01.config".source = config.boot.kernelPackages.kernel.configfile;
    environment.etc."obs_01.o".source = ../target/obs_01/bpfel-unknown-none/release/obs_01_probe;
  };

  testScript = builtins.readFile ./obs_01_vm.py;
}
