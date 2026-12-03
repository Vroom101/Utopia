use canonical_codec::validate_json;
use serde_json::{Value, json};

const P20: &[u8] = include_bytes!("../../../fixtures/golden/retail/ruleset-0.9.p20.json");

#[test]
fn legacy_validate_json_rejects_retail_wait_after_legacy_init() {
    let init = include_bytes!("../../../tests/schema/fixtures/valid/runtime-message--init.json");
    let init = validate_json("runtime-message", init).unwrap();
    assert_eq!(init["schemaVersion"], "0.8");
    assert_eq!(init["type"], "INIT");
    let wait = fixture_bytes("valid", "runtime-message--wait.json");
    let error = validate_json("runtime-message", &wait).unwrap_err();
    assert_eq!(error.code, "SCHEMA");
}

#[test]
fn legacy_validate_json_retains_the_v6_schema_registry() {
    let cases = [
        ("match-trace", include_bytes!("../../../tests/schema/fixtures/valid/match-trace--event.json").as_slice()),
        ("agent-inputs", br#"{"schemaVersion":"0.8","inputs":[]}"#.as_slice()),
    ];
    for (schema, bytes) in cases {
        let result = validate_json(schema, bytes).map_err(|error| (error.code, error.reason));
        assert_eq!(result, Err(("SCHEMA", format!("unknown schema {schema}"))));
    }
}

#[test]
fn legacy_typed_hashes_use_v6_schema_names_and_version_validation() {
    let error = canonical_codec::sha256_json("WRONG", "retail/ruleset", P20).unwrap_err();
    assert_eq!(
        (error.code, error.reason.as_str()),
        ("SCHEMA", "unsupported typed hash schema retail/ruleset"),
    );
    assert_eq!(canonical_codec::sha256_json("RULESET", "ruleset", P20).unwrap_err().code, "SCHEMA");
    let event = fixture_bytes("valid", "event--retail-ordered.json");
    assert_eq!(canonical_codec::sha256_event(&[0; 32], &event).unwrap_err().code, "SCHEMA");
    let legacy = include_bytes!("../../../tests/schema/fixtures/valid/ruleset--candidate.json");
    assert!(canonical_codec::sha256_json("RULESET", "ruleset", legacy).is_ok());
}

#[test]
fn retail_ruleset_dispatch_accepts_p20_and_rejects_legacy_nested_runtime() {
    let mut ruleset = validate_json::retail("ruleset", P20).unwrap();
    assert_eq!(ruleset["runtime"]["byteLimits"]["maxMessageBytes"], "4678");
    ruleset["runtime"]["schemaVersion"] = json!("0.8");
    assert_eq!(validate_json::retail("ruleset", &serde_json::to_vec(&ruleset).unwrap()).unwrap_err().code, "SCHEMA");
    let mut legacy: Value = serde_json::from_slice(include_bytes!("../../../tests/schema/fixtures/valid/ruleset--candidate.json")).unwrap();
    legacy["runtime"]["schemaVersion"] = json!("0.9");
    assert_eq!(validate_json("ruleset", &serde_json::to_vec(&legacy).unwrap()).unwrap_err().code, "SCHEMA");
}

#[test]
fn retail_observation_hash_binds_inner_version_and_full_payload() {
    let vectors: Value = serde_json::from_slice(include_bytes!("../../../fixtures/golden/retail/typed-hashes.json")).unwrap();
    for vector in vectors["typed"].as_array().unwrap().iter().filter(|row| row["schema"] == "observation") {
        let bytes = serde_json::to_vec(&vector["object"]).unwrap();
        let actual = canonical_codec::sha256_json::retail("OBSERVATION", "observation", &bytes, "0.9").unwrap();
        assert_eq!(hex::encode(actual), vector["sha256"]);
        assert_eq!(canonical_codec::sha256_json("OBSERVATION", "observation", &bytes).unwrap_err().code, "SCHEMA");
        assert_eq!(canonical_codec::sha256_json::retail("OBSERVATION", "observation", &bytes, "0.8").unwrap_err().code,
            "ECONOMY_VERSION_MISMATCH");
        let mut wrong = vector["object"].clone();
        wrong["schemaVersion"] = json!("0.8");
        let error = canonical_codec::sha256_json::retail("OBSERVATION", "observation",
            &serde_json::to_vec(&wrong).unwrap(), "0.9").unwrap_err();
        assert_eq!(error.code, "ECONOMY_VERSION_MISMATCH");
    }
}

fn fixture_bytes(directory: &str, name: &str) -> Vec<u8> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/schema/fixtures/retail");
    std::fs::read(root.join(directory).join(name)).unwrap()
}

#[test]
fn retail_schema_fixture_matrix() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/schema/fixtures/retail");
    for directory in ["valid", "invalid"] {
        for entry in std::fs::read_dir(root.join(directory)).unwrap() {
            let entry = entry.unwrap();
            let filename = entry.file_name();
            let filename = filename.to_str().unwrap();
            if !filename.ends_with(".json") {
                continue;
            }
            let (schema, _) = filename.split_once("--").unwrap();
            let result = validate_json::retail(schema, &fixture_bytes(directory, filename));
            if directory == "valid" {
                assert!(result.is_ok(), "{filename}: {result:?}");
            } else {
                assert_eq!(result.unwrap_err().code, "SCHEMA", "{filename}");
            }
        }
    }
}

#[test]
fn retail_typed_and_event_chain_vectors_match_independent_preimages() {
    let vectors: Value = serde_json::from_slice(include_bytes!("../../../fixtures/golden/retail/typed-hashes.json")).unwrap();
    for vector in vectors["typed"].as_array().unwrap() {
        let schema = vector["schema"].as_str().unwrap();
        let domain = vector["domain"].as_str().unwrap();
        let mut bytes = serde_json::to_vec(&vector["object"]).unwrap();
        let actual = canonical_codec::sha256_json::retail(domain, schema, &bytes, "0.9").unwrap();
        assert_eq!(hex::encode(actual), vector["sha256"], "{domain}");
        bytes.push(b'\n');
        assert_eq!(canonical_codec::sha256_json::retail(domain, schema, &bytes, "0.9").unwrap(), actual);
        assert_eq!(canonical_codec::sha256_json::retail("WRONG", schema, &bytes, "0.9").unwrap_err().code, "DOMAIN");
    }

    let genesis = &vectors["eventGenesis"];
    let match_digest = decode_digest(&genesis["matchManifestSha256"]);
    let mut previous = canonical_codec::sha256_event_genesis(&match_digest);
    assert_eq!(hex::encode(previous), genesis["sha256"]);
    for link in vectors["eventLinks"].as_array().unwrap() {
        assert_eq!(decode_digest(&link["previousSha256"]), previous);
        previous = canonical_codec::sha256_event::retail(&previous, &serde_json::to_vec(&link["object"]).unwrap(), "0.9").unwrap();
        assert_eq!(hex::encode(previous), link["sha256"]);
    }
}

fn decode_digest(value: &Value) -> [u8; 32] {
    hex::decode(value.as_str().unwrap()).unwrap().try_into().unwrap()
}

#[test]
fn retail_codec_rejects_unknown_and_incompatible_tags_without_fallback() {
    let mut frame: Value = serde_json::from_slice(&fixture_bytes("valid", "runtime-message--observation.json")).unwrap();
    assert_eq!(validate_json::retail_anchored("runtime-message", &serde_json::to_vec(&frame).unwrap(), "0.8").unwrap_err().code,
        "ECONOMY_VERSION_MISMATCH");
    frame["schemaVersion"] = json!("0.8");
    let bytes = serde_json::to_vec(&frame).unwrap();
    assert_eq!(validate_json::retail("runtime-message", &bytes).unwrap_err().code, "SCHEMA");
    assert_eq!(validate_json::retail_anchored("runtime-message", &bytes, "0.9").unwrap_err().code, "ECONOMY_VERSION_MISMATCH");
    frame["schemaVersion"] = json!("0.10");
    assert_eq!(validate_json::retail("runtime-message", &serde_json::to_vec(&frame).unwrap()).unwrap_err().code, "SCHEMA");

    let bytes = fixture_bytes("invalid", "match-trace--mixed-inner-event.json");
    assert_eq!(validate_json::retail_anchored("match-trace", &bytes, "0.9").unwrap_err().code, "ECONOMY_VERSION_MISMATCH");
    let bytes = fixture_bytes("invalid", "replay-viewer-input--mixed-game-state.json");
    assert_eq!(validate_json::retail_anchored("replay-viewer-input", &bytes, "0.9").unwrap_err().code, "ECONOMY_VERSION_MISMATCH");
}

#[test]
fn retail_rng_preimages_and_priority_match_the_scenario_vector() {
    let vectors: Value = serde_json::from_slice(include_bytes!(
        "../../../fixtures/golden/retail/scenario-rng.json"
    )).unwrap();
    for scenario in [&vectors, &vectors["advancing"]] {
        let seed = decode_digest(&scenario["scenarioSeed"]).into();
        for stream in scenario["streams"].as_array().unwrap() {
            let id = stream["streamId"].as_str().unwrap().parse().unwrap();
            let turn = stream["turn"].as_str().unwrap().parse().unwrap();
            for draw in stream["words"].as_array().unwrap() {
                let index = draw["drawIndex"].as_str().unwrap().parse().unwrap();
                let word = canonical_codec::derive_rng_draw(seed, id, turn, index);
                assert_eq!(hex::encode(word), draw["word"]);
            }
        }
    }
    let priority = &vectors["priorityCrosscheck"];
    let seed = decode_digest(&priority["scenarioSeed"]).into();
    let word = canonical_codec::derive_rng_draw(seed, 19, 0, 0);
    assert_eq!(hex::encode(word), priority["word"]);
    let residue = word.as_slice().iter().fold(0_u16, |value, &byte| (value * 256 + u16::from(byte)) % 6);
    assert_eq!(residue.to_string(), priority["priorityBaseSeat"]);
}
