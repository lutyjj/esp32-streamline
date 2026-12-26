{ pnpmWorkspace }:

# The pages' types, their tests and scripts included.
pnpmWorkspace {
  pname = "streamline-web-types";
  files = [
    ../../docs/bridge-openapi.json
    ../../docs/openapi.json
    ../../web/playwright.config.ts
    ../../web/scripts
    ../../web/src
    ../../web/tests
    ../../web/tsconfig.json
    ../../web/vite.config.ts
  ];
  script = "typecheck";
  installPhase = "touch $out";
}
