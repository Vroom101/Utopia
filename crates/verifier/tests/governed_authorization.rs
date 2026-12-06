//! Canonical EngineSwapAuthorizationV1: independent Rust recomputation of the abi2 vectors (42) and refusal of
//! wrong signer, stale/revoked/wrong epoch, wrong Account/attempt/binding/seat/direction/chain/adapter, altered
//! amounts after signing, expiry, int256-min, high-s and malformed signatures.
use serde_json::{Value, json};

fn vectors() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/governed/abi2-vectors.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn vector(name: &str) -> Value {
    let all = vectors();
    let corpus = all["vectors"].as_array().unwrap();
    let found = corpus.iter().find(|vector| vector["name"] == name).unwrap();
    let method = if let Some(base) = found["mutatedFrom"].as_str() {
        &corpus.iter().find(|vector| vector["name"] == base).unwrap()["functionName"]
    } else {
        &found["functionName"]
    };
    json!({"functionName": method, "inputs": found["inputs"], "signature": found["expected"]["signature"]})
}

/// Expectation for the abi2 Qual2 fixture: Seat 4, synthetic adapter/Account, test signer epoch 1.
fn expectation() -> Value {
    let all = vectors();
    let q = &all["fixtures"]["qual2"];
    json!({"chainId": "31337", "adapter": "0x00000000000000000000000000000000000ada97",
        "attemptId": q["attemptId"], "bindingDigest": q["bindingDigest"],
        "governedAccount": "0x00000000000000000000000000000000000acc04", "seat": 4,
        "signer": all["testSigner"]["address"], "activeEpoch": 1, "revokedEpochs": [],
        "gc": q["gc"], "raw": q["raw"], "part": q["part"], "hook": q["hook"], "matchDomain": q["matchDomain"],
        "scenarioId": q["scenarioId"], "seatCustody": q["seatAddress"], "blockNumber": "120"})
}

fn code(authorization: &Value, expectation: &Value) -> String {
    let verdict = verifier::check_engine_authorization(authorization, expectation);
    if verdict["ok"] == true { "OK".to_owned() } else { verdict["code"].as_str().unwrap().to_owned() }
}

#[test]
fn governed_all_42_canonical_vectors_recompute_and_recover() {
    let report = verifier::verify_engine_authorization_vectors(&vectors());
    assert_eq!(report["failures"], json!([]), "{report}");
    assert_eq!(report["ok"], true);
    assert_eq!(report["vectors"], 42);
    assert_eq!(report["distinctDigests"], 42);
}

#[test]
fn governed_base_vectors_pass_full_expectation_including_u2_identities() {
    for name in ["buy_raw", "sell_raw", "buy_part", "sell_part"] {
        let auth = vector(name);
        let mut x = expectation();
        x["blockNumber"] = auth["inputs"]["op"]["deadlineBlock"].clone(); // inclusive boundary
        assert_eq!(code(&auth, &x), "OK", "{name}");
    }
}

#[test]
fn governed_refuses_wrong_signer_and_epochs() {
    let auth = vector("buy_raw");
    let mut x = expectation();
    x["signer"] = json!("0x9965507d1a55bcc2695c58ba16fb37d819b0a4dc");
    assert_eq!(code(&auth, &x), "AUTH_WRONG_SIGNER");
    let mut x = expectation();
    x["activeEpoch"] = json!(2);
    assert_eq!(code(&auth, &x), "AUTH_STALE_EPOCH");
    let mut x = expectation();
    x["revokedEpochs"] = json!([1]);
    assert_eq!(code(&auth, &x), "AUTH_REVOKED_EPOCH");
    assert_eq!(code(&vector("mut_signerEpoch_2"), &expectation()), "AUTH_WRONG_EPOCH");
    assert_eq!(code(&vector("mut_signerEpoch_0"), &expectation()), "AUTH_WRONG_EPOCH");
    assert_eq!(code(&vector("mut_signerEpoch_u64max"), &expectation()), "AUTH_WRONG_EPOCH");
}

#[test]
fn governed_refuses_field_mutations() {
    let cases = [
        ("mut_governedAccount", "AUTH_UNASSOCIATED_ACCOUNT"), ("mut_attemptId", "AUTH_WRONG_ATTEMPT"),
        ("mut_bindingDigest", "AUTH_WRONG_BINDING"), ("mut_seat_outer", "AUTH_WRONG_SEAT"),
        ("mut_swap_seat", "AUTH_WRONG_SEAT"), ("mut_swap_zeroForOne_flipped", "AUTH_WRONG_DIRECTION"),
        ("mut_key_hooks", "AUTH_WRONG_POOL"), ("mut_key_fee", "AUTH_WRONG_POOL"),
        ("mut_key_tickSpacing_neg1", "AUTH_WRONG_POOL"), ("mut_domain_wrong_chain", "AUTH_WRONG_CHAIN"),
        ("mut_domain_wrong_adapter", "AUTH_WRONG_ADAPTER"),
        ("mut_swap_amountSpecified_int256_min", "AUTH_REJECT_BEFORE_NEGATE"),
        ("mut_swap_amountSpecified_positive", "AUTH_NOT_EXACT_INPUT"),
        ("mut_swap_amountSpecified_off_by_one", "AUTH_AMOUNT_MISMATCH"),
        ("mut_swap_logicalKey", "AUTH_LOGICAL_KEY"), ("mut_swap_intentIndex", "AUTH_LOGICAL_KEY"),
        ("mut_swap_payloadCommitment", "AUTH_PAYLOAD_COMMITMENT"), ("mut_swap_minOut", "AUTH_PAYLOAD_COMMITMENT"),
        ("mut_op_deadlineBlock_0", "AUTH_EXPIRED"),
    ];
    for (name, expected) in cases {
        assert_eq!(code(&vector(name), &expectation()), expected, "{name}");
    }
    // A correctly signed authorization for a different expected output is refused against the settled amounts.
    let mut x = expectation();
    x["expectedAmountOut"] = vector("buy_raw")["inputs"]["op"]["expectedAmountOut"].clone();
    assert_eq!(code(&vector("mut_op_expectedAmountOut"), &x), "AUTH_OP_MISMATCH");
    let mut x = expectation();
    x["ordinal"] = json!("1");
    assert_eq!(code(&vector("mut_op_ordinal_2"), &x), "AUTH_OP_MISMATCH");
}

#[test]
fn governed_refuses_altered_expected_output_after_signing() {
    let mut auth = vector("buy_raw");
    auth["inputs"]["op"]["expectedAmountOut"] = json!("10");
    auth["inputs"]["op"]["swap"]["minOut"] = json!("9");
    assert_eq!(code(&auth, &expectation()), "AUTH_WRONG_SIGNER");
}

#[test]
fn governed_refuses_expiry_and_bad_signatures() {
    let auth = vector("buy_raw");
    let deadline: u64 = auth["inputs"]["op"]["deadlineBlock"].as_str().unwrap().parse().unwrap();
    let mut x = expectation();
    x["blockNumber"] = json!((deadline + 1).to_string());
    assert_eq!(code(&auth, &x), "AUTH_EXPIRED");
    // High-s twin of a valid signature: s' = n - s, v flipped.
    let signature = hex::decode(&auth["signature"].as_str().unwrap()[2..]).unwrap();
    let n = hex::decode("fffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141").unwrap();
    let mut s_high = [0u8; 32];
    let mut borrow = 0i16;
    for i in (0..32).rev() {
        let d = n[i] as i16 - signature[32 + i] as i16 - borrow;
        s_high[i] = d.rem_euclid(256) as u8;
        borrow = (d < 0) as i16;
    }
    let mut twin = signature[..32].to_vec();
    twin.extend(s_high);
    twin.push(if signature[64] == 27 { 28 } else { 27 });
    let mut high = auth.clone();
    high["signature"] = json!(format!("0x{}", hex::encode(&twin)));
    assert_eq!(code(&high, &expectation()), "SIGNATURE_HIGH_S");
    let mut malformed = auth.clone();
    malformed["signature"] = json!(format!("0x{}", hex::encode(&signature[..64])));
    assert_eq!(code(&malformed, &expectation()), "SIGNATURE_MALFORMED");
    let mut bad_v = signature.clone();
    bad_v[64] = 29;
    malformed["signature"] = json!(format!("0x{}", hex::encode(&bad_v)));
    assert_eq!(code(&malformed, &expectation()), "SIGNATURE_MALFORMED");
}

#[test]
fn governed_renewal_changes_digest_and_needs_current_epoch() {
    let base = verifier::check_engine_authorization(&vector("buy_raw"), &expectation());
    let renewal = vector("mut_renewal_deadline_and_epoch");
    let mut x = expectation();
    x["activeEpoch"] = renewal["inputs"]["signerEpoch"].clone();
    let renewed = verifier::check_engine_authorization(&renewal, &x);
    assert_eq!(renewed["ok"], true, "{renewed}");
    assert_ne!(base["authorization"]["digest"], renewed["authorization"]["digest"]);
    // The original authorization is not executable once the epoch has rotated.
    assert_eq!(code(&vector("buy_raw"), &x), "AUTH_STALE_EPOCH");
}

#[test]
fn governed_result_hash_rule() {
    assert_eq!(verifier::account_result_hash(&[]), [0u8; 32]);
    let selector = [0x87, 0x5a, 0x5b, 0xe9];
    let expected: [u8; 32] = alloy_primitives::keccak256(selector).0;
    assert_eq!(verifier::account_result_hash(&selector), expected);
}

#[test]
fn governed_outcome_classification() {
    let account = "0x85fdc019ced2e45cf702ecc3ccbdfd01c7d78269";
    let outcome = |status: u64, address: &str| json!([{"status": status, "address": address}]);
    assert_eq!(verifier::classify_account_outcome(Some(true), &outcome(6, account), account, false), "FAILED_SUBMISSION");
    assert_eq!(verifier::classify_account_outcome(Some(true), &outcome(5, account), account, true), "ECONOMIC_SETTLEMENT");
    assert_eq!(verifier::classify_account_outcome(Some(true), &outcome(6, account), account, true), "INCONSISTENT_OUTCOME");
    assert_eq!(verifier::classify_account_outcome(Some(true), &outcome(5, account), account, false), "INCONSISTENT_OUTCOME");
    let other = "0x0000000000000000000000000000000000000001";
    assert_eq!(verifier::classify_account_outcome(Some(true), &outcome(5, other), account, true), "UNKNOWN_OUTCOME");
    assert_eq!(verifier::classify_account_outcome(Some(false), &json!([]), account, false), "REVERTED_SUBMISSION");
    assert_eq!(verifier::classify_account_outcome(None, &json!([]), account, false), "UNKNOWN_OUTCOME");
}
