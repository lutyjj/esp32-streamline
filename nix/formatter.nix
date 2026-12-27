{
  lib,
  treefmt,
  toolchain,
  nixfmt,
  biome,
  ruff,
}:

# `nix fmt`, and the check that it ran. Biome and Ruff also lint.
treefmt.withConfig {
  runtimeInputs = [
    toolchain
    nixfmt
    biome
    ruff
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
      ruff-lint = {
        command = "ruff";
        options = [
          "check"
          "--fix"
          "--no-cache"
        ];
        includes = [ "*.py" ];
      };
      ruff-format = {
        command = "ruff";
        options = [
          "format"
          "--no-cache"
        ];
        includes = [ "*.py" ];
        # After the fixes.
        priority = 1;
      };
    };
  };
}
