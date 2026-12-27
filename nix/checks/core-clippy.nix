{ craneLib, coreCrate }:

craneLib.cargoClippy (
  coreCrate.args
  // {
    cargoClippyExtraArgs = "--all-targets -- --deny warnings";
  }
)
