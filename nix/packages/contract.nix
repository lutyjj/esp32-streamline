{ craneLib, cargoWorkspace }:

# The device API's OpenAPI document and the PCM frame vectors, as the core
# generates them.
craneLib.mkCargoDerivation (
  cargoWorkspace.args
  // {
    pnameSuffix = "-contract";
    buildPhaseCargoCommand = ''
      mkdir $out
      cargo run --profile $CARGO_PROFILE $cargoExtraArgs --bin streamline-contract -- $out
    '';
  }
)
