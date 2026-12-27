{
  lib,
  writeShellApplication,
  esp-idf,
}:

let
  inherit ((lib.importTOML ../../Cargo.toml).workspace.package) version;
  partitionTool = "python ${esp-idf}/components/partition_table";
in
# Makes the files of a release from a build of the device program: the image that a device
# installs over the air, the image that a new device is flashed with, and the program with
# its symbols.
writeShellApplication {
  name = "sign-firmware";
  runtimeInputs = [ esp-idf.python ];
  text = ''
    if [ $# -ne 3 ]; then
      echo "usage: sign-firmware <build directory> <RSA-3072 key> <output directory>" >&2
      exit 2
    fi
    build=$1
    key=$2
    ota=$3/streamline-${version}-ota.bin
    full=$3/streamline-${version}-full.bin
    work=$(mktemp --directory)
    trap 'rm -r "$work"' EXIT
    flash=(--flash-mode dio --flash-freq 40m --flash-size 4MB)

    mkdir -p "$3"
    ${partitionTool}/gen_esp32part.py --quiet ${../../crates/streamline-firmware/partitions.csv} "$work/partitions.bin"
    esptool --chip esp32 elf2image "''${flash[@]}" --secure-pad-v2 \
      --output "$work/ota.bin" "$build/streamline-firmware"
    espsecure sign-data --version 2 --keyfile "$key" --output "$ota" "$work/ota.bin"
    ${partitionTool}/check_sizes.py partition --type app "$work/partitions.bin" "$ota"
    esptool --chip esp32 merge-bin "''${flash[@]}" --output "$full" \
      0x1000 "$build/bootloader.bin" \
      0x8000 "$work/partitions.bin" \
      0x20000 "$ota"
    install -m 644 "$build/streamline-firmware" "$3/streamline-${version}.elf"
    cd "$3"
    sha256sum "streamline-${version}"{-full.bin,-ota.bin,.elf} > SHA256SUMS
  '';
  meta.description = "Sign a build of the device program";
  meta.platforms = esp-idf.meta.platforms;
}
