{
  lib,
  dockerTools,
  fakeNss,
  tzdata,
  python3,
  bridge,
  name ? "ghcr.io/lutyjj/esp32-streamline-bridge",
  title ? "ESP32 StreamLine bridge",
  # Fixed, so whoever deploys the image can give a mounted directory its owner.
  user ? "10001:10001",
  labels ? { },
}:

# The bridge as a container image. It starts Python itself, not the package's wrapper, so
# the image needs no shell to run. The package is a program that writes the image to
# standard output, so the store keeps no copy of its layers:
# `nix build .#bridge-container && ./result | docker load`.
let
  python = python3.withPackages (_: [ (python3.pkgs.toPythonModule bridge) ]);
in
dockerTools.streamLayeredImage {
  inherit name;
  tag = bridge.version;
  contents = [
    fakeNss
    # For a wss:// Sendspin server.
    dockerTools.caCertificates
  ];
  fakeRootCommands = ''
    mkdir --mode=1777 tmp
    # A new volume at one of these paths takes its owner from the image.
    mkdir --parents data/recordings
    chown --recursive ${user} data
  '';
  config = {
    Entrypoint = [
      (lib.getExe python)
      "-Im"
      "streamline_bridge.server"
    ];
    User = user;
    # Logs are in the time zone that TZ names.
    Env = [ "TZDIR=${tzdata}/share/zoneinfo" ];
    ExposedPorts = {
      "8088/tcp" = { };
      "39000/tcp" = { };
    };
    Healthcheck = {
      Test = [
        "CMD"
        (lib.getExe python)
        "-Ic"
        "import urllib.request; urllib.request.urlopen('http://127.0.0.1:8088/api/health', timeout=2)"
      ];
      # In nanoseconds.
      Interval = 30 * 1000000000;
      Timeout = 3 * 1000000000;
      StartPeriod = 5 * 1000000000;
    };
    Labels = {
      "org.opencontainers.image.title" = title;
      "org.opencontainers.image.version" = bridge.version;
      "org.opencontainers.image.source" = "https://github.com/lutyjj/esp32-streamline";
      "org.opencontainers.image.licenses" = "GPL-3.0-or-later";
    }
    // labels;
  };
  meta.platforms = lib.platforms.linux;
}
