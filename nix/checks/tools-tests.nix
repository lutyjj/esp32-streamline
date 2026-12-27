{
  lib,
  runCommand,
  python3,
  ffmpeg-headless,
  tools,
}:

let
  source = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.unions [
      ../../docs/pcm-frame-vectors.json
      ../../tools/tests
    ];
  };
in
# The tools' tests, against the package.
runCommand "streamline-tools-tests"
  {
    nativeBuildInputs = [
      ffmpeg-headless
      (python3.withPackages (python: [
        (python.toPythonModule tools)
        python.pytest
      ]))
    ];
  }
  ''
    cd ${source}/tools
    pytest --override-ini=cache_dir=$TMPDIR/pytest
    touch $out
  ''
