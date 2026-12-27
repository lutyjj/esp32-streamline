{
  stdenv,
  fetchurl,
  autoPatchelfHook,
  zlib,
}:

# Espressif's build of Rust, the only one that compiles for Xtensa.
let
  version = "1.95.0.0";
  release = "https://github.com/esp-rs/rust-build/releases/download/v${version}";

  # Fetched during evaluation, which reads the lock file of the standard library.
  rust-src = builtins.fetchTarball {
    url = "${release}/rust-src-${version}.tar.xz";
    sha256 = "1q1ld03a3q27pi13xydqxc1sz4p5zma1xf95b82ih9qi49q6wjlr";
  };

  sources = {
    x86_64-linux = {
      url = "${release}/rust-${version}-x86_64-unknown-linux-gnu.tar.xz";
      hash = "sha256-qtL7JLrqtq1hxB8ALxNv4LQW7zmlAdKXUKtmwYpplDM=";
    };
    aarch64-linux = {
      url = "${release}/rust-${version}-aarch64-unknown-linux-gnu.tar.xz";
      hash = "sha256-DH2I5oBfm3egSPMH/LHfDGWGOjBsJ4Ej3HcanLbShEw=";
    };
  };
in
stdenv.mkDerivation {
  pname = "esp-rust";
  inherit version;
  src = fetchurl sources.${stdenv.hostPlatform.system};

  nativeBuildInputs = [ autoPatchelfHook ];
  buildInputs = [
    stdenv.cc.cc.lib
    zlib
  ];

  installPhase = ''
    runHook preInstall
    for part in . ${rust-src}; do
      bash $part/install.sh --prefix=$out --disable-ldconfig \
        --without=rust-docs,rust-docs-json-preview
    done
    runHook postInstall
  '';
  # Its libraries for the build host carry their metadata in a section.
  dontStrip = true;

  passthru.stdLock = "${rust-src}/rust-src/lib/rustlib/src/rust/library/Cargo.lock";
  meta.platforms = builtins.attrNames sources;
}
