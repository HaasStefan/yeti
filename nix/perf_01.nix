{
  pkgs,
  machine,
  service,
  benchmarks,
  revision
}:
let
  vm = pkgs.testers.runNixOSTest {
    name = "perf_01_vm";
    globalTimeout = 25 * 60;
    requiredFeatures.kvm = true;
    qemu.forceAccel = true;

    nodes.machine =
      { lib, pkgs, ... }:
      {
        imports = [
          machine
          service
        ];
        users.users.bench = {
          isNormalUser = true;
          uid = 1003;
          extraGroups = [ "yeti" ];
        };
        services.yeti = {
          enable = true;
          repositories.bench = {
            path = "/var/lib/yeti/benchmark/repo";
            uids = [ 1003 ];
          };
        };
        systemd.services.yetid.wantedBy = lib.mkForce [ ];
        systemd.services.yeti-data.wantedBy = lib.mkForce [ ];
        environment.systemPackages = [
          benchmarks
          pkgs.e2fsprogs
          pkgs.rustc
          pkgs.stdenv.cc
        ];
        virtualisation = {
          cores = 2;
          memorySize = 3072;
          emptyDiskImages = lib.mkForce [
            {
              size = 6144;
              driveConfig.deviceExtraOpts.serial = "yeti-data";
            }
          ];
          fileSystems."/var/lib/yeti" = {
            autoFormat = lib.mkForce false;
            noCheck = true;
            options = [ "noauto" ];
          };
        };
      };

    testScript = builtins.readFile ./perf_01_vm.py;
  };

  run =
    profile: counts: trials:
    pkgs.runCommand "perf_01_${profile}"
      {
        requiredSystemFeatures = [
          "kvm"
          "nixos-test"
        ];
        allowSubstitutes = false;
        PERF_01_REVISION = revision;
        PERF_01_PROFILE = profile;
      }
      ''
        mkdir -p "$out/records"
        export PERF_01_COUNT PERF_01_TRIAL PERF_01_METHOD
        for PERF_01_COUNT in ${counts}; do
          for PERF_01_TRIAL in ${trials}; do
            methods="git yeti"
            if [ "$PERF_01_TRIAL" = 2 ]; then
              methods="yeti git"
            fi
            for PERF_01_METHOD in $methods; do
              ${vm.driver}/bin/nixos-test-driver -o "$out"
            done
          done
        done
        ${benchmarks}/bin/yeti-bench summary "$PERF_01_PROFILE" "$PERF_01_REVISION" \
          "$out"/records/*.json > "$out/summary.json"
      '';
in
pkgs.lib.optionalAttrs (revision != null) {
  perf_01_smoke = run "smoke" "2" "1";
  perf_01_full = run "full" "1 2 16" "1 2 3";
}
