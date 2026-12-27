{ machine }:
{
  name = "env_01_vm";
  requiredFeatures.kvm = true;
  qemu.forceAccel = true;

  nodes.base.imports = [ machine ];
  nodes.extended.imports = [
    machine
    (
      { pkgs, ... }:
      {
        environment.systemPackages = [ pkgs.hello ];
      }
    )
  ];

  testScript = builtins.readFile ./env_01_vm.py;
}
