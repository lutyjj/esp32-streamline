{
  lib,
  stdenvNoCC,
  fetchPnpmDeps,
  pnpmConfigHook,
  pnpm,
  nodejs,
  client,
}:

# A derivation that runs `script`, one of the web pages' scripts, with the workspace's
# packages installed and the generated API clients in place: `files` are the sources it
# reads besides the manifests, and the rest goes to mkDerivation.
let
  fs = lib.fileset;
  root = ../.;
  inherit ((lib.importTOML ../Cargo.toml).workspace.package) version;
  manifests = [
    ../package.json
    ../pnpm-lock.yaml
    ../pnpm-workspace.yaml
    ../web/package.json
  ];
  source =
    files:
    fs.toSource {
      inherit root;
      fileset = fs.unions (manifests ++ files);
    };

  # The packages, installed once for every derivation: the hook reads each of their
  # files for its interpreter, which takes longer than any of the scripts.
  packages = stdenvNoCC.mkDerivation {
    pname = "streamline-web-packages";
    inherit version;
    src = source [ ];
    nativeBuildInputs = [
      nodejs
      pnpm
      pnpmConfigHook
    ];
    # Fetched into a fixed output. After changing pnpm-lock.yaml, set
    # `hash = lib.fakeHash;`, run `nix build .#web`, and copy the hash Nix reports.
    pnpmDeps = fetchPnpmDeps {
      pname = "streamline-web";
      inherit version pnpm;
      src = source [ ];
      fetcherVersion = 5;
      hash = "sha256-boZFCAs8JkTEzyrxpVAPUlS8O1dnjQNTI2Vwr8Y1rzQ=";
    };
    installPhase = ''
      mkdir -p $out/node_modules $out/web
      mv node_modules/.pnpm $out/node_modules
      mv web/node_modules $out/web
    '';
    dontFixup = true;
  };
in
{ script, files, ... }@args:
stdenvNoCC.mkDerivation (
  {
    inherit version;
    src = source files;
    nativeBuildInputs = [ nodejs ];
    postPatch = "cp -r --no-preserve=mode ${client} web/src/generated";
    configurePhase = "ln -s ${packages}/web/node_modules web/node_modules";
    buildPhase = "(cd web && node --run ${script})";
    # No spinners: the terminal of a Nix build is zero columns wide.
    env.CI = "1";
  }
  // removeAttrs args [
    "script"
    "files"
  ]
)
