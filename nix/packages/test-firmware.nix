{
  writeShellApplication,
  python3,
  esp-idf,
  test-images,
}:

let
  dependencies = with python3.pkgs; [
    dnspython
    pytest
    pytest-xdist
    python-dotenv
    qemu-qmp
    requests
  ];
in
# Tests the device program in Espressif's emulator, or with `--device` on the device of .env.
# Every other argument is one of pytest's, such as `-k update`.
writeShellApplication {
  name = "test-firmware";
  runtimeInputs = [
    esp-idf.qemu
    (python3.withPackages (_: dependencies))
  ];
  runtimeEnv = {
    PYTHONDONTWRITEBYTECODE = "1";
    STREAMLINE_API_CONTRACT = ../../docs/openapi.json;
    STREAMLINE_TEST_IMAGES = test-images;
  };
  text = ''
    exec pytest ${../../crates/streamline-firmware/tests} "$@"
  '';
  passthru = { inherit dependencies; };
  meta.description = "Test the device program in an emulator or on a device";
  meta.platforms = esp-idf.meta.platforms;
}
