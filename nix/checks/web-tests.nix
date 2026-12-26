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
  script = "test";
  installPhase = "touch $out";
}
