{
  writeShellApplication,
  gitMinimal,
  rsync,
  contract,
}:

# Writes the generated contract to docs/, where the bridge, the console and the
# tools read it. Files that did not change keep their timestamps.
writeShellApplication {
  name = "generate";
  runtimeInputs = [
    gitMinimal
    rsync
  ];
  text = ''
    cd "$(git rev-parse --show-toplevel)"
    rsync --recursive --checksum --chmod=u+w ${contract}/ docs/
  '';
  meta.description = "Generate the device API document and the PCM frame vectors";
}
