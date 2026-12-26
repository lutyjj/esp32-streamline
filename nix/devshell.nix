{
  mkShell,
  toolchain,
  cargo-nextest,
  gnumake,
  espflash,
  python3,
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
    formatter
    # What the Makefiles run outside containers.
    gnumake
    espflash
    # Serial capture and the device smoke run tools modules on the host.
    (python3.withPackages (python: [ python.requests ]))
  ];
}
