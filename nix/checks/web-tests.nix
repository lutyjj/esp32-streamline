{ pnpmWorkspace }:

# The pages' unit tests.
pnpmWorkspace {
  pname = "streamline-web-tests";
  files = [
    ../../docs/bridge-openapi.json
    ../../docs/openapi.json
    ../../web/src
    ../../web/tests
    ../../web/tsconfig.json
    ../../web/vite.config.ts
  ];
  # Vitest counts the processors of the machine, not those of this build.
  script = "test -- --maxWorkers=$NIX_BUILD_CORES";
  installPhase = "touch $out";
}
