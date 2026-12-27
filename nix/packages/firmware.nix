{
  lib,
  firmware,
  firmwareCrate,
  # Those of its Cargo.toml.
  features ? [ ],
}:

# The device program and its bootloader. `sign-firmware` makes images of them.
firmwareCrate.craneLib.mkCargoDerivation (
  firmwareCrate.args
  // {
    buildPhaseCargoCommand = "cargo build --release $cargoExtraArgs --features=${lib.concatStringsSep "," features}";
    installPhaseCommand = ''
      install -D --target-directory=$out \
        target/xtensa-esp32-espidf/release/{streamline-firmware,bootloader.bin}
    '';
    dontStrip = true;
    dontPatchELF = true;

    passthru = {
      # Sends a tone in place of the captured audio.
      test-source = firmware.override { features = [ "test-source" ]; };
      # Compiles the dependencies too. The same files as those of `firmware` prove that the
      # whole build is reproducible.
      from-scratch = firmware.overrideAttrs { cargoArtifacts = null; };
    };
  }
)
