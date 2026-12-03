//! Offline digest constructions. Typed documents use `SHA256(UTF8(domain) 00 RFC8785(document))` under NEW
//! `AGENTCAPITAL_OFFLINE_CAL_*_V1` domains; arm root and Match evidence id are raw binary constructions.

use serde_json::Value;

use crate::{Result, canonical, error, sha256_domain};

pub const OFFLINE_DOMAINS: [&str; 5] = [
    "OFFLINE_CAL_PLAN", "OFFLINE_CAL_POLICY", "OFFLINE_CAL_MATCH_MANIFEST", "OFFLINE_CAL_LEDGER", "OFFLINE_CAL_INVENTORY",
];

/// Typed digest of an already-validated offline document. Tournament domains are refused.
pub fn typed_digest(domain: &str, document: &Value) -> Result<[u8; 32]> {
    if !OFFLINE_DOMAINS.contains(&domain) {
        return Err(error("OFFLINE_DOMAIN", format!("{domain} is not an offline calibration domain")));
    }
    Ok(sha256_domain(&format!("AGENTCAPITAL_{domain}_V1"), &[&canonical::encode(document)]))
}

/// `SHA256("AGENTCAPITAL_OFFLINE_CAL_ARM_V1" 00 raw32(plan) be16(len(arm)) arm)`.
pub fn arm_root(plan_sha256: &[u8; 32], arm_id: &str) -> [u8; 32] {
    sha256_domain("AGENTCAPITAL_OFFLINE_CAL_ARM_V1", &[plan_sha256, &(arm_id.len() as u16).to_be_bytes(), arm_id.as_bytes()])
}

/// `SHA256("AGENTCAPITAL_OFFLINE_CAL_MATCH_ID_V1" 00 raw32(armRoot) u8(stage) be32(matchIndex))`.
pub fn match_evidence_id(arm_root: &[u8; 32], stage: u8, match_index: u32) -> [u8; 32] {
    sha256_domain("AGENTCAPITAL_OFFLINE_CAL_MATCH_ID_V1", &[arm_root, &[stage], &match_index.to_be_bytes()])
}
