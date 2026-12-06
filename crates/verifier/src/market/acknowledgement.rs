//! Wire format used by both the verifier and the Match executable.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use canonical_codec as codec;
use serde_json::{json, Value};

pub const FORMAT: &str = "utopia-contract-anchor-ack/v2";
pub const STAGE1: &str = "anchor/stage1.json";
pub const STAGE2: &str = "anchor/stage2.json";
pub const ACK: &str = "anchor/anchor-ack.json";
pub const MAX_BYTES: u64 = 64 << 10;

pub const INPUT_FIELDS: [&str; 11] = [
    "chainId", "logicalMatchId", "attempt", "attemptId", "scenarioId", "scenarioSeedCommitment",
    "matchManifestSha256", "rulesetSha256", "matchDomain", "firstTurn", "ackSigner",
];
pub const CHAIN_FIELDS: [&str; 7] = [
    "genesisHash", "authority", "bindingDigest", "admissionTransaction", "admissionBlock",
    "admissionBlockHash", "operators",
];
pub const EXECUTABLES: [&str; 3] = ["agentcapitalMatchSha256", "nativePolicySha256", "verifierSha256"];

#[derive(Debug)]
pub struct AckError(pub &'static str, pub String);

pub fn error(code: &'static str, field: impl Into<String>) -> AckError {
    AckError(code, field.into())
}

pub fn sha(bytes: &[u8]) -> String {
    hex::encode(codec::sha256_raw(bytes))
}

pub fn file_sha(path: &Path) -> Result<String, AckError> {
    std::fs::read(path).map(|bytes| sha(&bytes))
        .map_err(|e| error("ANCHOR_EXECUTABLE", format!("{}: {e}", path.display())))
}

pub fn read(path: &Path, missing: &'static str) -> Result<Vec<u8>, AckError> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(|e| error(missing, format!("{}: {e}", path.display())))?
        .take(MAX_BYTES + 1).read_to_end(&mut bytes)
        .map_err(|e| error("ANCHOR_INPUT", format!("{}: {e}", path.display())))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(error("ANCHOR_INPUT", format!("{} exceeds the anchor size limit", path.display())));
    }
    Ok(bytes)
}

pub fn parse(bytes: &[u8], name: &str) -> Result<Value, AckError> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(error("ANCHOR_INPUT", name));
    }
    let value = codec::parse_json(bytes).map_err(|e| error("ANCHOR_INPUT", format!("{name}: {}", e.code)))?;
    if !value.is_object() {
        return Err(error("ANCHOR_INPUT", name));
    }
    Ok(value)
}

pub fn canonical(value: &Value) -> Result<Vec<u8>, AckError> {
    codec::canonicalize_json(value.to_string().as_bytes())
        .map_err(|e| error("ANCHOR_INPUT", e.code))
}

fn hex_field(value: &Value, prefix: &str, len: usize) -> bool {
    value.as_str().and_then(|s| s.strip_prefix(prefix)).is_some_and(|s|
        s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

pub fn signer(value: &Value) -> bool {
    hex_field(value, "0x", 40) && value != "0x0000000000000000000000000000000000000000"
}

pub fn compare(left: &Value, right: &Value, fields: &[&str], code: &'static str) -> Result<(), AckError> {
    for &key in fields {
        if left[key].is_null() || left[key] != right[key] {
            return Err(error(code, key));
        }
    }
    Ok(())
}

pub fn stage1(bytes: &[u8], pin: &str) -> Result<Value, AckError> {
    if sha(bytes) != pin {
        return Err(error("ANCHOR_STAGE1_DIGEST", "stage1Sha256"));
    }
    let one = parse(bytes, STAGE1)?;
    if one["format"] != "utopia-contract-expectation-stage1/v1" || !signer(&one["ackSigner"]) {
        return Err(error("ANCHOR_SIGNER_PIN", "stage1/ackSigner"));
    }
    Ok(one)
}

pub fn status(ack: &Value) -> Result<(), AckError> {
    match ack["format"].as_str() {
        Some(FORMAT) if !hex_field(&ack["signature"], "0x", 130) =>
            Err(error("ANCHOR_ACK_UNSIGNED", "anchor-ack/signature")),
        Some(FORMAT) => Ok(()),
        None | Some("utopia-contract-anchor-ack/v1") =>
            Err(error("LEGACY_UNSIGNED", "anchor-ack/format")),
        _ => Err(error("ANCHOR_ACK_FORMAT", "anchor-ack/format")),
    }
}

pub fn payload(one: &Value, one_sha: &str, two_bytes: &[u8], executables: &Value) -> Result<Value, AckError> {
    let two = parse(two_bytes, STAGE2)?;
    if two["format"] != "utopia-contract-expectation-stage2/v1" {
        return Err(error("ANCHOR_INPUT", "stage2/format"));
    }
    if two["issuedBeforeCompletion"] != true || two["authorityStatusAtIssue"] != "1"
        || two["lastOrdinalAtIssue"] != "0" || two["headBlockAtIssue"] != two["admissionBlock"] {
        return Err(error("ANCHOR_STAGE2_RETROSPECTIVE", "stage2/admission state"));
    }
    if two["stage1Sha256"] != one_sha {
        return Err(error("ANCHOR_STAGE1_DIGEST", "stage2/stage1Sha256"));
    }
    compare(one, &two, &INPUT_FIELDS, "ANCHOR_STAGE_MISMATCH")?;
    if executables.as_object().is_none_or(|fields| fields.len() != EXECUTABLES.len())
        || !EXECUTABLES.iter().all(|field| hex_field(&executables[field], "", 64)) {
        return Err(error("ANCHOR_EXECUTABLE", "anchor-ack/executables"));
    }
    let mut payload = json!({"format": FORMAT, "stage1Sha256": one_sha, "stage2Sha256": sha(two_bytes),
        "executables": executables});
    for key in INPUT_FIELDS.into_iter().chain(CHAIN_FIELDS) {
        if two[key].is_null() {
            return Err(error("ANCHOR_INPUT", format!("stage2/{key}")));
        }
        payload[key] = two[key].clone();
    }
    Ok(payload)
}

pub fn message(payload: &Value) -> Result<String, AckError> {
    Ok(format!("0x{}", sha(&canonical(payload)?)))
}

pub fn cast_path() -> Result<PathBuf, AckError> {
    let candidate = if let Some(path) = std::env::var_os("UTOPIA_ANCHOR_CAST") {
        Some(PathBuf::from(path))
    } else {
        std::env::var_os("PATH").and_then(|paths| std::env::split_paths(&paths)
            .filter(|path| path.is_absolute()).map(|p| p.join(format!("cast{}", std::env::consts::EXE_SUFFIX)))
            .find(|path| path.is_file()))
    };
    candidate.filter(|path| path.is_absolute() && path.is_file())
        .ok_or_else(|| error("ANCHOR_CAST", "set UTOPIA_ANCHOR_CAST to the trusted absolute cast executable path"))
}

pub fn verify(one_bytes: &[u8], two_bytes: &[u8], ack_bytes: &[u8], pin: &str) -> Result<Value, AckError> {
    let mut ack = parse(ack_bytes, ACK)?;
    status(&ack)?;
    if canonical(&ack)? != ack_bytes {
        return Err(error("ANCHOR_ACK_FORMAT", "ack must be canonical JSON"));
    }
    let one = stage1(one_bytes, pin)?;
    if ack["stage1Sha256"] != pin {
        return Err(error("ANCHOR_STAGE1_DIGEST", "anchor-ack/stage1Sha256"));
    }
    if ack["stage2Sha256"] != sha(two_bytes) {
        return Err(error("ANCHOR_STAGE2_DIGEST", "anchor-ack/stage2Sha256"));
    }
    let signed = payload(&one, pin, two_bytes, &ack["executables"])?;
    let signature = ack.as_object_mut().expect("parsed object").remove("signature").expect("validated signature");
    if ack != signed {
        return Err(error("ANCHOR_ACK_MISMATCH", "ack payload differs from its stages"));
    }
    let output = Command::new(cast_path()?).args(["wallet", "verify", "--address",
        one["ackSigner"].as_str().expect("validated signer"), &message(&signed)?,
        signature.as_str().expect("validated signature")])
        .stdin(Stdio::null()).output().map_err(|e| error("ANCHOR_CAST", e.to_string()))?;
    if !output.status.success() {
        return Err(error("ANCHOR_ACK_SIGNATURE", "signature does not verify against stage1/ackSigner"));
    }
    Ok(signed)
}
