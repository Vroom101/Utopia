use std::io::{self, Read};

use canonical_codec::{
    AcarEntry, B256, CodecError, Result, RosterEntry, SeasonFields, canonicalize_json, decode_acar1, derive_agent_seed,
    derive_baseline_seed, derive_master_seed, derive_match_seed, derive_scenario_seed,
    derive_season_commitment, encode_acar1, encode_final_roster, encode_roster,
    keccak_domain, keccak256, parse_decimal_integer, parse_json, parse_unsigned, sha256_event, sha256_event_genesis, sha256_json,
    sha256_artifact, sha256_raw, validate_json,
};
use serde_json::{Value, json};

fn error(code: &'static str, reason: impl Into<String>) -> CodecError {
    CodecError { code, reason: reason.into() }
}

fn string<'a>(object: &'a Value, field: &str) -> Result<&'a str> {
    object[field].as_str().ok_or_else(|| error("SCHEMA", format!("{field} must be a string")))
}

fn bytes(object: &Value, field: &str) -> Result<Vec<u8>> {
    hex::decode(string(object, field)?).map_err(|e| error("HEX", format!("{field}: {e}")))
}

fn fixed_bytes<const N: usize>(text: &str, field: &str) -> Result<[u8; N]> {
    if text.len() != N * 2 {
        return Err(error("DIGEST_LENGTH", format!("{field} must encode {N} bytes")));
    }
    if text.bytes().any(|b| !b.is_ascii_digit() && !(b'a'..=b'f').contains(&b)) {
        return Err(error("HEX", format!("{field} must use lowercase hexadecimal")));
    }
    let mut result = [0; N];
    hex::decode_to_slice(text, &mut result).map_err(|e| error("HEX", e.to_string()))?;
    Ok(result)
}

fn roster_entries(input: &Value) -> Result<Vec<RosterEntry>> {
    let rows = input["entries"].as_array().ok_or_else(|| error("SCHEMA", "entries must be an array"))?;
    rows.iter().map(|row| {
        let fields = row.as_array().filter(|row| row.len() == 5)
            .ok_or_else(|| error("SCHEMA", "each roster row must contain five fields"))?;
        let field = |index: usize| fields[index].as_str()
            .ok_or_else(|| error("SCHEMA", "roster fields must be strings"));
        Ok(RosterEntry {
            participantId: parse_unsigned(field(0)?)?,
            slot: parse_unsigned(field(1)?)?,
            submissionSeq: parse_unsigned(field(2)?)?,
            artifactSha256: fixed_bytes(field(3)?, "artifactSha256")?.into(),
            sourceManifestSha256: fixed_bytes(field(4)?, "sourceManifestSha256")?.into(),
        })
    }).collect()
}

fn digest(value: impl AsRef<[u8]>) -> Value {
    json!({"digestHex": hex::encode(value)})
}

fn digest_field(object: &Value, field: &str) -> Result<B256> {
    Ok(fixed_bytes(string(object, field)?, field)?.into())
}

fn decimal_field<'a>(object: &'a Value, field: &str) -> Result<&'a str> {
    object[field].as_str()
        .ok_or_else(|| error("INTEGER_SYNTAX", format!("{field} must be a decimal string")))
}

fn integer<T: std::str::FromStr>(object: &Value, field: &str) -> Result<T> {
    parse_unsigned(decimal_field(object, field)?)
}

fn season_fields(input: &Value) -> Result<SeasonFields> {
    Ok(SeasonFields {
        chainId: integer(input, "chainId")?,
        registryAddress: fixed_bytes(string(input, "registryAddress")?, "registryAddress")?.into(),
        seasonId: integer(input, "seasonId")?,
        mode: integer(input, "mode")?,
        rulesetSha256: digest_field(input, "rulesetSha256")?,
        calibrationReportSha256: digest_field(input, "calibrationReportSha256")?,
        rosterKeccak256: digest_field(input, "rosterKeccak256")?,
        schedulePolicySha256: digest_field(input, "schedulePolicySha256")?,
        baselineSetSha256: digest_field(input, "baselineSetSha256")?,
        targetBlock: integer(input, "targetBlock")?,
    })
}

fn baseline_seed(input: &Value) -> Result<B256> {
    let scenario = digest_field(input, "scenarioSeed")?;
    let tier = integer(input, "tierId")?;
    let seat = integer(input, "seatId")?;
    let artifact = digest_field(input, "artifactSha256")?;
    match (input.get("baselineId"), input.get("baselineSet")) {
        (Some(id), Some(set)) => derive_baseline_seed(
            scenario, tier, seat,
            id.as_str().ok_or_else(|| error("SCHEMA", "baselineId must be a string"))?,
            artifact, set,
        ),
        _ => Err(error("BASELINE_IDENTITY_REQUIRED", "baselineId and baselineSet are required")),
    }
}

fn archive_from_request(input: &Value) -> Result<Vec<u8>> {
    let rows = input["entries"].as_array().ok_or_else(|| error("SCHEMA", "entries must be an array"))?;
    let content = rows.iter().map(|row| bytes(row, "contentHex")).collect::<Result<Vec<_>>>()?;
    let entries = rows.iter().zip(&content).map(|(row, content)| {
        let mode = row["mode"].as_u64().and_then(|mode| u8::try_from(mode).ok())
            .ok_or_else(|| error("ACAR_MODE", "mode must be a byte"))?;
        Ok(AcarEntry { path: string(row, "path")?, mode, content })
    }).collect::<Result<Vec<_>>>()?;
    encode_acar1(&entries)
}

fn run(request: &Value) -> Result<Value> {
    if request["schemaVersion"] != "0.8" || !request["input"].is_object() {
        return Err(error("SCHEMA", "expected a 0.8 request with an input object"));
    }
    let input = &request["input"];
    match string(request, "op")? {
        "canonicalizeJson" => Ok(json!({
            "canonicalHex": hex::encode(canonicalize_json(&bytes(input, "inputHex")?)?)
        })),
        "sha256Json" => Ok(digest(sha256_json(
            string(input, "domain")?, string(input, "schema")?, &bytes(input, "inputHex")?,
        )?)),
        "sha256EventGenesis" => Ok(digest(sha256_event_genesis(&fixed_bytes(string(input, "matchManifestSha256")?, "matchManifestSha256")?))),
        "sha256Event" => Ok(digest(sha256_event(&fixed_bytes(string(input, "previousHash")?, "previousHash")?, &bytes(input, "inputHex")?)?)),
        "sha256Raw" => Ok(digest(sha256_raw(&bytes(input, "inputHex")?))),
        "sha256Artifact" => Ok(digest(sha256_artifact(&bytes(input, "inputHex")?)?)),
        "validateJson" => {
            validate_json(string(input, "schema")?, &bytes(input, "inputHex")?)?;
            Ok(json!({}))
        }
        "keccakDomain" => Ok(digest(keccak_domain(string(input, "domain")?))),
        "keccak256" => Ok(digest(keccak256(bytes(input, "inputHex")?))),
        "encodeRoster" => {
            let season_id = parse_unsigned(string(input, "seasonId")?)?;
            Ok(json!({"abiHex": hex::encode(encode_roster(season_id, roster_entries(input)?)?)}))
        }
        "encodeFinalRoster" => Ok(json!({
            "abiHex": hex::encode(encode_final_roster(&input["roster"], &input["baselineSet"])?)
        })),
        "deriveSeasonCommitment" => Ok(digest(derive_season_commitment(season_fields(input)?)?)),
        "deriveMasterSeed" => Ok(digest(derive_master_seed(
            digest_field(input, "seasonCommitmentKeccak256")?, digest_field(input, "targetBlockHash")?,
        ))),
        "deriveScenarioSeed" => Ok(digest(derive_scenario_seed(
            digest_field(input, "masterSeed")?, integer(input, "stage")?, integer(input, "scenarioIndex")?,
        ))),
        "deriveMatchSeed" => Ok(digest(derive_match_seed(
            digest_field(input, "scenarioSeed")?, integer(input, "tierId")?, integer(input, "matchIndex")?,
        ))),
        "deriveAgentSeed" => Ok(digest(derive_agent_seed(
            digest_field(input, "matchSeed")?, integer(input, "seatId")?,
        ))),
        "deriveBaselineSeed" => Ok(digest(baseline_seed(input)?)),
        "encodeAcar1" => Ok(json!({"archiveHex": hex::encode(archive_from_request(input)?)})),
        "decodeAcar1" => {
            let archive = bytes(input, "archiveHex")?;
            let entries: Vec<_> = decode_acar1(&archive)?.into_iter().map(|entry| {
                json!({"path": entry.path, "mode": entry.mode, "contentHex": hex::encode(entry.content)})
            }).collect();
            Ok(json!({"entries": entries}))
        }
        "parseDecimalInteger" => Ok(json!({"value": parse_decimal_integer(
            decimal_field(input, "input")?, decimal_field(input, "min")?, decimal_field(input, "max")?,
        )?})),
        op => Err(error("UNSUPPORTED_OPERATION", op)),
    }
}

fn main() -> io::Result<()> {
    let mut input = Vec::new();
    io::stdin().lock().read_to_end(&mut input)?;
    let result = parse_json(&input).and_then(|request| run(&request));
    let response = match result {
        Ok(output) => json!({"ok": true, "output": output}),
        Err(err) => json!({"ok": false, "error": {"code": err.code, "reason": err.reason}}),
    };
    serde_json::to_writer(io::stdout().lock(), &response)?;
    Ok(())
}
