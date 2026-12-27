{
  stdenv,
  bridge,
  bridge-container,
}:

# The bridge as Home Assistant runs it: as root, which owns the options file that the
# Supervisor writes.
bridge-container.override {
  name = "ghcr.io/lutyjj/esp32-streamline-bridge-addon";
  title = "Home Assistant App: ESP32 StreamLine Bridge";
  user = "0:0";
  labels = {
    "io.hass.type" = "app";
    "io.hass.version" = bridge.version;
    "io.hass.arch" = if stdenv.hostPlatform.isAarch64 then "aarch64" else "amd64";
  };
}
