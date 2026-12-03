use std::io::{self, Read};

use canonical_codec::{CodecError, Result, parse_json};
use serde_json::{Value, json};

// The transcript format supplies the candidate Ruleset's configuration but omits its forecast fee.
const CANDIDATE_FORECAST_FEE_MGC: u128 = 8_000;

fn main() -> io::Result<()> {
    let mut bytes = Vec::new();
    io::stdin().lock().read_to_end(&mut bytes)?;
    let response = match dispatch(&bytes) {
        Ok(output) => json!({"ok": true, "output": output}),
        Err(error) => json!({"ok": false, "error": {"code": error.code, "reason": error.reason}}),
    };
    serde_json::to_writer(io::stdout().lock(), &response)?;
    Ok(())
}

fn dispatch(bytes: &[u8]) -> Result<Value> {
    let request = parse_json(bytes)?;
    if request["schemaVersion"] != "0.8" || request["op"] != "replayTranscript" {
        return Err(CodecError {
            code: "MALFORMED",
            reason: "expected a version 0.8 replayTranscript request".into(),
        });
    }
    let replay = agent_runtime::replay_transcript(
        request["input"].clone(),
        CANDIDATE_FORECAST_FEE_MGC,
    )?;
    Ok(replay.output)
}
