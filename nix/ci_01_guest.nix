{ config, ... }:
let
  image = builtins.hashString "sha256" (builtins.toJSON {
    version = 1;
    kernel = toString config.boot.kernelPackages.kernel;
    tools = toString config.system.path;
    observer = toString config.environment.etc."yeti/task_04_probe.o".source;
  });
in
{
  imports = [ ./task_01_guest.nix ];
  environment.etc."yeti/ci-guest-v1" = {
    text = "${image}\n";
    mode = "0444";
  };
}
