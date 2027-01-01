{ machine, service, taskTests, source, revision }:
{
  name = "task_07_vm";
  requiredFeatures.kvm = true;
  qemu.forceAccel = true;

  nodes.machine = { lib, pkgs, ... }: {
    imports = [
      machine
      service
      ./task_01_guest.nix
    ];
    virtualisation = {
      cores = 4;
      memorySize = 4096;
      emptyDiskImages = lib.mkForce [
        {
          size = 8192;
          driveConfig.deviceExtraOpts.serial = "yeti-data";
        }
      ];
    };
    users.groups.alice.gid = 1001;
    users.users.alice.group = "alice";
    environment.systemPackages = [ taskTests pkgs.curl pkgs.python3 pkgs.cargo pkgs.rustc pkgs.rustfmt ];
    environment.etc."fact_02_revision".text = if revision == null then "unavailable" else revision;
    environment.etc."task_04.py".source = ./task_04_guest.py;
    environment.etc."task_07".source = pkgs.callPackage ../tests/task/fixtures.nix { };
    services.yeti = {
      enable = true;
      repositories.demo = {
        path = "/var/lib/repos/demo";
        uids = [ 1001 ];
      };
      repositories.yeti = {
        path = "/var/lib/repos/yeti";
        uids = [ 1001 ];
      };
      repositories.project = {
        path = "/var/lib/repos/project";
        uids = [ 1001 1002 ];
      };
    };
    systemd.services.task-demo = {
      requiredBy = [ "yetid.service" ];
      before = [ "yetid.service" ];
      path = [ pkgs.git ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
      };
      script = ''
        install -d -m 0700 /var/lib/repos/demo
        cd /var/lib/repos/demo
        git init -b main
        echo "Task integration" > README
        git add README
        git -c user.name=Operator -c user.email=operator@example.org commit -m base

        test ! -e ${source}/.git
        install -d -m 0700 /var/lib/repos/yeti
        cd /var/lib/repos/yeti
        cp -r ${source}/. .
        chmod 0700 .
        git init -b main
        git add -f -- .
        git -c user.name=Operator -c user.email=operator@example.org commit -qm "FACT-02 guest snapshot"

        install -d -m 0700 /var/lib/repos/project
        cd /var/lib/repos/project
        git init -b main
        mkdir .yeti
        echo '{"version":1,"project":"dashboard-check"}' > .yeti/task.json
        dd if=/dev/zero of=payload bs=1M count=1 status=none
        git add .yeti/task.json payload
        git -c user.name=Operator -c user.email=operator@example.org commit -qm "WT-03 copy-up fixture"
      '';
    };
  };

  testScript = builtins.readFile ./task_07_vm.py;
}
