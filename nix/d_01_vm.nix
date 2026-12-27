{
  machine,
  service,
  overlayTests
}:
{
  name = "d_01_vm";
  requiredFeatures.kvm = true;
  qemu.forceAccel = true;

  nodes.machine = {
    imports = [
      machine
      service
    ];
    environment.systemPackages = [ overlayTests ];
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
    };
  };

  testScript = builtins.readFile ./d_01_vm.py;
}
