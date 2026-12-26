{
  lib,
  treefmt,
  toolchain,
  nixfmt,
  biome,
}:

# `nix fmt`, and the check that it ran. Biome also lints.
treefmt.withConfig {
  runtimeInputs = [
    toolchain
    nixfmt
    biome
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
      biome = {
        command = "biome";
        options = [
          "check"
          "--write"
          "--error-on-warnings"
        ];
        includes = [
          "web/*.css"
          "web/*.html"
          "web/*.json"
          "web/*.ts"
          "web/*.tsx"
        ];
      };
    };
  };
}
