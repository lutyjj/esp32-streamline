{ pnpmWorkspace }:

# The pages, each one self-contained file: the device console, which the firmware
# embeds, the bridge console, which the bridge serves, and the WebFlasher's site.
pnpmWorkspace {
  pname = "streamline-web";
  files = [
    ../../docs/openapi.json
    ../../web/bridge.html
    ../../web/flasher.html
    ../../web/index.html
    ../../web/public
    ../../web/src
    ../../web/tsconfig.json
    ../../web/vite.config.ts
  ];
  script = "build";
  installPhase = ''
    install -D -m 644 web/dist/device/index.html $out/device.html
    install -D -m 644 web/dist/bridge/bridge.html $out/bridge.html
    install -D -m 644 web/dist/flasher/flasher.html $out/flasher/index.html
    install -D -m 644 web/dist/flasher/manifest.json $out/flasher/manifest.json
  '';
}
