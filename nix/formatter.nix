{
  lib,
  treefmt,
  toolchain,
  nixfmt,
  biome,
  ruff,
  markdownlint-cli2,
  yamlfmt,
  actionlint,
  shellcheck,
}:

# `nix fmt`, and the check that it ran. Most of these also lint.
treefmt.withConfig {
  runtimeInputs = [
    toolchain
    nixfmt
    biome
    ruff
    markdownlint-cli2
    yamlfmt
    actionlint
    # actionlint gives it the scripts of the workflows.
    shellcheck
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
      markdownlint = {
        command = "markdownlint-cli2";
        options = [
          "--fix"
          "--no-globs"
        ];
        includes = [ "*.md" ];
        # Release Please writes it.
        excludes = [ "ha-addon/CHANGELOG.md" ];
      };
      yamlfmt = {
        command = "yamlfmt";
        options = [
          "-formatter"
          "retain_line_breaks_single=true,scan_folded_as_literal=true"
        ];
        includes = [
          "*.yaml"
          "*.yml"
        ];
        excludes = [ "pnpm-lock.yaml" ];
      };
      actionlint = {
        command = "actionlint";
        includes = [ ".github/workflows/*.yml" ];
      };
    };
  };
}
