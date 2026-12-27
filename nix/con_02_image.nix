{
  nixpkgs,
  system,
  packages,
  yeti
}:
let
  inherit (nixpkgs) lib;
  pkgs = nixpkgs.legacyPackages.${system};
  arch = lib.removeSuffix "-linux" system;
  valid = name:
    builtins.isString name
    && builtins.match "[A-Za-z0-9][A-Za-z0-9_+-]{0,63}" name != null
    && builtins.hasAttr name pkgs
    && lib.isDerivation pkgs.${name};
  guest = nixpkgs.lib.nixosSystem {
    inherit system;
    modules = [
      (import ./d_01_service.nix { inherit yeti; })
      ./con_02_guest.nix
      { environment.systemPackages = map (name: lib.lowPrio pkgs.${name}) packages; }
    ];
  };
  inherit (guest.config.system.build) toplevel;
  store = pkgs.callPackage "${nixpkgs}/nixos/lib/make-squashfs.nix" {
    storeContents = [ toplevel ];
    comp = "zstd -Xcompression-level 6";
  };
  manifest = pkgs.writeText "image.json" (builtins.toJSON {
    version = 1;
    inherit arch packages;
    init = "${toplevel}/init";
  });
in
assert lib.assertMsg (
  builtins.isList packages
  && builtins.length packages <= 64
  && builtins.all valid packages
  && lib.unique packages == packages
) "Use up to 64 unique top-level package names from the pinned Nixpkgs.";
pkgs.runCommand "yeti-guest-${arch}" { } ''
  test -x ${toplevel}/init
  for command in git yeti yetid yeti-guest yeti-task yeti-ci node make cc sh bash systemctl systemd-detect-virt setpriv; do
    test -x "${toplevel}/sw/bin/$command"
  done
  mkdir "$out"
  cp -L ${toplevel}/kernel "$out/kernel"
  cp -L ${toplevel}/initrd "$out/initrd"
  cp -L ${store} "$out/store.img"
  cp -L ${manifest} "$out/image.json"
''
