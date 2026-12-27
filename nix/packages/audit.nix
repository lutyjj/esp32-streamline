{
  writeShellApplication,
  closureInfo,
  osv-scanner,
  bridge,
}:

# Reports the known vulnerabilities of what the lock files name, and of the Python
# packages the bridge ships with.
writeShellApplication {
  name = "audit";
  runtimeInputs = [ osv-scanner ];
  text = ''
    xargs osv-scanner scan source \
      --config=${../../osv-scanner.toml} \
      --x-plugins=python/wheelegg \
      --no-ignore \
      --recursive \
      ${../..} \
      < ${closureInfo { rootPaths = [ bridge ]; }}/store-paths
  '';
  meta = {
    description = "Look up the dependencies in the vulnerability database";
    inherit (bridge.meta) platforms;
  };
}
