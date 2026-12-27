{
  lib,
  pkgs,
  crane,
}:

# What the flake offers for one system. A file in packages/ is a package of the
# flake, a file in checks/ is one of its checks and a file in devshells/ is one of its
# development shells; each names what it needs, from nixpkgs or from this scope, as an
# argument.
let
  load =
    callPackage: directory: lib.packagesFromDirectoryRecursive { inherit callPackage directory; };
  # The bridge, its container images and what runs them exist for Linux only.
  available = lib.filterAttrs (_: lib.meta.availableOn pkgs.stdenv.hostPlatform);

  scope = lib.makeScope pkgs.newScope (
    self:
    load self.callPackage ./packages
    // {
      # The latest stable release the lock file knows. The device program builds with
      # Espressif's own.
      toolchain = pkgs.rust-bin.stable.latest.minimal.override {
        extensions = [
          "clippy"
          "rustfmt"
        ];
      };
      craneLib = (crane.mkLib pkgs).overrideToolchain self.toolchain;
      nodejs = pkgs.nodejs_26;
      # The store of installed packages changes its format between major versions,
      # and with it the hash in pnpm-workspace.nix.
      pnpm = pkgs.pnpm_12;
      # What the browser tests drive, without WebKit and Firefox.
      browsers = pkgs.playwright-driver.browsers.override {
        withFirefox = false;
        withWebkit = false;
      };

      esp-idf = self.callPackage ./esp-idf.nix { };
      esp-rust = self.callPackage ./esp-rust.nix { };

      # What the builds of the core share, those of the device program, and those of the
      # web pages.
      coreCrate = self.callPackage ./core-crate.nix { };
      firmwareCrate = self.callPackage ./firmware-crate.nix { };
      pnpmWorkspace = self.callPackage ./pnpm-workspace.nix { };

      formatter = self.callPackage ./formatter.nix { };
    }
  );

  packages = available (load scope.callPackage ./packages);
in
{
  inherit (scope) formatter;
  inherit packages;
  # Every package builds.
  checks =
    packages
    // available (load scope.callPackage ./checks)
    // {
      formatting = scope.formatter.check ../.;
    };
  devShells = available (load scope.callPackage ./devshells);
}
