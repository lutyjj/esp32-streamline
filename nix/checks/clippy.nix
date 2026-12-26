{ craneLib, cargoWorkspace }:

craneLib.cargoClippy (
  cargoWorkspace.args
  // {
    cargoClippyExtraArgs = "--all-targets -- --deny warnings";
  }
)
