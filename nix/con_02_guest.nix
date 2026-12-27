{
  lib,
  modulesPath,
  pkgs,
  ...
}:
let
  volume = import ./con_02_volume.nix { inherit pkgs; };
  data = "/var/lib/yeti";
  hostKey = "${data}/ssh/ssh_host_ed25519_key";
  authorizedKeys = "/run/yeti-authorized-keys";
  command = "/run/current-system/sw/bin/yeti-guest";
in
{
  imports = [
    "${modulesPath}/profiles/minimal.nix"
    ./task_01_guest.nix
  ];
  system.stateVersion = "26.11";
  nix.enable = false;
  nixpkgs.flake = {
    setNixPath = false;
    setFlakeRegistry = false;
  };
  boot.loader.grub.enable = false;
  boot.initrd = {
    includeDefaultModules = false;
    kernelModules = [ "virtio_pci" "virtio_blk" "squashfs" ];
  };
  boot.kernelModules = [ "virtio_net" "virtio_rng" "qemu_fw_cfg" ];
  fileSystems."/" = {
    device = "tmpfs";
    fsType = "tmpfs";
    options = [ "mode=0755" ];
  };
  fileSystems."/nix/store" = {
    device = "/dev/disk/by-id/virtio-yeti-store";
    fsType = "squashfs";
    neededForBoot = true;
    options = [ "ro" "nodev" "nosuid" ];
  };
  fileSystems.${data} = {
    device = "/dev/vdb";
    fsType = "ext4";
    noCheck = true;
    options = [ "nodev" "nosuid" "x-systemd.requires=yeti-volume.service" ];
  };
  systemd.services.yeti-volume = {
    description = "Check the persistent Yeti volume before mounting it";
    requires = [ "dev-vdb.device" ];
    after = [ "dev-vdb.device" ];
    unitConfig.DefaultDependencies = false;
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      TimeoutStartSec = "30min";
      StandardError = "journal+console";
    };
    path = [ pkgs.util-linux ];
    script = ''
      test -b /dev/vdb
      ${volume.prepare} /dev/vdb "$(cat /sys/class/block/vdb/serial)" \
        "$(blockdev --getsize64 /dev/vdb)" "$(cat /proc/cmdline)"
    '';
  };

  networking.useDHCP = true;
  networking.useNetworkd = true;
  users.users.root.hashedPassword = "!";
  users.groups.agent.gid = 1001;
  users.users.agent = {
    uid = 1001;
    isNormalUser = true;
    group = "agent";
    extraGroups = [ "yeti" ];
    home = "/home/agent";
    createHome = true;
  };
  environment.systemPackages = [ pkgs.util-linux ];
  services.yeti = {
    enable = true;
    repositories.repo = {
      path = "${data}/repository";
      uids = [ 1001 ];
    };
  };
  systemd.services.yeti-bootstrap = {
    description = "Prepare the Yeti repository and dedicated SSH identity";
    unitConfig.RequiresMountsFor = data;
    after = [ "systemd-modules-load.service" ];
    path = [ pkgs.git pkgs.openssh pkgs.util-linux ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      StandardError = "journal+console";
    };
    script = ''
      set -eu
      umask 077
      findmnt -n -t ext4 -O rw,nodev,nosuid --mountpoint ${data}
      test "$(stat -c %u ${data})" = 0
      chmod 0711 ${data}
      if ! test -e ${data}/repository; then
        git init --bare -b main ${data}/repository
      fi
      install -d -m 0700 -o agent -g agent ${data}/exchange
      install -d -m 0700 ${data}/ssh
      if ! test -e ${hostKey}; then
        ssh-keygen -q -t ed25519 -N "" -C "" -f ${hostKey}
      fi
      public=$(cat /sys/firmware/qemu_fw_cfg/by_name/opt/yeti/key/raw)
      [[ "$public" != *$'\n'* ]] || exit 1
      read -r type key _ <<< "$public"
      test "$type" = ssh-ed25519
      [[ "$key" =~ ^[A-Za-z0-9+/]{68}$ ]] || exit 1
      printf 'ssh-ed25519 %s\n' "$key" > ${authorizedKeys}
      ssh-keygen -l -f ${authorizedKeys} >/dev/null
      printf 'restrict,command="${command}" ssh-ed25519 %s\n' "$key" > ${authorizedKeys}
      sync -f ${data}
    '';
  };
  systemd.services.yetid = {
    requires = [ "yeti-bootstrap.service" ];
    after = [ "yeti-bootstrap.service" ];
    serviceConfig.StandardError = "journal+console";
  };
  services.openssh = {
    enable = true;
    allowSFTP = false;
    generateHostKeys = false;
    hostKeys = [ { type = "ed25519"; path = hostKey; } ];
    authorizedKeysFiles = lib.mkForce [ authorizedKeys ];
    settings = {
      AllowUsers = [ "root" ];
      PermitRootLogin = "forced-commands-only";
      AuthenticationMethods = "publickey";
      PubkeyAcceptedAlgorithms = "ssh-ed25519";
      PasswordAuthentication = false;
      KbdInteractiveAuthentication = false;
      DisableForwarding = true;
      ClientAliveInterval = 5;
      ClientAliveCountMax = 3;
      PermitTTY = false;
      PermitUserRC = false;
      PermitUserEnvironment = false;
      ForceCommand = command;
      SetEnv = "PATH=/run/current-system/sw/bin:/bin";
    };
  };
  systemd.services.sshd = {
    requires = [ "yeti-bootstrap.service" ];
    wants = [ "yetid.service" "yeti-fspyd.service" ];
    after = [ "yeti-bootstrap.service" "yetid.service" "yeti-fspyd.service" ];
    path = [ pkgs.util-linux ];
    postStart = ''
      until setpriv --reuid=agent --regid=agent --init-groups \
        /run/current-system/sw/bin/yeti list >/dev/null 2>&1; do
        sleep 0.25
      done
      public=$(ssh-keygen -y -P "" -f ${hostKey})
      read -r type key _ <<< "$public"
      test "$type" = ssh-ed25519
      printf '\nYETI_HOST_KEY=%s %s\n' "$type" "$key" > /dev/console
    '';
  };
}
