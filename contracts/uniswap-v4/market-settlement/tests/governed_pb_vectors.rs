use agent_capital_identity::binding::v2::word_u128;
use agent_capital_identity::{keccak256, word_address, word_bool, word_i128, word_u64};
use market_settlement::core::hex32;
use market_settlement::port::governed::{AdapterAbi, MarketMethod, SwapRequest};
use serde_json::Value;

const VECTORS: &[u8] = include_bytes!(
    "../../../../crates/verifier/tests/fixtures/governed/pb-canonical/canonical-authorization-vectors.json"
);
const ABI: &str = include_str!(
    "../../../../evidence/particlecs/canonical-local/canonical-adapter-abi.json"
);
const METHODS: [(&str, MarketMethod); 4] = [
    ("buyRaw", MarketMethod::BuyRaw),
    ("sellRaw", MarketMethod::SellRaw),
    ("buyPart", MarketMethod::BuyPart),
    ("sellPart", MarketMethod::SellPart),
];

fn corpus() -> Value {
    serde_json::from_slice(VECTORS).unwrap()
}

fn fixed<const N: usize>(value: &Value) -> [u8; N] {
    hex::decode(value.as_str().unwrap().strip_prefix("0x").unwrap())
        .unwrap()
        .try_into()
        .unwrap()
}

// The Person B fixture's numeric inputs fit u128/i128. The existing ABI2 test
// exercises the larger uint256 and int256 boundaries.
fn decimal<T: std::str::FromStr>(value: &Value) -> T {
    let text = value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string());
    text.parse().unwrap_or_else(|_| panic!("invalid decimal: {text}"))
}

fn request(auth: &Value, domain: &Value) -> SwapRequest {
    let op = &auth["op"];
    let swap = &op["swap"];
    let key = &swap["key"];
    SwapRequest {
        chain_id: word_u128(decimal(&domain["chainId"])),
        adapter: fixed(&domain["verifyingContract"]),
        attempt_id: fixed(&auth["attemptId"]),
        binding_digest: fixed(&auth["bindingDigest"]),
        account: fixed(&auth["governedAccount"]),
        seat: decimal(&auth["seat"]),
        key: [
            word_address(&fixed(&key["currency0"])),
            word_address(&fixed(&key["currency1"])),
            word_u128(decimal(&key["fee"])),
            word_i128(decimal(&key["tickSpacing"])),
            word_address(&fixed(&key["hooks"])),
        ],
        swap: [
            word_u64(decimal(&swap["turn"])),
            word_u64(decimal(&swap["seat"])),
            word_u64(decimal(&swap["intentIndex"])),
            fixed(&swap["logicalKey"]),
            fixed(&swap["payloadCommitment"]),
            word_bool(swap["zeroForOne"].as_bool().unwrap()),
            word_i128(decimal(&swap["amountSpecified"])),
            word_u128(decimal(&swap["minOut"])),
        ],
        expected: ["expectedPrevQty", "expectedPrevMgc", "expectedAmountIn", "expectedAmountOut"]
            .map(|field| word_u128(decimal(&op[field]))),
        ordinal: decimal(&op["ordinal"]),
    }
}

fn deadline_epoch(auth: &Value) -> (u64, u64) {
    (decimal(&auth["op"]["deadlineBlock"]), decimal(&auth["signerEpoch"]))
}

fn check_hashes(request: &SwapRequest, auth: &Value, expected: &Value, label: &str) {
    let (deadline, epoch) = deadline_epoch(auth);
    for (field, actual) in [
        ("poolKey", request.pool_key_hash()),
        ("operationSwap", request.swap_hash()),
        ("custodianOp", request.custodian_hash(deadline)),
        ("authorization", request.authorization_hash(deadline, epoch)),
        ("domainSeparator", request.domain_separator()),
        ("digest", request.authorization_digest(deadline, epoch)),
        ("requestDigest", request.digest()),
    ] {
        assert_eq!(hex32(&actual), expected[field], "{label}: {field}");
    }
}

#[test]
fn person_b_base_hashes_and_exact_calldata() {
    let suite = corpus();
    let vectors = suite["vectors"].as_array().unwrap();
    assert_eq!(vectors.len(), METHODS.len());
    for ((name, method), row) in METHODS.into_iter().zip(vectors) {
        assert_eq!(row["direction"], name);
        let auth = &row["authorization"];
        let request = request(auth, &suite["domain"]);
        check_hashes(&request, auth, &row["hashes"], name);

        let (deadline, epoch) = deadline_epoch(auth);
        let call = request.adapter_calldata(
            AdapterAbi::CanonicalCandidate, method, deadline, epoch, &fixed(&row["signature"]),
        );
        assert_eq!(format!("0x{}", hex::encode(&call[..4])), row["selector"], "{name}");
        assert_eq!(format!("0x{}", hex::encode(&call)), row["calldata"], "{name}");
        assert_eq!(hex::encode(&call[4..]), row["solidityInput"], "{name}");
    }
}

#[test]
fn person_b_renewal_hashes_keep_request_digest() {
    let suite = corpus();
    let vectors = suite["vectors"].as_array().unwrap();
    assert_eq!(vectors.len(), 4);
    for row in vectors {
        let name = row["direction"].as_str().unwrap();
        let auth = &row["authorization"];
        let renewal = &row["renewal"];
        let renewed_auth = &renewal["authorization"];
        let original = request(auth, &suite["domain"]);
        let renewed = request(renewed_auth, &suite["domain"]);
        check_hashes(&renewed, renewed_auth, &renewal["hashes"], name);
        assert_eq!(original, renewed, "{name}: renewal changed request fields");
        let (deadline, epoch) = deadline_epoch(auth);
        let (new_deadline, new_epoch) = deadline_epoch(renewed_auth);
        assert_eq!((new_deadline, new_epoch), (deadline + 1, epoch + 1), "{name}");
        let original_digest = original.authorization_digest(deadline, epoch);
        assert_eq!(hex32(&original_digest), renewal["renewalOf"], "{name}");
        assert_ne!(renewed.authorization_digest(new_deadline, new_epoch), original_digest, "{name}");
    }
}

#[test]
fn person_b_signed_renewal_reuses_the_stale_requests_r1_digest() {
    let evidence: Value = serde_json::from_str(include_str!(
        "../../../../evidence/particlecs/canonical-local/governance-evidence.json"
    ))
    .unwrap();
    let renewal = &evidence["renewal"];
    let stale = evidence["targetedDenials"].as_array().unwrap().iter()
        .find(|row| row["kind"] == "staleEpoch").unwrap();
    let domain = serde_json::json!({
        "chainId": evidence["chainId"], "verifyingContract": evidence["deployment"]["adapter"]
    });
    let original = request(&stale["authorization"], &domain);
    let renewed = request(&renewal["authorization"], &domain);
    assert_eq!(original, renewed);
    for row in [stale, renewal] {
        let (deadline, epoch) = deadline_epoch(&row["authorization"]);
        assert_eq!(hex32(&renewed.digest()), row["requestDigest"]);
        assert_eq!(hex32(&renewed.authorization_digest(deadline, epoch)), row["authorizationDigest"]);
    }
    assert_eq!(stale["authorizationDigest"], renewal["renewalOf"]);
    assert_ne!(renewal["authorizationDigest"], renewal["renewalOf"]);
}

#[test]
fn person_b_negative_digest_vectors() {
    let suite = corpus();
    let mut counts = [0; 2];
    for row in suite["negativeCases"].as_array().unwrap() {
        if row["digest"].is_null() {
            continue; // Signature and epoch policy are checked by the verifier suite.
        }
        let base = &suite["vectors"][row["baseVector"].as_u64().unwrap() as usize];
        let mut input = base["authorization"].clone();
        let mut domain = suite["domain"].clone();
        let (label, unchanged) = if let Some(path) = row["path"].as_array() {
            counts[0] += 1;
            let keys: Vec<_> = path.iter().map(|component| component.as_str().unwrap()).collect();
            let mut field = &mut input;
            for key in &keys {
                field = field.get_mut(*key).unwrap();
            }
            *field = row["replacement"].clone();
            let unchanged = matches!(keys.as_slice(), ["signerEpoch"] | ["op", "deadlineBlock"]);
            (keys.join("."), unchanged)
        } else {
            counts[1] += 1;
            let (key, field) = if row.get("chainId").is_some() {
                ("chainId", "chainId")
            } else {
                ("adapter", "verifyingContract")
            };
            domain[field] = row[key].clone();
            (key.to_owned(), true)
        };
        let (deadline, epoch) = deadline_epoch(&input);
        let mutated = request(&input, &domain);
        let digest = hex32(&mutated.authorization_digest(deadline, epoch));
        assert_eq!(digest, row["digest"], "{label}");
        assert_ne!(digest, base["hashes"]["digest"], "{label}");
        let expected_request = row.get("requestDigest").unwrap_or(&base["hashes"]["requestDigest"]);
        assert_eq!(hex32(&mutated.digest()), *expected_request, "{label}: request digest");
        assert_eq!(expected_request == &base["hashes"]["requestDigest"], unchanged, "{label}");
    }
    assert_eq!(counts, [24, 2]);
}

fn abi_type(input: &Value) -> String {
    let kind = input["type"].as_str().unwrap();
    match kind.strip_prefix("tuple") {
        Some(suffix) => format!("({}){suffix}", abi_types(&input["components"])),
        None => kind.to_owned(),
    }
}

fn abi_types(inputs: &Value) -> String {
    inputs.as_array().unwrap().iter().map(abi_type).collect::<Vec<_>>().join(",")
}

#[test]
fn person_b_abi_swap_selectors_and_event_topics() {
    let exported: Value = serde_json::from_str(ABI).unwrap();
    let abi = exported["abi"].as_array().unwrap();
    assert_eq!(exported["selectors"].as_object().unwrap().len(), METHODS.len());
    for (name, method) in METHODS {
        let entry = abi.iter().find(|e| e["type"] == "function" && e["name"] == name).unwrap();
        let signature = format!("{name}({})", abi_types(&entry["inputs"]));
        let hash = keccak256(signature.as_bytes());
        assert_eq!(&hash[..4], &method.selector(AdapterAbi::CanonicalCandidate), "{signature}");
        assert_eq!(format!("0x{}", hex::encode(&hash[..4])), exported["selectors"][name], "{signature}");
    }
    let mut events = 0;
    for event in abi.iter().filter(|entry| entry["type"] == "event") {
        let name = event["name"].as_str().unwrap();
        let signature = format!("{name}({})", abi_types(&event["inputs"]));
        assert_eq!(hex32(&keccak256(signature.as_bytes())), exported["eventTopics"][name], "{signature}");
        events += 1;
    }
    assert_eq!(events, 5);
    for (name, signature) in [
        ("TransactionEvent", "TransactionEvent(uint256,bytes4,uint8,address,address,bytes32,bytes32)"),
        ("TxExecutionResult", "TxExecutionResult(uint256,bytes)"),
    ] {
        assert_eq!(hex32(&keccak256(signature.as_bytes())), exported["accountEventTopics"][name]);
    }
}
