use std::path::PathBuf;
use std::process::Command;

use agent_capital_identity::{word_address, word_bool, word_u64};
use market_settlement::core::{hex32, Word};
use market_settlement::port::governed::{AdapterAbi, MarketMethod, SwapRequest};
use serde_json::Value;

fn bytes<const N: usize>(text: &str) -> [u8; N] {
    hex::decode(text.strip_prefix("0x").unwrap()).unwrap().try_into().unwrap()
}

fn text(value: &Value) -> String {
    value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string())
}

fn dec(value: &Value) -> Word {
    let literal = text(value);
    let (negative, magnitude) = literal.strip_prefix('-').map_or((false, literal.as_str()), |m| (true, m));
    let mut word = [0; 32];
    for digit in magnitude.bytes() {
        assert!(digit.is_ascii_digit());
        let mut carry = u16::from(digit - b'0');
        for byte in word.iter_mut().rev() {
            let accumulated = u16::from(*byte) * 10 + carry;
            *byte = accumulated as u8;
            carry = accumulated >> 8;
        }
        assert_eq!(carry, 0);
    }
    if negative {
        let mut carry = 1;
        for byte in word.iter_mut().rev() {
            let (value, overflow) = (!*byte).overflowing_add(carry);
            *byte = value;
            carry = u8::from(overflow);
        }
    }
    word
}

fn word(value: &Value) -> Word { bytes(&text(value)) }
fn number(value: &Value) -> u64 { text(value).parse().unwrap() }

fn request(input: &Value, chain: &Value, adapter: &Value, account: &Value, seat: &Value) -> SwapRequest {
    let op = &input["op"];
    let swap = &op["swap"];
    let key = &swap["key"];
    SwapRequest {
        chain_id: dec(chain),
        adapter: bytes(&text(adapter)),
        attempt_id: word(&input["attemptId"]),
        binding_digest: word(&input["bindingDigest"]),
        account: bytes(&text(account)),
        seat: number(seat).try_into().unwrap(),
        key: [
            word_address(&bytes(&text(&key["currency0"]))), word_address(&bytes(&text(&key["currency1"]))),
            dec(&key["fee"]), dec(&key["tickSpacing"]), word_address(&bytes(&text(&key["hooks"]))),
        ],
        swap: [
            dec(&swap["turn"]), dec(&swap["seat"]), dec(&swap["intentIndex"]), word(&swap["logicalKey"]),
            word(&swap["payloadCommitment"]), word_bool(swap["zeroForOne"].as_bool().unwrap()),
            dec(&swap["amountSpecified"]), dec(&swap["minOut"]),
        ],
        expected: [dec(&op["expectedPrevQty"]), dec(&op["expectedPrevMgc"]), dec(&op["expectedAmountIn"]), dec(&op["expectedAmountOut"])],
        ordinal: number(&op["ordinal"]),
    }
}

const METHODS: [MarketMethod; 4] = [MarketMethod::BuyRaw, MarketMethod::SellRaw, MarketMethod::BuyPart, MarketMethod::SellPart];

#[test]
fn observed_legacy_eip191_vectors_and_distinct_abi_argument_positions_match() {
    let suite: Value = serde_json::from_str(include_str!("../../../../evidence/particlecs/sprint-six/provisional-eip191-vectors.json")).unwrap();
    let vectors = suite["vectors"].as_array().unwrap();
    assert_eq!(vectors.len(), 4);
    let legacy = ["90bf7ee4", "e209c36e", "9579b8a8", "fe175c0e",];
    let candidate = ["749d5dce", "7fd54083", "79afa135", "80348b79"];
    for row in vectors {
        let index = row["direction"].as_u64().unwrap() as usize;
        let method = METHODS[index];
        let request = request(row, &row["chainId"], &row["adapter"], &row["account"], &row["op"]["swap"]["seat"]);
        let deadline = number(&row["op"]["deadlineBlock"]);
        let signature = bytes(&text(&row["signature"]));
        assert_eq!(hex32(&request.legacy_digest(method, deadline)), row["digest"]);
        let fixture = request.adapter_calldata(AdapterAbi::LegacyFixture, method, deadline, 7, &signature);
        let typed = request.adapter_calldata(AdapterAbi::CanonicalCandidate, method, deadline, 7, &signature);
        assert_eq!(hex::encode(&fixture[..4]), legacy[index]);
        assert_eq!(hex::encode(&typed[..4]), candidate[index]);
        let at = |index: usize| 4 + index * 32;
        assert_eq!(fixture[at(2)..at(21)], typed[at(3)..at(22)]);
        assert_eq!(fixture[at(21)..at(22)], word_u64(deadline));
        assert_eq!(typed[at(2)..at(3)], word_u64(7));
        assert_eq!(typed[at(22)..at(23)], word_u64(23 * 32));
        assert_eq!(fixture[at(23)..], typed[at(23)..]);
    }
}

#[test]
fn canonical_base_digest_matches_abi2_reference() {
    let base: Value = serde_json::from_str(r#"{
      "domain":{"chainId":"31337","verifyingContract":"0x00000000000000000000000000000000000ada97"},
      "attemptId":"0x1582dcb9ca1c8e9aa25d8a6e6b8c0577b6688a4af1ceee025bd47fcc99f196e4",
      "bindingDigest":"0x5b53155f36c3e532cd41f296ccf2c356ce3f44093a70ae4c2434c8712a5695a0",
      "governedAccount":"0x00000000000000000000000000000000000acc04","seat":"4",
      "op":{"swap":{"key":{"currency0":"0xd52814812ffed771fa985e5471eab3332a2d2e6a",
          "currency1":"0xf0ef3eaae4cf134913891b87cb0c8db54adbfa52",
          "fee":"0","tickSpacing":"1","hooks":"0x65efeedc49f0a001c64d981f2010cdef91deaa88"},
        "turn":"1","seat":"4","intentIndex":"0",
        "logicalKey":"0xe75ed6e81164591a16d366b3ee5fa9d1f60d12993e5df129eb571591ae6240f3",
        "payloadCommitment":"0x8f76fd447ab3fab44e88c4281453e208ab1a4963459553b752507a2ebf9a7df9",
        "zeroForOne":true,"amountSpecified":"-100000","minOut":"9"},
      "expectedPrevQty":"4000","expectedPrevMgc":"40000000","expectedAmountIn":"100000",
      "expectedAmountOut":"9","deadlineBlock":"120","ordinal":"1"}
    }"#).unwrap();
    let request = canonical_request(&base);
    assert_eq!(hex32(&request.authorization_digest(120, 1)),
        "0x12ec50bc9cceace08fe6eed7c77df2fed35dfd56924fe4261ca3799601ae5fc9");
    assert_ne!(request.authorization_digest(121, 2), request.authorization_digest(120, 1));
}

fn canonical_request(input: &Value) -> SwapRequest {
    request(input, &input["domain"]["chainId"], &input["domain"]["verifyingContract"], &input["governedAccount"], &input["seat"])
}

#[test]
#[ignore = "requires the owner-supplied ABI2 vector file and local Cast executable"]
fn canonical_abi2_hashes_and_signatures_agree_for_full_corpus() {
    let vector_path = PathBuf::from(std::env::var_os("WORKER_H_ABI2_VECTORS").expect("ABI2 vectors path"));
    let cast = PathBuf::from(std::env::var_os("WORKER_H_CAST").expect("Cast executable"));
    let suite: Value = serde_json::from_slice(&std::fs::read(vector_path).unwrap()).unwrap();
    let vectors = suite["vectors"].as_array().unwrap();
    assert_eq!(vectors.len(), 42);
    let key = suite["testSigner"]["privateKey"].as_str().unwrap();
    assert!(text(&suite["testSigner"]["label"]).contains("public Anvil dev key"));
    for row in vectors {
        let input = &row["inputs"];
        let request = canonical_request(input);
        let expected = &row["expected"];
        let deadline = number(&input["op"]["deadlineBlock"]);
        let epoch = number(&input["signerEpoch"]);
        let digest = hex32(&request.authorization_digest(deadline, epoch));
        for (field, calculated) in [
            ("poolKeyHash", request.pool_key_hash()),
            ("operationSwapHash", request.swap_hash()),
            ("custodianOpHash", request.custodian_hash(deadline)),
            ("authorizationStructHash", request.authorization_hash(deadline, epoch)),
            ("domainSeparator", request.domain_separator()),
        ] {
            assert_eq!(hex32(&calculated), expected[field], "{} {field}", row["name"]);
        }
        assert_eq!(digest, expected["digest"], "{}", row["name"]);
        // Only the corpus's public Anvil fixture key is used here.
        let signed = Command::new(&cast).args(["wallet", "sign", "--no-hash", &digest, "--private-key", key]).output().unwrap();
        assert!(signed.status.success(), "{}", row["name"]);
        let signature = std::str::from_utf8(&signed.stdout).unwrap().trim();
        assert_eq!(signature, expected["signature"], "{}", row["name"]);
        let signer = expected["recoveredSigner"].as_str().unwrap();
        let verified = Command::new(&cast).args(["wallet", "verify", "--no-hash", "--address", signer, &digest, signature])
            .output().unwrap();
        assert!(verified.status.success(), "{}", row["name"]);
    }
    let base = canonical_request(&vectors[0]["inputs"]);
    let renewal = vectors.iter().find(|row| text(&row["name"]).contains("renewal_deadline_and_epoch")).unwrap();
    assert_eq!(canonical_request(&renewal["inputs"]).digest(), base.digest());
}

