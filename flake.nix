{
  description = "Yeti workspace and NixOS integration tests";

  inputs.nixpkgs.url = "https://channels.nixos.org/nixos-26.11/nixexprs.tar.xz";

  outputs =
    { self, nixpkgs, ... }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
      yeti = pkgs.callPackage ./nix/fact_01_workspace.nix { };
      machine = import ./nix/env_01_machine.nix { inherit yeti; };
      service = import ./nix/d_01_service.nix { inherit yeti; };
    in
    {
      packages.${system} =
        {
          inherit yeti;
          default = yeti;
          yeti-bench = yeti.benchmarks;
        }
        // import ./nix/perf_01.nix {
          inherit pkgs machine service;
          inherit (yeti) benchmarks;
          revision = self.rev or null;
        };

      nixosModules = {
        default = service;
        env_01_machine = machine;
      };

      checks.${system} = {
        fact_01_workspace = yeti;
        env_01_vm = pkgs.testers.runNixOSTest (import ./nix/env_01_vm.nix { inherit machine; });
        d_01_vm = pkgs.testers.runNixOSTest (
          import ./nix/d_01_vm.nix {
            inherit machine service;
            inherit (yeti) overlayTests;
          }
        );
      };
    };
}
