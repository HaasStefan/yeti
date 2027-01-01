{ machine, service }:
let
  node = { lib, pkgs, ... }:
    let
      items = map (letter: "item-${letter}") [ "a" "b" "c" "d" "e" ];
      task = {
        version = 1;
        project = "receipt";
        cpu = 2;
        memoryMiB = 1024;
        maxParallelism = 5;
        maxRetries = 1;
      };
      ci = {
        version = 1;
        reserveCpu = 1;
        reserveMemoryMiB = 256;
        repeatable = items;
        shareable = items ++ [ "receipt" "verify" ];
        cache = "off";
      };
      settings = name: value: ''
        printf '%s\n' ${lib.escapeShellArg (builtins.toJSON value)} > .yeti/${name}.json
      '';
    in
    {
      imports = [ machine service ./ci_01_guest.nix ];
      virtualisation = {
        cores = 2;
        memorySize = 1536;
        vlans = [ 1 ];
        qemu.networkingOptions = lib.mkForce [ ];
      };
      networking.useDHCP = false;
      networking.firewall.interfaces.eth1.allowedTCPPorts = [ 9443 9444 ];
      users.groups.alice.gid = 1001;
      users.users.alice.group = "alice";
      environment.systemPackages = [
        pkgs.diffutils
        pkgs.jq
        pkgs.netcat-openbsd
        pkgs.openssl
        pkgs.sqlite
      ];
      services.yeti = {
        enable = true;
        repositories.demo = {
          path = "/var/lib/repos/demo";
          uids = [ 1001 ];
        };
      };
      systemd.services.ci-seed = {
        requiredBy = [ "yetid.service" ];
        before = [ "yetid.service" ];
        unitConfig.RequiresMountsFor = "/var/lib/yeti";
        path = [ pkgs.git ];
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
        };
        script = ''
          install -d -m 0700 -o alice -g alice /var/lib/yeti/ci-check /run/ci-check
          install -d -m 0700 /var/lib/repos/demo
          cd /var/lib/repos/demo
          if test -d .git; then exit 0; fi
          export GIT_AUTHOR_DATE=2026-01-01T00:00:00Z
          export GIT_COMMITTER_DATE="$GIT_AUTHOR_DATE"
          git init -q -b main
          git config user.name Operator
          git config user.email operator@example.org
          mkdir .yeti
          cp ${./ci_01_receipt.ts} .yeti/tasks.ts
          ${settings "task" task}
          ${settings "ci" ci}
          echo 1 > delay
          echo "2 17" > a
          echo "3 12" > b
          echo "4 8" > c
          echo "1 25" > d
          echo "5 10" > e
          printf 'a 34\nb 36\nc 32\nd 25\ne 50\n' > expected
          dd if=/dev/zero of=payload bs=1024 count=160 status=none
          git add .
          git commit -qm receipt
          git switch -qc sync main
          ${settings "ci" (ci // { cache = "sync"; })}
          git commit -qam sync
          git switch -qc changed sync
          echo "3 17" > a
          sed -i 's/a 34/a 51/' expected
          git commit -qam changed
          git switch -qc changed-control changed
          ${settings "ci" ci}
          git commit -qam changed-control
          git switch -qc warnings sync
          ${settings "task" (task // { missingDependency = "warn"; })}
          git commit -qam warnings
          git switch -qc foreign sync
          ${settings "task" (task // { project = "other"; })}
          git commit -qam foreign
          git switch -qc transfer main
          touch require-peer
          git add require-peer
          git commit -qm transfer
          git switch -qc conflict main
          touch conflict
          git add conflict
          git commit -qm conflict
          git switch -qc delayed main
          echo 6 > delay
          git commit -qam delayed
          git switch -qc once delayed
          ${settings "ci" (ci // { repeatable = [ ]; })}
          git commit -qam once
          git switch -q main
        '';
      };
    };
in
{
  name = "ci_01_vm";
  requiredFeatures.kvm = true;
  qemu.forceAccel = true;
  globalTimeout = 25 * 60;
  nodes = {
    coordinator = node;
    alpha = node;
    beta = node;
  };
  testScript = builtins.readFile ./ci_01_vm.py;
}
