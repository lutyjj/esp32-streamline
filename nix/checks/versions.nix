{ lib, runCommand }:

# Release Please writes the version of a release to each of these files.
let
  quoted = name: file: lib.head (builtins.match ".*\n${name}\"([^\"]+)\".*" (lib.readFile file));

  # Those of this workspace, which have no source.
  locked = lib.filter (package: !package ? source) (lib.importTOML ../../Cargo.lock).package;

  versions = {
    released = (lib.importJSON ../../.release-please-manifest.json).".";
    bridge = (lib.importTOML ../../bridge/pyproject.toml).project.version;
    firmware = (lib.importTOML ../../Cargo.toml).workspace.package.version;
    firmware-image = quoted "CONFIG_APP_PROJECT_VER=" ../../crates/streamline-firmware/sdkconfig.defaults;
    home-assistant-app = quoted "version: " ../../ha-addon/config.yaml;
  }
  // lib.listToAttrs (
    map (package: lib.nameValuePair "locked-${package.name}" package.version) locked
  );
in
runCommand "streamline-versions" { } (
  if lib.length (lib.unique (lib.attrValues versions)) == 1 then
    "touch $out"
  else
    ''
      echo ${lib.escapeShellArg "The versions differ: ${lib.toJSON versions}"} >&2
      exit 1
    ''
)
