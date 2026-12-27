{
  lib,
  craneLib,
  esp-idf,
  esp-rust,
  ldproxy,
  web,
}:

let
  fs = lib.fileset;
  inherit (lib.importTOML ../Cargo.toml) workspace;
  crate = ../crates/streamline-firmware;
  espCraneLib = craneLib.overrideToolchain esp-rust;

  # `build-std` also compiles the dependencies of the standard library.
  cargoVendorDir = espCraneLib.vendorMultipleCargoDeps {
    cargoLockList = [
      ../Cargo.lock
      esp-rust.stdLock
    ];
  };

  # What a build outside Nix needs too.
  env = {
    IDF_PATH = esp-idf;
    LIBCLANG_PATH = "${esp-idf.libclang}/lib";
  };
  # The page that the program serves.
  consoleEnv.STREAMLINE_CONSOLE = "${web}/device.html";

  dependencyArgs = {
    pname = "streamline-firmware";
    inherit (workspace.package) version;
    inherit cargoVendorDir;
    strictDeps = true;

    cargoExtraArgs = "--locked --package streamline-firmware --config crates/streamline-firmware/.cargo/config.toml";
    doCheck = false;

    nativeBuildInputs = [
      esp-idf
      ldproxy
    ]
    ++ esp-idf.tools;
    dontUseCmakeConfigure = true;

    env = env // {
      # Cargo shortens the paths of the files that it downloads itself, but not of these.
      CARGO_TARGET_XTENSA_ESP32_ESPIDF_RUSTFLAGS = "--remap-path-prefix=${cargoVendorDir}=/cargo";
    };
  };

  src = fs.toSource {
    root = ../.;
    fileset = fs.unions [
      ../Cargo.toml
      ../clippy.toml
      ../Cargo.lock
      (fs.difference ../crates (crate + "/tests"))
      # The contract, which the program serves.
      ../docs/openapi.json
    ];
  };

  cargoArtifacts = espCraneLib.buildDepsOnly (
    dependencyArgs
    // {
      # esp-idf-sys reads the settings of ESP-IDF from the device program.
      dummySrc = espCraneLib.mkDummySrc {
        inherit src;
        cleanCargoTomlFilter =
          path:
          espCraneLib.filters.cargoTomlConservative path
          ||
            lib.take 2 path == [
              "package"
              "metadata"
            ];
        extraDummyScript = ''
          cp ${crate + "/sdkconfig.defaults"} $out/crates/streamline-firmware/sdkconfig.defaults
          cp ${crate + "/bindings.h"} $out/crates/streamline-firmware/bindings.h
        '';
      };
      # Without the program there is nothing to link.
      buildPhaseCargoCommand = ''
        cargo rustc --release ${dependencyArgs.cargoExtraArgs} -- -Zno-link
        cargo check --release ${dependencyArgs.cargoExtraArgs}
      '';
    }
  );
in
# What the builds of the device program share.
{
  craneLib = espCraneLib;
  env = env // consoleEnv;
  args = dependencyArgs // {
    inherit src cargoArtifacts;
    doInstallCargoArtifacts = false;
    env = dependencyArgs.env // consoleEnv;
    meta.platforms = esp-idf.meta.platforms;
  };
}
