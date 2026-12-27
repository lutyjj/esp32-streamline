{
  lib,
  runCommand,
  esp-idf,
  firmware,
  sign-firmware,
}:

let
  variants = {
    standard = firmware;
    qemu = firmware.override { features = [ "qemu" ]; };
    qemu-fail-management = firmware.override { features = [ "qemu-fail-management" ]; };
  };
in
# The images of a release, and those the emulator runs. A key that nobody keeps signs them, so
# only devices that run one of them install another. This fails when an image does not fit its
# partition.
runCommand "streamline-test-images"
  {
    nativeBuildInputs = [
      esp-idf.python
      sign-firmware
    ];
    meta = { inherit (esp-idf.meta) platforms; };
  }
  ''
    espsecure generate-signing-key --version 2 --scheme rsa3072 key.pem
    ${lib.concatLines (
      lib.mapAttrsToList (name: build: "sign-firmware ${build} key.pem $out/${name}") variants
    )}
  ''
