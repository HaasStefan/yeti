{
  description = "Yeti workspace and NixOS integration tests";

  inputs.nixpkgs.url = "https://channels.nixos.org/nixos-26.11/nixexprs.tar.xz";

  outputs =
    { self, nixpkgs, ... }:
    let
      system = "x86_64-linux";
      platforms = [ system "aarch64-linux" ];
      workspace = target: nixpkgs.legacyPackages.${target}.callPackage ./nix/fact_01_workspace.nix { };
      pkgs = nixpkgs.legacyPackages.${system};
      yeti = workspace system;
      machine = import ./nix/env_01_machine.nix { inherit yeti; };
      service = import ./nix/d_01_service.nix { inherit yeti; };
      containerImage =
        { system, packages ? [ ] }:
        assert builtins.elem system platforms;
        import ./nix/con_02_image.nix {
          inherit nixpkgs system packages;
          yeti = workspace system;
        };
    in
    {
      lib = { inherit containerImage; };

      packages = nixpkgs.lib.genAttrs platforms (target:
        let
          package = workspace target;
        in
        {
          yeti = package;
          default = package;
          yeti-bench = package.benchmarks;
          container-image = containerImage { system = target; };
        }
        // nixpkgs.lib.optionalAttrs (target == system) {
          cache_01 = import ./nix/cache_01.nix { inherit pkgs machine; };
          ci_01_vm = pkgs.testers.runNixOSTest (
            import ./nix/ci_01_vm.nix { inherit machine service; }
          );
          task_06_schedule = pkgs.callPackage ./nix/task_06_schedule.nix { inherit yeti; };
          task_07_vm = pkgs.testers.runNixOSTest (
            import ./nix/task_07_vm.nix {
              inherit machine service;
              inherit (yeti) taskTests;
              source = self.outPath;
              revision = self.rev or null;
            }
          );
        }
        // nixpkgs.lib.optionalAttrs (target == system) (import ./nix/perf_01.nix {
          inherit pkgs machine service;
          inherit (yeti) benchmarks;
          revision = self.rev or null;
        })
      );

      nixosModules = {
        default = service;
        env_01_machine = machine;
      };

      checks.${system} = {
        fact_01_workspace = yeti;
        con_02_volume = (import ./nix/con_02_volume.nix { inherit pkgs; }).test;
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
