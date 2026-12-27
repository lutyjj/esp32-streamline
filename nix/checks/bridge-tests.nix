{
  lib,
  runCommand,
  python3,
  bridge,
}:

let
  source = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.unions [
      ../../bridge/pyproject.toml
      ../../bridge/tests
      ../../docs/bridge-discovery.json
      ../../docs/pcm-frame-vectors.json
      ../../docs/pcm-transport.json
      ../../ha-app/config.yaml
    ];
  };
in
# The bridge's tests, against the package as it ships.
runCommand "streamline-bridge-tests"
  {
    nativeBuildInputs = [
      (python3.withPackages (
        python: with python; [
          (toPythonModule bridge)
          httpx2
          pytest
          pytest-asyncio
          pytest-xdist
          pyyaml
          # aiosendspin's server, which the publisher tests run against, imports these.
          numpy
          pillow
        ]
      ))
    ];
    meta = { inherit (bridge.meta) platforms; };
  }
  ''
    cd ${source}/bridge
    pytest --numprocesses=$NIX_BUILD_CORES --override-ini=cache_dir=$TMPDIR/pytest
    touch $out
  ''
