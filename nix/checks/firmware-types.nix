{
  runCommand,
  python3,
  test-firmware,
}:

# The types of the device program's tests.
runCommand "streamline-firmware-types"
  {
    nativeBuildInputs = [
      (python3.withPackages (
        python:
        test-firmware.dependencies
        ++ [
          python.mypy
          python.types-requests
        ]
      ))
    ];
    meta = { inherit (test-firmware.meta) platforms; };
  }
  ''
    cd ${../../crates/streamline-firmware/tests}
    mypy --cache-dir=/dev/null .
    touch $out
  ''
