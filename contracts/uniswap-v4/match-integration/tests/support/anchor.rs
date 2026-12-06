use std::path::PathBuf;
use std::process::Command;

use match_integration::{canon, sha256_hex};
use serde_json::{Value, json};

pub const SIGNER: &str = "0x7e5f4552091a69125d5dfcb7b8c2659029395bdf";
pub const INPUTS: [&str; 11] = ["chainId", "logicalMatchId", "attempt", "attemptId", "scenarioId", "scenarioSeedCommitment",
    "matchManifestSha256", "rulesetSha256", "matchDomain", "firstTurn", "ackSigner"];
const DEPLOYMENT: [&str; 7] = ["genesisHash", "authority", "bindingDigest", "admissionTransaction", "admissionBlock",
    "admissionBlockHash", "operators"];

pub fn cast() -> PathBuf {
    std::env::var_os("UTOPIA_ANCHOR_CAST").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("cast"))
}

fn sign(payload: &Value, key: &str) -> Value {
    let digest = format!("0x{}", sha256_hex(&canon(payload).unwrap()));
    let output = Command::new(cast()).args(["wallet", "sign", &digest, "--private-key", key]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let mut ack = payload.clone();
    ack["signature"] = json!(String::from_utf8(output.stdout).unwrap().trim());
    ack
}

pub fn signed(one: &Value, two: &mut Value, executables: Value, key_number: u8) -> (Value, Value) {
    // Public test scalars are only used to sign fixture data.
    signed_with_key(one, two, executables, &format!("0x{key_number:064x}"))
}

pub fn signed_with_key(one: &Value, two: &mut Value, executables: Value, key: &str) -> (Value, Value) {
    let one_sha = sha256_hex(&canon(one).unwrap());
    two["stage1Sha256"] = json!(one_sha);
    for key in INPUTS {
        two[key] = one[key].clone();
    }
    let mut payload = json!({"format": "utopia-contract-anchor-ack/v2", "stage1Sha256": one_sha,
        "stage2Sha256": sha256_hex(&canon(two).unwrap()), "executables": executables});
    for key in INPUTS.into_iter().chain(DEPLOYMENT) {
        payload[key] = two[key].clone();
    }
    let ack = sign(&payload, key);
    (payload, ack)
}
