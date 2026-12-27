{
  lib,
  python3Packages,
  ffmpeg-headless,
}:

let
  inherit ((lib.importTOML ../../tools/pyproject.toml).project) version;
in
# Compares a recording of the stream with its original, and streams test frames to a bridge.
python3Packages.buildPythonApplication {
  pname = "streamline-tools";
  inherit version;
  pyproject = true;

  src = lib.fileset.toSource {
    root = ../../tools;
    fileset = lib.fileset.unions [
      ../../tools/pyproject.toml
      ../../tools/src
    ];
  };

  build-system = [ python3Packages.hatchling ];
  dependencies = with python3Packages; [
    numpy
    scipy
  ];
  makeWrapperArgs = [
    "--prefix"
    "PATH"
    ":"
    (lib.makeBinPath [ ffmpeg-headless ])
  ];

  # checks/tools-tests.nix runs them.
  doCheck = false;
}
