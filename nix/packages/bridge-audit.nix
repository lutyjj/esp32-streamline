{
  writeShellApplication,
  closureInfo,
  osv-scanner,
  bridge,
}:

# Reports the known vulnerabilities of the Python packages the bridge ships with.
writeShellApplication {
  name = "bridge-audit";
  runtimeInputs = [ osv-scanner ];
  text = ''
    xargs osv-scanner scan source \
      --config=${../../osv-scanner.toml} \
      --x-plugins=python/wheelegg \
      --no-ignore \
      --recursive \
      < ${closureInfo { rootPaths = [ bridge ]; }}/store-paths
  '';
  meta.description = "Audit the bridge's Python packages for known vulnerabilities";
}
