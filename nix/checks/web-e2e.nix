{
  pnpmWorkspace,
  makeFontsConf,
  dejavu_fonts,
  nodejs,
  browsers,
  demo-bridge,
}:

# The pages' journeys in a browser, beside a real bridge. The output holds a screenshot
# of every screen.
pnpmWorkspace {
  pname = "streamline-web-e2e";
  files = [
    ../../crates/streamline-core/boards
    ../../docs/bridge-openapi.json
    ../../docs/openapi.json
    ../../web/bridge.html
    ../../web/flasher.html
    ../../web/index.html
    ../../web/playwright.config.ts
    ../../web/public
    ../../web/src
    ../../web/tests/e2e
    ../../web/tsconfig.json
    ../../web/vite.config.ts
  ];
  nativeBuildInputs = [
    nodejs
    demo-bridge
  ];
  env = {
    CI = "1";
    FONTCONFIG_FILE = makeFontsConf { fontDirectories = [ dejavu_fonts ]; };
    PLAYWRIGHT_BROWSERS_PATH = browsers;
  };
  # Playwright counts the processors of the machine, not those of this build.
  script = "e2e -- --workers=$NIX_BUILD_CORES";
  installPhase = "cp -r web/test-results $out";
  meta = { inherit (demo-bridge.meta) platforms; };
}
