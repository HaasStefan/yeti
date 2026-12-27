{ pkgs, ... }:
let
  fspy = pkgs.callPackage ./task_04_fspy.nix { };
in
{
  environment.systemPackages = [
    pkgs.nodejs_22
    pkgs.stdenv.cc
    pkgs.gnumake
  ];
  environment.etc."yeti/task-guest-v1" = {
    text = "1\n";
    mode = "0444";
  };
  environment.etc."yeti/task_04_probe.o" = {
    source = "${fspy}/share/yeti/task_04_probe.o";
    mode = "0444";
  };
  systemd.services.yeti-fspyd = {
    description = "Observe Yeti Task commands inside the guest";
    wantedBy = [ "multi-user.target" ];
    requires = [ "yetid.service" ];
    after = [ "yetid.service" ];
    partOf = [ "yetid.service" ];
    unitConfig.ConditionVirtualization = "vm";
    unitConfig.RequiresMountsFor = "/var/lib/yeti";
    path = [ pkgs.util-linux ];
    preStart = ''
      install -d -m 0711 /var/lib/yeti/tasks
      install -d -m 0700 -o 1001 -g 1001 /var/lib/yeti/tasks/1001
      mountpoint -q /sys/kernel/tracing || mount -t tracefs tracefs /sys/kernel/tracing
      test -r /sys/kernel/tracing/events/raw_syscalls/sys_enter/id
      test -r /sys/kernel/tracing/events/raw_syscalls/sys_exit/id
      rm -f /run/yeti/fspy.sock
    '';
    serviceConfig = {
      User = "root";
      Group = "yeti";
      Delegate = true;
      LimitMEMLOCK = "infinity";
      ExecStart = "${fspy}/bin/yeti-fspyd";
      Restart = "on-failure";
      StandardError = "journal+console";
    };
    postStart = ''
      until test -S /run/yeti/fspy.sock; do
        sleep 0.1
      done
    '';
  };
}
