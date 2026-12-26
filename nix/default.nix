{
  lib,
  pkgs,
  crane,
}:

# What the flake offers for one system. A file in packages/ is a package of the
# flake and a file in checks/ is one of its checks; each names what it needs, from
# nixpkgs or from this scope, as an argument.
let
  load =
    callPackage: directory: lib.packagesFromDirectoryRecursive { inherit callPackage directory; };

  scope = lib.makeScope pkgs.newScope (
    self:
    load self.callPackage ./packages
    // {
      # The latest stable release the lock file knows. The device program needs
      # Espressif's own toolchain, which its container image holds.
      toolchain = pkgs.rust-bin.stable.latest.minimal.override {
        extensions = [
          "clippy"
          "rustfmt"
        ];
      };
      craneLib = (crane.mkLib pkgs).overrideToolchain self.toolchain;

      # What the builds of the Rust workspace share.
      cargoWorkspace = self.callPackage ./cargo-workspace.nix { };

      formatter = self.callPackage ./formatter.nix { };
    }
  );

  packages = load scope.callPackage ./packages;
in
{
  inherit (scope) formatter;
  inherit packages;
  # Every package builds.
  checks =
    packages
    // load scope.callPackage ./checks
    // {
      formatting = scope.formatter.check ../.;
    };
  devShells.default = scope.callPackage ./devshell.nix { };
}
