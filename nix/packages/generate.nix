{
  writeShellApplication,
  gitMinimal,
  rsync,
  contract,
  bridge-contract,
  client,
  icons,
}:

let
  # From the contracts of this source, which docs/ may not hold yet.
  currentClient = client.overrideAttrs {
    postPatch = "cp ${contract}/openapi.json ${bridge-contract}/bridge-openapi.json docs/";
  };
in
# Writes what the build generates into a checkout: the contracts to docs/, where the
# bridge, the pages and the tests read them, the icons to ha-addon/, and the pages' API
# clients, which stay out of git. Files that did not change keep their timestamps.
writeShellApplication {
  name = "generate";
  runtimeInputs = [
    gitMinimal
    rsync
  ];
  text = ''
    cd "$(git rev-parse --show-toplevel)"
    rsync --recursive --checksum --chmod=u+w ${contract}/ ${bridge-contract}/ docs/
    rsync --recursive --checksum --chmod=u+w ${icons}/ ha-addon/
    rsync --recursive --checksum --delete --chmod=u+w ${currentClient}/ web/src/generated/
  '';
  meta.description = "Generate the contracts, the icons and the API clients";
}
