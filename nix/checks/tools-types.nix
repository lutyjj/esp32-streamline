{
  runCommand,
  python3,
  tools,
}:

# The tools' types, their tests included.
runCommand "streamline-tools-types"
  {
    nativeBuildInputs = [
      (python3.withPackages (
        python:
        tools.dependencies
        ++ [
          python.mypy
          python.pytest
        ]
      ))
    ];
  }
  ''
    cd ${../../tools}
    mypy --cache-dir=/dev/null
    touch $out
  ''
