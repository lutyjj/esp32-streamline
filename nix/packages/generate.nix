{
  writeShellApplication,
  gitMinimal,
  rsync,
  contract,
  client,
}:

let
  # From the contract of this source, which docs/ may not hold yet.
  currentClient = client.overrideAttrs {
    postPatch = "cp ${contract}/openapi.json docs/";
  };
in
# Writes what the build generates into a checkout: the contract to docs/, where the
# bridge, the pages and the tools read it, and the pages' API clients, which stay out
# of git. Files that did not change keep their timestamps.
writeShellApplication {
  name = "generate";
  runtimeInputs = [
    gitMinimal
    rsync
  ];
  text = ''
    cd "$(git rev-parse --show-toplevel)"
    rsync --recursive --checksum --chmod=u+w ${contract}/ docs/
    rsync --recursive --checksum --delete --chmod=u+w ${currentClient}/ web/src/generated/
  '';
  meta.description = "Generate the contract and the API clients";
}
