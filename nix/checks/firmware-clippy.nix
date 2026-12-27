{ cargo-hack, firmwareCrate }:

# The device program, and once more with each of its features.
firmwareCrate.craneLib.mkCargoDerivation (
  firmwareCrate.args
  // {
    pnameSuffix = "-clippy";
    nativeBuildInputs = firmwareCrate.args.nativeBuildInputs ++ [ cargo-hack ];
    buildPhaseCargoCommand = "cargo hack clippy --each-feature --release $cargoExtraArgs -- --deny warnings";
    installPhaseCommand = "touch $out";
  }
)
