use std::io::{self, Read};

use economy_engine::{EngineError, step};
use serde_json::json;

fn main() -> io::Result<()> {
    let mut bytes = Vec::new();
    io::stdin().read_to_end(&mut bytes)?;
    let result = canonical_codec::parse_json(&bytes)
        .map_err(EngineError::from)
        .and_then(|request| {
            let version = request["schemaVersion"].as_str();
            if version == Some("0.9") && request["op"] != "step" {
                return Err(EngineError::invalid("expected op step"));
            }
            if version != Some("0.9") && (version != Some("0.8") || request["op"] != "step") {
                return Err(EngineError::invalid("expected schemaVersion 0.8 and op step"));
            }
            let input = &request["input"];
            for name in ["ruleset", "prevState", "scenarioContext"] {
                let nested = input[name]["schemaVersion"].as_str();
                if matches!(nested, Some("0.8" | "0.9")) && nested != version {
                    return Err(EngineError {
                        code: "ECONOMY_VERSION_MISMATCH",
                        reason: format!("{name} version differs from the step request"),
                    });
                }
            }
            step(input)
        });
    let response = match result {
        Ok(output) => json!({"ok": true, "output": output}),
        Err(error) => json!({"ok": false, "error": {"code": error.code, "reason": error.reason}}),
    };
    println!("{response}");
    Ok(())
}
