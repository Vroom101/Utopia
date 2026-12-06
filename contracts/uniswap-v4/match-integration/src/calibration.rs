//! The synthetic NOT_CALIBRATED Exhibition calibration report that `match_runner::season::build` writes for a retail
//! 0.9 Season, rebuilt here field for field (that builder is not public). The result is accepted only if its typed
//! digest equals the `calibrationReportSha256` that the runner's own public `season_inputs` reports for the same
//! Ruleset, so the bytes are exactly those of the runner's Season.
use canonical_codec as codec;
use serde_json::{json, Value};

use crate::{canon, Error, Result};

const LOCK: &[u8] = include_bytes!("../../../../Cargo.lock");
const AGENT_MANIFEST: &[u8] = include_bytes!("../../../../crates/native-agent/Cargo.toml");
const AGENT_LIB: &[u8] = include_bytes!("../../../../crates/native-agent/src/lib.rs");
const AGENT_MAIN: &[u8] = include_bytes!("../../../../crates/native-agent/src/main.rs");
/// `match_runner::season::BASELINES`.
const BASELINES: [&str; 5] = ["Producer", "Manufacturer", "Trader", "Adaptive", "BuyAndHold"];

fn artifact(label: &str) -> Result<String> {
    let note = format!("AgentCapital local entrant: {label}\n");
    let entries = [
        codec::AcarEntry { path: "Cargo.lock", mode: 0, content: LOCK },
        codec::AcarEntry { path: "Cargo.toml", mode: 0, content: AGENT_MANIFEST },
        codec::AcarEntry { path: "ENTRANT.txt", mode: 0, content: note.as_bytes() },
        codec::AcarEntry { path: "src/lib.rs", mode: 0, content: AGENT_LIB },
        codec::AcarEntry { path: "src/main.rs", mode: 0, content: AGENT_MAIN },
    ];
    Ok(hex::encode(codec::sha256_artifact(&codec::encode_acar1(&entries)?)?))
}

fn digest(domain: &str, schema: &str, value: &Value) -> Result<String> {
    Ok(hex::encode(codec::sha256_json::retail(domain, schema, &serde_json::to_vec(value)?, "0.9")?))
}

/// `(canonical bytes, typed CALIBRATION_REPORT digest)` of the report, checked against `expected_sha256`.
pub fn report(ruleset: &Value, expected_sha256: &str) -> Result<(Vec<u8>, String)> {
    let validate = |schema: &str, value: &Value| -> Result<Value> {
        Ok(codec::validate_json::retail_anchored(schema, &serde_json::to_vec(value)?, "0.9")?)
    };
    let ruleset = validate("ruleset", ruleset)?;
    let runtime = validate("runtime-configuration", &ruleset["runtime"])?;
    let baselines = BASELINES.iter().map(|id| artifact(&format!("baseline-{id}"))).collect::<Result<Vec<_>>>()?;
    let report = validate("calibration-report", &json!({
        "schemaVersion": "0.9", "rulesetSha256": digest("RULESET", "ruleset", &ruleset)?, "devEpoch": "0", "heldoutEpoch": "0",
        "heldoutRunCount": "0", "parameterChanges": [], "bankruptcyRate": [], "firstPlaceCredit": [],
        "invariantViolations": [], "meanReturnByTier": [], "perMatchReturns": [], "seatBiasMeasurements": [],
        "toolUsage": [], "tuningHistory": [], "suites": [],
        "calibrationBaselines": [{"artifactSha256": artifact("calibration-IDLE")?, "baselineId": "IDLE"}],
        "baselineArtifactSha256": baselines,
        "gates": [{"name": "retail independent verification", "status": "NOT_RUN"}],
        "npcWalletMetrics": [], "retailChannelMetrics": [], "retailCheckEvidence": [],
        "overallResult": "NOT_CALIBRATED", "runtimeConfiguration": runtime,
    }))?;
    let sha = digest("CALIBRATION_REPORT", "calibration-report", &report)?;
    if sha != expected_sha256 {
        return Err(Error::new("CALIBRATION_REPORT_MISMATCH",
            format!("rebuilt report {sha} differs from the runner's Season calibrationReportSha256 {expected_sha256}")));
    }
    Ok((canon(&report)?, sha))
}
