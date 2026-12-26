//! Writes the device API's OpenAPI document and the PCM frame vectors to a
//! directory. `nix run .#generate` puts them in `docs/`.

use std::{env, fs, path::PathBuf};

use streamline_core::{api, conformance};

fn main() -> anyhow::Result<()> {
    let directory = PathBuf::from(env::args_os().nth(1).expect("an output directory"));
    fs::write(directory.join("openapi.json"), api::openapi_json())?;

    let mut vectors = serde_json::to_string_pretty(&conformance::vectors())?;
    vectors.push('\n');
    fs::write(directory.join("pcm-frame-vectors.json"), vectors)?;
    Ok(())
}
