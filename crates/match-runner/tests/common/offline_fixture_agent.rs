//! Standalone correctness Agent using the existing differential lifecycle script.
mod differential_agent;

use std::io::{self, Write};

fn main() -> io::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--offline-calibration-config") {
        return io::stdout().write_all(br#"{"calibrationRole":"TRADER","configVersion":"lifecycle-1","selectorValue":null}"#);
    }
    differential_agent::main()
}
