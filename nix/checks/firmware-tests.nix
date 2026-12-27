{ runCommand, test-firmware }:

# The device program boots, is set up, updates itself and recovers in the emulator.
runCommand "streamline-firmware-tests"
  {
    nativeBuildInputs = [ test-firmware ];
    meta = { inherit (test-firmware.meta) platforms; };
  }
  ''
    test-firmware --numprocesses=$NIX_BUILD_CORES
    touch $out
  ''
