{
  lib,
  treefmt,
  toolchain,
  nixfmt,
}:

# `nix fmt`, and the check that it ran.
treefmt.withConfig {
  runtimeInputs = [
    toolchain
    nixfmt
  ];
  settings = {
    on-unmatched = "info";
    formatter = {
      nixfmt = {
        command = "nixfmt";
        includes = [ "*.nix" ];
      };
      rustfmt = {
        command = "rustfmt";
        options = [
          "--edition"
          (lib.importTOML ../Cargo.toml).workspace.package.edition
        ];
        includes = [ "*.rs" ];
      };
    };
  };
}
