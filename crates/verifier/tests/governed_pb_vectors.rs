use serde_json::{json, Value};
use verifier::check_engine_authorization;

// Compile the verifier's actual private hash, calldata and recovery routines
// into this test crate. The public policy entry point is used for verdicts.
#[allow(dead_code)]
#[path = "../src/market/governed_eip712.rs"]
mod eip712;
#[allow(dead_code)]
#[path = "../src/market/identity.rs"]
mod identity;

use eip712::{Authorization, recover};
use identity::{hex_word, parse_address};

fn corpus() -> Value {
    serde_json::from_str(include_str!(
        "fixtures/governed/pb-canonical/canonical-authorization-vectors.json"
    ))
    .unwrap()
}

fn history() -> Value {
    serde_json::from_str(include_str!(
        "../../../evidence/particlecs/canonical-local/governance-evidence.json"
    ))
    .unwrap()
}

fn string(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn bytes(value: &Value) -> Vec<u8> {
    hex::decode(string(value).strip_prefix("0x").unwrap()).unwrap()
}

fn with_domain(authorization: &Value, domain: &Value) -> Value {
    let mut inputs = authorization.clone();
    assert!(inputs.as_object_mut().unwrap().insert("domain".into(), domain.clone()).is_none());
    inputs
}

fn envelope(method: &Value, inputs: &Value, signature: &Value) -> Value {
    json!({"functionName": method, "inputs": inputs, "signature": signature})
}

fn expectation(inputs: &Value, signer: &Value, active: &Value, revoked: Value) -> Value {
    json!({
        "chainId": inputs["domain"]["chainId"], "adapter": inputs["domain"]["verifyingContract"],
        "attemptId": inputs["attemptId"], "bindingDigest": inputs["bindingDigest"],
        "governedAccount": inputs["governedAccount"], "seat": inputs["seat"],
        "signer": signer, "activeEpoch": active, "revokedEpochs": revoked
    })
}

fn expect_verdict(envelope: &Value, expectation: &Value, code: Option<&str>) -> Value {
    let verdict = check_engine_authorization(envelope, expectation);
    assert_eq!(verdict["ok"], code.is_none(), "{verdict}");
    assert_eq!(verdict["code"].as_str(), code, "{verdict}");
    verdict
}

fn assert_hashes(auth: &Authorization, expected: &Value, label: &str) {
    let hashes = auth.hashes();
    for (field, actual) in [
        ("poolKey", hashes.pool_key), ("operationSwap", hashes.operation_swap),
        ("custodianOp", hashes.custodian_op), ("authorization", hashes.authorization),
        ("domainSeparator", hashes.domain_separator), ("digest", hashes.digest),
    ] {
        assert_eq!(hex_word(&actual), expected[field], "{label}: {field}");
    }
}

#[test]
fn person_b_type_preimages_and_typehashes() {
    let suite = corpus();
    let [pool, swap, op, authorization] = eip712::encode_types();
    let request = format!(
        "EngineSwapRequestV1(bytes32 attemptId,bytes32 bindingDigest,address governedAccount,uint8 seat,OperationSwap swap,uint256 expectedPrevQty,uint256 expectedPrevMgc,uint256 expectedAmountIn,uint256 expectedAmountOut,uint64 ordinal){swap}"
    );
    let types = [
        ("PoolKey", pool), ("OperationSwap", swap), ("CustodianOp", op),
        ("EngineSwapAuthorizationV1", authorization), ("EngineSwapRequestV1", request),
        ("EIP712Domain", eip712::DOMAIN_TYPE.to_owned()),
    ];
    assert_eq!(suite["typehashes"].as_object().unwrap().len(), types.len());
    assert_eq!(suite["preimages"].as_object().unwrap().len(), types.len());
    assert_eq!(suite["domain"]["name"], eip712::DOMAIN_NAME);
    assert_eq!(suite["domain"]["version"], eip712::DOMAIN_VERSION);
    for (name, preimage) in types {
        assert_eq!(preimage, suite["preimages"][name], "{name}");
        assert_eq!(hex_word(&identity::typehash(&preimage)), suite["typehashes"][name], "{name}");
    }
}

#[test]
fn person_b_base_authorizations_match_bytes_and_recover() {
    let suite = corpus();
    let history = history();
    let deployment = &history["deployment"];
    let binding = &deployment["binding"];
    let rows = suite["vectors"].as_array().unwrap();
    assert_eq!(rows.len(), eip712::METHODS.len());
    assert_eq!(suite["adapter"], deployment["adapter"]);
    assert_eq!(suite["chainId"], history["chainId"]);
    for (name, row) in eip712::METHODS.into_iter().zip(rows) {
        assert_eq!(row["direction"], name);
        let inputs = with_domain(&row["authorization"], &suite["domain"]);
        let auth = Authorization::parse(&inputs).unwrap();
        assert_hashes(&auth, &row["hashes"], name);
        let call = auth.adapter_input(name, &bytes(&row["signature"]));
        assert_eq!(call, bytes(&row["calldata"]), "{name}: calldata");
        assert_eq!(&call[..4], bytes(&row["selector"]), "{name}: selector");
        assert_eq!(&call[4..], hex::decode(string(&row["solidityInput"])).unwrap(), "{name}: args");

        let seat = usize::from(auth.seat);
        let mut expected = expectation(&inputs, &suite["signer"], &suite["epoch"], json!([]));
        for field in ["gc", "raw", "part", "hook", "matchDomain", "scenarioId"] {
            expected[field] = binding[field].clone();
        }
        expected["attemptId"] = deployment["attemptId"].clone();
        expected["bindingDigest"] = deployment["bindingDigest"].clone();
        expected["governedAccount"] = history["setup"][seat]["account"].clone();
        expected["seatCustody"] = deployment["seats"][seat].clone();
        expected["blockNumber"] = inputs["op"]["deadlineBlock"].clone();
        let result = expect_verdict(&envelope(&row["direction"], &inputs, &row["signature"]), &expected, None);
        assert_eq!(result["authorization"]["digest"], row["hashes"]["digest"], "{name}");
        assert_eq!(
            parse_address(string(&result["authorization"]["recoveredSigner"])),
            parse_address(string(&row["recoveredSigner"])),
            "{name}"
        );
    }
}

#[test]
fn person_b_unsigned_renewals_recompute() {
    let suite = corpus();
    let rows = suite["vectors"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    for row in rows {
        let renewal = &row["renewal"];
        let input = with_domain(&renewal["authorization"], &suite["domain"]);
        let renewed = Authorization::parse(&input).unwrap();
        assert_hashes(&renewed, &renewal["hashes"], string(&row["direction"]));
        assert_eq!(renewal["renewalOf"], row["hashes"]["digest"]);
        assert_ne!(hex_word(&renewed.hashes().digest), renewal["renewalOf"]);
    }
}

#[test]
fn person_b_negative_cases_refuse_or_preserve_the_documented_identity() {
    let suite = corpus();
    let cases = suite["negativeCases"].as_array().unwrap();
    let mut counts = [0; 5];
    for case in cases {
        let kind = string(&case["expected"]);
        let Some(index) = case["baseVector"].as_u64() else {
            match string(&case["inputs"]) {
                "Previous or future epoch, revoked current epoch" => {
                    assert_eq!(kind, "rejected by canonical adapter even with a signature on those inputs");
                    check_signed_epoch_history();
                    counts[3] += 1;
                }
                "Change deadline or epoch only" => {
                    // Both isolated mutations are checked below. The R1 digest
                    // itself is recomputed by the market-settlement test.
                    assert_eq!(kind, "same request digest, different authorization digest");
                    counts[4] += 1;
                }
                other => panic!("unhandled negative case: {other}"),
            }
            continue;
        };
        let row = &suite["vectors"][index as usize];
        let base_inputs = with_domain(&row["authorization"], &suite["domain"]);
        let mut inputs = base_inputs.clone();
        let expected = expectation(&base_inputs, &suite["signer"], &suite["epoch"], json!([]));
        let base_digest = &row["hashes"]["digest"];
        let allowed_signer = parse_address(string(&suite["signer"])).unwrap();
        let (code, signature) = match kind {
            "Original signature does not authenticate mutated input" => {
                let path = case["path"].as_array().unwrap();
                let keys: Vec<_> = path.iter().map(string).collect();
                let mut field = &mut inputs;
                for key in &keys {
                    field = field.get_mut(*key).unwrap();
                }
                *field = case["replacement"].clone();
                let unchanged = matches!(keys.as_slice(), ["signerEpoch"] | ["op", "deadlineBlock"]);
                assert_eq!(case["requestDigest"] == row["hashes"]["requestDigest"], unchanged, "{keys:?}");
                counts[0] += 1;
                let code = match keys.as_slice() {
                    ["attemptId"] => "AUTH_WRONG_ATTEMPT",
                    ["bindingDigest"] => "AUTH_WRONG_BINDING",
                    ["governedAccount"] => "AUTH_UNASSOCIATED_ACCOUNT",
                    ["seat"] | ["op", "swap", "seat"] => "AUTH_WRONG_SEAT",
                    ["signerEpoch"] => "AUTH_WRONG_EPOCH",
                    ["op", "swap", "amountSpecified"] | ["op", "expectedAmountIn"] => "AUTH_AMOUNT_MISMATCH",
                    _ => "AUTH_WRONG_SIGNER",
                };
                (code, &row["signature"])
            }
            "wrong domain" => {
                counts[1] += 1;
                let code = if case.get("chainId").is_some() {
                    inputs["domain"]["chainId"] = case["chainId"].clone();
                    "AUTH_WRONG_CHAIN"
                } else {
                    inputs["domain"]["verifyingContract"] = case["adapter"].clone();
                    "AUTH_WRONG_ADAPTER"
                };
                (code, &row["signature"])
            }
            "high-s rejected" | "malformed signature rejected" | "legacy EIP-191 rejected" => {
                counts[2] += 1;
                let code = match kind {
                    "high-s rejected" => "SIGNATURE_HIGH_S",
                    "malformed signature rejected" => "SIGNATURE_MALFORMED",
                    _ => "AUTH_WRONG_SIGNER",
                };
                (code, &case["signature"])
            }
            other => panic!("unhandled negative case: {other}"),
        };
        let digest = Authorization::parse(&inputs).unwrap().hashes().digest;
        let actual_digest = hex_word(&digest);
        if let Some(mutated) = case.get("digest") {
            assert_eq!(actual_digest, *mutated, "{case}");
            assert_ne!(actual_digest, *base_digest, "{case}");
        } else {
            assert_eq!(actual_digest, *base_digest, "{case}");
        }
        let recovery = recover(&digest, &bytes(signature));
        match code {
            "SIGNATURE_HIGH_S" | "SIGNATURE_MALFORMED" => assert_eq!(recovery, Err(code), "{case}"),
            _ => assert_ne!(recovery, Ok(allowed_signer), "{case}"),
        }
        let result = expect_verdict(&envelope(&row["direction"], &inputs, signature), &expected, Some(code));
        assert_eq!(result["authorization"]["digest"], actual_digest, "{case}");
    }
    assert_eq!(counts, [24, 2, 3, 1, 1]);
}

fn check_signed_epoch_history() {
    let evidence = history();
    let domain = json!({
        "chainId": evidence["chainId"], "verifyingContract": evidence["deployment"]["adapter"]
    });
    let [rotation, revocation] = evidence["signerHistory"].as_array().unwrap().as_slice() else {
        panic!("expected one rotation and one revocation");
    };
    assert_eq!(rotation["kind"], "rotateSigner");
    assert_eq!(revocation["kind"], "revokeEpoch");
    assert_eq!(rotation["governance"], revocation["governance"]);
    assert_eq!(rotation["events"].as_array().unwrap().len(), 1);
    assert_eq!(revocation["events"].as_array().unwrap().len(), 1);
    let rotate = &rotation["events"][0];
    let revoke = &revocation["events"][0];
    assert_eq!(rotate["eventName"], "SignerRotated");
    assert_eq!(revoke["eventName"], "EpochRevoked");
    assert_eq!(rotate["args"]["activationBlock"], rotation["blockNumber"]);
    assert_eq!(revoke["args"]["revocationBlock"], revocation["blockNumber"]);
    let rotation = &rotate["args"];
    let revocation = &revoke["args"];
    let epoch = &rotation["epoch"];
    let old = &rotation["oldSigner"];
    let new = &rotation["newSigner"];
    assert_ne!(parse_address(string(old)), parse_address(string(new)));
    assert_eq!(revocation["epoch"], *epoch);
    let activated: u64 = string(&rotation["activationBlock"]).parse().unwrap();
    let revoked: u64 = string(&revocation["revocationBlock"]).parse().unwrap();
    let next_epoch: u64 = string(epoch).parse().unwrap();
    assert_eq!(next_epoch, 2);
    assert!(activated < revoked);

    let denials = evidence["targetedDenials"].as_array().unwrap();
    let denial = |kind| denials.iter().find(|row| row["kind"] == kind).unwrap();
    for (kind, signer, active, revoked_epochs, code) in [
        ("futureEpoch", old, json!(next_epoch - 1), json!([]), "AUTH_WRONG_EPOCH"),
        ("staleEpoch", old, epoch.clone(), json!([]), "AUTH_STALE_EPOCH"),
        ("revokedEpoch", new, epoch.clone(), json!([epoch]), "AUTH_REVOKED_EPOCH"),
    ] {
        let row = denial(kind);
        let block: u64 = string(&row["blockNumber"]).parse().unwrap();
        match kind {
            "futureEpoch" => assert!(block < activated),
            "staleEpoch" => assert!((activated..revoked).contains(&block)),
            _ => assert!(block >= revoked),
        }
        let inputs = with_domain(&row["authorization"], &domain);
        let digest = Authorization::parse(&inputs).unwrap().hashes().digest;
        assert_eq!(hex_word(&digest), row["authorizationDigest"], "{kind}");
        // These denials carry real signatures on their supplied epoch and input.
        let signer_address = parse_address(string(signer)).unwrap();
        assert_eq!(recover(&digest, &bytes(&row["engineSignature"])), Ok(signer_address), "{kind}");
        assert_eq!(parse_address(string(&row["engineSigner"])), Some(signer_address), "{kind}");
        assert_eq!(row["expectedRevert"], "InvalidSignerEpoch()");
        assert_eq!(bytes(&row["failureSelector"]), eip712::selector("InvalidSignerEpoch()"));
        let mut expected = expectation(&inputs, signer, &active, revoked_epochs);
        expected["blockNumber"] = row["blockNumber"].clone();
        let result = expect_verdict(&envelope(&json!("buyRaw"), &inputs, &row["engineSignature"]), &expected, Some(code));
        assert_eq!(result["authorization"]["digest"], row["authorizationDigest"], "{kind}");
    }

    let renewal = &evidence["renewal"];
    let stale = denial("staleEpoch");
    let event = renewal["settlementEvents"].as_array().unwrap().iter()
        .find(|event| event["eventName"] == "GovernedOperation").unwrap();
    assert_eq!(event["args"]["direction"], 0);
    assert_eq!(event["args"]["signerEpoch"], *epoch);
    assert_eq!(event["args"]["authorizationDigest"], renewal["authorizationDigest"]);
    assert_eq!(renewal["renewalOf"], stale["authorizationDigest"]);
    assert_eq!(renewal["requestDigest"], stale["requestDigest"]);
    let inputs = with_domain(&renewal["authorization"], &domain);
    let expected = expectation(&inputs, new, epoch, json!([]));
    let result = expect_verdict(&envelope(&json!("buyRaw"), &inputs, &renewal["engineSignature"]), &expected, None);
    assert_eq!(result["authorization"]["digest"], renewal["authorizationDigest"]);
    assert_ne!(result["authorization"]["digest"], renewal["renewalOf"]);
}
