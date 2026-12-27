{ yeti }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.yeti;
  inherit (lib) mkOption types;
  configFile = pkgs.writeText "yeti-config.json" (builtins.toJSON {
    inherit (cfg) repositories;
  });
  repository = types.submodule {
    options = {
      path = mkOption {
        type = types.strMatching "/.+";
        description = "Absolute path to the operator-controlled Git repository.";
      };
      uids = mkOption {
        type = types.nonEmptyListOf (types.ints.between 1 4294967294);
        description = "User IDs that can create workspaces from this repository.";
      };
    };
  };
in
{
  options.services.yeti = {
    enable = lib.mkEnableOption "the Yeti workspace service";
    package = mkOption {
      type = types.package;
      default = yeti;
      description = "Package that provides yeti and yetid.";
    };
    repositories = mkOption {
      type = types.attrsOf repository;
      default = { };
      example.demo = {
        path = "/var/lib/repos/demo";
        uids = [ 1001 1002 ];
      };
      description = "Local repositories and their access grants. Add each agent to group yeti.";
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = cfg.repositories != { };
        message = "Register at least one repository in services.yeti.repositories.";
      }
    ];
    users.groups.yeti = { };
    boot.kernelModules = [ "overlay" ];
    environment.systemPackages = [
      cfg.package
      pkgs.git
    ];
    environment.etc."yeti/config.json" = {
      source = configFile;
      mode = "0444";
    };

    systemd.services.yetid = {
      description = "Yeti workspace service";
      wantedBy = [ "multi-user.target" ];
      after = [ "local-fs.target" "yeti-data.service" ];
      restartTriggers = [ configFile ];
      unitConfig.RequiresMountsFor = "/var/lib/yeti";
      path = [
        pkgs.acl
        pkgs.coreutils
        pkgs.git
        pkgs.util-linux
      ];
      serviceConfig = {
        User = "root";
        Group = "yeti";
        RuntimeDirectory = "yeti";
        RuntimeDirectoryMode = "0750";
        PrivateMounts = false;
        ExecStartPre = [
          "${pkgs.util-linux}/bin/findmnt -n -t ext4 -O rw,nodev,nosuid --mountpoint /var/lib/yeti"
          "${pkgs.util-linux}/bin/mount --make-private /var/lib/yeti"
        ];
        ExecStart = "${cfg.package}/bin/yetid --config /etc/yeti/config.json";
        Restart = "on-failure";
      };
    };
  };
}
