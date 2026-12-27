{ yeti }:
{ pkgs, ... }:
let
  agent = uid: {
    inherit uid;
    isNormalUser = true;
    extraGroups = [ "yeti" ];
  };
in
{
  system.stateVersion = "26.11";
  boot.kernelModules = [ "overlay" ];
  environment.systemPackages = [
    pkgs.git
    pkgs.util-linux
    yeti
  ];

  users.groups.yeti = { };
  users.users = {
    alice = agent 1001;
    bob = agent 1002;
  };

  virtualisation.emptyDiskImages = [
    {
      size = 1024;
      driveConfig.deviceExtraOpts.serial = "yeti-data";
    }
  ];
  virtualisation.fileSystems."/var/lib/yeti" = {
    device = "/dev/disk/by-id/virtio-yeti-data";
    fsType = "ext4";
    autoFormat = true;
    options = [
      "nodev"
      "nosuid"
    ];
  };

  systemd.services.yeti-data = {
    description = "Keep the Yeti data mount private";
    wantedBy = [ "multi-user.target" ];
    unitConfig.RequiresMountsFor = "/var/lib/yeti";
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      ExecStart = "${pkgs.util-linux}/bin/mount --make-private /var/lib/yeti";
    };
  };
}
