use std::io::{self, Read};

use canonical_codec::{CodecError, Result, parse_json};
use serde_json::{Value, json};
use tournament_runner::schedule;

fn dispatch(bytes: &[u8]) -> Result<Value> {
    let request = parse_json(bytes)?;
    if request["schemaVersion"] != "0.8" || !request["input"].is_object() {
        return Err(CodecError {
            code: "SCHEMA",
            reason: "expected a 0.8 scheduler request with an input object".into(),
        });
    }
    let input = &request["input"];
    match request["op"].as_str() {
        Some("qualificationSchedule") => schedule::qualification_schedule(input),
        Some("selectFinalists") => schedule::select_finalists(input),
        Some("finalRoster") => schedule::final_roster(input),
        Some("finalSchedule") => schedule::final_schedule(input),
        Some("rankFinal") => schedule::rank_final(input),
        _ => Err(CodecError {
            code: "UNKNOWN_OPERATION",
            reason: "unknown scheduler operation".into(),
        }),
    }
}

fn main() -> io::Result<()> {
    let mut bytes = Vec::new();
    io::stdin().read_to_end(&mut bytes)?;
    let response = match dispatch(&bytes) {
        Ok(output) => json!({"ok": true, "output": output}),
        Err(error) => json!({"ok": false, "error": {"code": error.code, "reason": error.reason}}),
    };
    println!("{response}");
    Ok(())
}
