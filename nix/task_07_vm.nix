{ machine, service, taskTests }:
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
    environment.systemPackages = [ taskTests pkgs.curl pkgs.python3 pkgs.rustc ];
    environment.etc."task_04.py".source = ./task_04_guest.py;
    environment.etc."task_07".source = pkgs.callPackage ../tests/task/fixtures.nix { };
    environment.etc."task_04_control".source = pkgs.writeShellScript "task_04_control" ''
      set -eu
      test "$(id -u)" = 1001
      umask 077
      work=/home/alice/task-04-control
      mkdir "$work"
      trap 'rm -rf -- "$work"' EXIT
      cd "$work"
      export HOME="$work" TMPDIR="$work" LC_ALL=C UV_USE_IO_URING=0
      fixture=/etc/task_07/workspace
      cp -r "$fixture/packages" "$fixture/tsconfig.json" .
      chmod -R u+w packages
      ln -s "$fixture/node_modules" node_modules
      timeout 90 ${pkgs.strace}/bin/strace -f -c -qq -U name -o summary -- sh -ec '
        node packages/javascript/build.mjs
        node node_modules/typescript/bin/tsc -p packages/typescript
        rustc --edition=2021 -C strip=symbols packages/polyglot/checkout.rs -o checkout
      ' >/dev/null
      cat summary
    '';
    services.yeti = {
      enable = true;
      repositories.demo = {
        path = "/var/lib/repos/demo";
        uids = [ 1001 ];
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
      '';
    };
  };

  testScript = builtins.readFile ./task_07_vm.py;
}
