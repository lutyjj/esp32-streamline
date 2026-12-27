{
  runCommand,
  python3,
  bridge,
}:

# The bridge's types, its tests included.
runCommand "streamline-bridge-types"
  {
    nativeBuildInputs = [
      (python3.withPackages (
        python:
        bridge.dependencies
        ++ [
          python.httpx2
          python.mypy
          python.pytest
          python.types-pyyaml
        ]
      ))
    ];
  }
  ''
    cd ${../../bridge}
    mypy --cache-dir=/dev/null
    touch $out
  ''
