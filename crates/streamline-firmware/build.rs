use std::io::Write;
use std::path::Path;

fn main() {
    embuild::espidf::sysenv::output();
    // esp-idf-sys propagates sdkconfig options as `esp_idf_*` cfgs but does not
    // register them for the unexpected-cfg lint. Declare the one the firmware
    // reads (OTA signature enforcement) so the strict build stays warning-clean.
    println!("cargo::rustc-check-cfg=cfg(esp_idf_secure_signed_on_update_no_secure_boot)");
    compress_embedded_assets();
}

/// Gzip the assets the HTTP adapter embeds, so the image stores and serves
/// them compressed, at under half their raw size. The adapter
/// `include_bytes!`s the results from `OUT_DIR` and serves them with
/// `Content-Encoding: gzip`.
fn compress_embedded_assets() {
    let out_dir = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    println!("cargo::rerun-if-env-changed=STREAMLINE_CONSOLE");
    let console = std::env::var("STREAMLINE_CONSOLE")
        .expect("STREAMLINE_CONSOLE names the console's page; `nix develop .#firmware` sets it");
    for (source, compressed) in [
        (console.as_str(), "index.html.gz"),
        ("../../docs/openapi.json", "openapi.json.gz"),
    ] {
        println!("cargo::rerun-if-changed={source}");
        let bytes =
            std::fs::read(source).unwrap_or_else(|error| panic!("cannot read {source}: {error}"));
        let target = Path::new(&out_dir).join(compressed);
        let file = std::fs::File::create(&target)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", target.display()));
        let mut encoder = flate2::write::GzEncoder::new(file, flate2::Compression::best());
        encoder
            .write_all(&bytes)
            .and_then(|()| encoder.finish().map(drop))
            .unwrap_or_else(|error| panic!("cannot gzip {source}: {error}"));
    }
}
