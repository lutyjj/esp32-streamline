{
  mkShell,
  cargo-hack,
  espflash,
  esp-idf,
  firmware,
  firmwareCrate,
  sign-firmware,
}:

# Builds the device program in place and flashes it, from crates/streamline-firmware.
mkShell {
  name = "streamline-firmware";
  inputsFrom = [ firmware ];
  packages = [
    cargo-hack
    espflash
    sign-firmware
  ];
  inherit (firmwareCrate) env;
  meta.platforms = esp-idf.meta.platforms;
}
