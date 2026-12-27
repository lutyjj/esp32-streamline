{
  lib,
  python3Packages,
  web,
}:

# The bridge, with its console inside.
let
  inherit ((lib.importTOML ../../bridge/pyproject.toml).project) version;
in
python3Packages.buildPythonApplication {
  pname = "streamline-bridge";
  inherit version;
  pyproject = true;

  src = lib.fileset.toSource {
    root = ../../bridge;
    fileset = lib.fileset.unions [
      ../../bridge/pyproject.toml
      ../../bridge/src
    ];
  };
  postPatch = "cp ${web}/bridge.html src/streamline_bridge/console.html";

  build-system = [ python3Packages.hatchling ];
  dependencies = with python3Packages; [
    aiosendspin
    cachetools
    fastapi
    pydantic
    pydantic-settings
    starlette
    tenacity
    uvicorn
    zeroconf
  ];

  # checks/bridge-tests.nix runs them.
  doCheck = false;

  meta = {
    mainProgram = "streamline-bridge";
    # The kernel of Linux ends the connections of clients and devices that are gone.
    platforms = lib.platforms.linux;
  };
}
