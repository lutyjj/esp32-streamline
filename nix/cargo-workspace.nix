{ lib, craneLib }:

let
  fs = lib.fileset;
  inherit (lib.importTOML ../Cargo.toml) workspace;

  # The workspace's default member, the core. Cargo also reads the manifest and
  # the entry point of the device program, which only its container image builds.
  args = {
    pname = "streamline-core";
    inherit (workspace.package) version;
    strictDeps = true;

    src = fs.toSource {
      root = ../.;
      fileset = fs.unions [
        ../Cargo.toml
        ../Cargo.lock
        ../.config
        ../crates/streamline-core
        ../crates/streamline-firmware/Cargo.toml
        ../crates/streamline-firmware/src/main.rs
        # Contracts the tests read.
        ../docs/bridge-discovery.json
        ../docs/openapi.json
        ../docs/pcm-transport.json
      ];
    };

    # Everything here runs on the build host, so nothing needs a release build.
    CARGO_PROFILE = "dev";
    cargoExtraArgs = "--locked --all-features";
  };
in
{
  # What each check and the contract build with. Nothing builds on them, so they
  # keep no cargo artifacts.
  args = args // {
    cargoArtifacts = craneLib.buildDepsOnly args;
    doInstallCargoArtifacts = false;
  };
}
