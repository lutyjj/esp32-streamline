{
  mkShell,
  toolchain,
  cargo-nextest,
  nodejs,
  pnpm,
  browsers,
  formatter,
}:

mkShell {
  name = "streamline";

  packages = [
    (toolchain.override {
      extensions = [
        "clippy"
        "rustfmt"
        "rust-src"
        "rust-analyzer"
      ];
    })
    cargo-nextest
    nodejs
    pnpm
    formatter
  ];

  env = {
    PLAYWRIGHT_BROWSERS_PATH = browsers;
    PLAYWRIGHT_SKIP_VALIDATE_HOST_REQUIREMENTS = "1";
  };
}
