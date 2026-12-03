use std::io::{self, Read};
use std::path::Path;

use serde_json::json;

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !args.is_empty() {
        let response = match args.as_slice() {
            [flag, root, plan, inventory] if flag == "--verify-offline-directory" => {
                let report = verifier::verify_offline_directory(
                    Path::new(root), plan.to_str().unwrap_or_default(), inventory.to_str().unwrap_or_default(),
                );
                json!({"ok": true, "output": report})
            }
            _ => json!({"ok": false, "error": {"code": "INVALID_REQUEST",
                "reason": "Expected --verify-offline-directory <directory> <planSha256> <inventorySha256>"}}),
        };
        println!("{response}");
        return;
    }
    let mut request = Vec::new();
    let response = match io::stdin().read_to_end(&mut request) {
        Ok(_) => verifier::dispatch(&request),
        Err(error) => json!({"ok": false, "error": {"code": "IO", "reason": error.to_string()}}),
    };
    println!("{response}");
}
