#[path = "shock_vectors/generator.rs"]
mod generator;

use std::{fs, io, path::Path};

fn main() -> io::Result<()> {
    let vectors = generator::generate();
    let mut bytes = serde_json::to_vec(&vectors).expect("serialize shock vectors");
    bytes.push(b'\n');
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../test/vectors/shock_vectors.json");
    fs::write(path, &bytes)?;
    println!("shock_vectors.json {} bytes", bytes.len());
    println!("coverage {}", vectors["coverage"]);
    Ok(())
}
