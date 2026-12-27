{
  machine,
  service,
  overlayTests
}:
{
  name = "d_01_vm";
  requiredFeatures.kvm = true;
  qemu.forceAccel = true;
  extraPythonPackages = ps: [ ps.jsonschema ];

  nodes.machine = { pkgs, ... }: {
    imports = [
      machine
      service
    ];
    environment.systemPackages = [
      overlayTests
      (pkgs.writers.writePython3Bin "verify-01-interrupt" { }
        (builtins.readFile ./verify_01_interrupt.py))
    ];
    services.yeti = {
      enable = true;
      repositories.demo = {
        path = "/var/lib/repos/demo";
        uids = [ 1001 1002 ];
      };
    };
    systemd.services.yetid = {
      unitConfig.ConditionPathExists = "/var/lib/repos/demo/.git";
      serviceConfig.StandardError = "journal+console";
      serviceConfig.RestartPreventExitStatus = "SIGKILL";
    };
  };

  testScript = builtins.readFile ./d_01_vm.py;
}
