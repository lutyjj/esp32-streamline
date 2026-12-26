{ pnpmWorkspace }:

# The TypeScript clients of the device API and the bridge API, with the request
# rules of both, generated from their OpenAPI documents.
pnpmWorkspace {
  pname = "streamline-client";
  files = [
    ../../docs/bridge-openapi.json
    ../../docs/openapi.json
    ../../web/orval.config.ts
    ../../web/scripts
    # Orval reads the signature of the function that each client sends with.
    ../../web/src/bridge/lib/http.ts
    ../../web/src/device/lib/http.ts
  ];
  postPatch = "";
  script = "generate";
  installPhase = "cp -r web/src/generated $out";
}
