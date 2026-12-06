use std::io::{self, Read};
use std::path::Path;

use serde_json::json;

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !args.is_empty() {
        let invalid = |reason: &str| json!({"ok": false, "error": {"code": "INVALID_REQUEST", "reason": reason}});
        let port_number = |port: &std::ffi::OsStr| port.to_str().and_then(|p| p.parse::<u16>().ok()).filter(|p| *p != 0);
        let response = match args.as_slice() {
            [flag, root, ..] if flag == "--verify-offline-directory"
                && std::fs::read(Path::new(root).join("bundle.json")).is_ok_and(|bytes| {
                    let mut files = verifier::EvidenceFiles::new();
                    files.insert("bundle.json".to_owned(), bytes);
                    verifier::is_contract_bundle(&files)
                }) => json!({"ok": false, "error": {"code": verifier::CONTRACT_EVIDENCE_REQUIRES_CONTRACT_VERIFIER,
                    "reason": "Contract-backed evidence requires --verify-contract-match"}}),
            [flag, root, plan, inventory] if flag == "--verify-offline-directory" => {
                let report = verifier::verify_offline_directory(
                    Path::new(root), plan.to_str().unwrap_or_default(), inventory.to_str().unwrap_or_default(),
                );
                json!({"ok": true, "output": report})
            }
            [flag, port, bundle, expectation, out] if flag == "--capture-contract-chain" => {
                match port.to_str().and_then(|port| port.parse::<u16>().ok()) {
                    Some(port) => verifier::capture_contract_chain(port, Path::new(bundle), Path::new(expectation),
                        Path::new(out)),
                    None => json!({"ok": false, "error": {"code": "INVALID_REQUEST", "reason": "Invalid RPC port"}}),
                }
            }
            [flag, bundle, capture, expectation] if flag == "--verify-contract-match" =>
                verifier::verify_contract_directory(Path::new(bundle), Path::new(capture), Path::new(expectation)),
            [flag, bundle, capture, expectation, pin] if flag == "--verify-contract-match" =>
                verifier::verify_authorized_contract_directory(Path::new(bundle), Path::new(capture),
                    Path::new(expectation), pin.to_str()),
            [flag, root, capture, anchor_pin, capture_pin] if flag == "--verify-governance-evidence" =>
                verifier::verify_captured_governance_directory(Path::new(root), Path::new(capture),
                    anchor_pin.to_str().unwrap_or_default(), capture_pin.to_str().unwrap_or_default()),
            [flag, root] if flag == "--verify-governance-evidence" =>
                verifier::verify_governance_directory(Path::new(root)),
            [flag, vectors] if flag == "--verify-engine-authorization-vectors" => match std::fs::read(vectors) {
                Ok(bytes) => match serde_json::from_slice(&bytes) {
                    Ok(value) => json!({"ok": true, "output": verifier::verify_engine_authorization_vectors(&value)}),
                    Err(_) => invalid("vectors file is not JSON"),
                },
                Err(_) => invalid("vectors file unreadable"),
            },
            [flag, bundle, capture, expectation] if flag == "--project-viewer-report" =>
                verifier::project_viewer_directory(Path::new(bundle), Path::new(capture), Path::new(expectation)),
            [flag, bundle, capture, expectation, pin] if flag == "--project-viewer-report" =>
                verifier::project_authorized_viewer_directory(Path::new(bundle), Path::new(capture),
                    Path::new(expectation), pin.to_str()),
            [flag, manifest, ruleset, chain, signer, out] if flag == "--issue-expectation-stage1" =>
                match chain.to_str().and_then(|chain| chain.parse::<u64>().ok()) {
                    Some(chain) => verifier::issue_signed_stage1(Path::new(manifest), Path::new(ruleset),
                        chain, signer.to_str().unwrap_or_default(), Path::new(out)),
                    None => invalid("Invalid chain id"),
                },
            [flag, _, _, _, _] if flag == "--issue-expectation-stage1" =>
                json!({"ok": false, "error": {"code": "ANCHOR_SIGNER_PIN", "reason":
                    "Expected --issue-expectation-stage1 <manifest> <ruleset> <chainId> <ackSigner> <out>"}}),
            [flag, stage1, port, authority, out] if flag == "--issue-expectation-stage2" =>
                match port.to_str().and_then(|port| port.parse::<u16>().ok()) {
                    Some(port) => verifier::issue_expectation_stage2(Path::new(stage1), port,
                        authority.to_str().unwrap_or_default(), Path::new(out)),
                    None => json!({"ok": false, "error": {"code": "INVALID_REQUEST", "reason": "Invalid RPC port"}}),
                },
            [flag, stage2, bundle, out] if flag == "--seal-expectation" =>
                verifier::seal_expectation(Path::new(stage2), Path::new(bundle), Path::new(out)),
            [flag, one, two, ack, pin, port, bundle, out] if flag == "--seal-expectation" =>
                match port_number(port) {
                    Some(port) => verifier::seal_signed_expectation(Path::new(one), Path::new(two), Path::new(ack),
                        pin.to_str().unwrap_or_default(), port, Path::new(bundle), Path::new(out)),
                    None => invalid("Invalid RPC port"),
                },
            [anchor, action, one, two, pin, port, match_exe, policy, keystore, password, out]
                if anchor == "anchor" && action == "ack-issue" => match port_number(port) {
                    Some(port) => verifier::issue_ack(Path::new(one), Path::new(two), pin.to_str().unwrap_or_default(),
                        port, Path::new(match_exe), Path::new(policy), Path::new(keystore), Path::new(password), Path::new(out)),
                    None => invalid("Invalid RPC port"),
                },
            [anchor, action, one, two, ack, pin] if anchor == "anchor" && action == "ack-verify" =>
                verifier::verify_ack(Path::new(one), Path::new(two), Path::new(ack), pin.to_str().unwrap_or_default()),
            _ => json!({"ok": false, "error": {"code": "INVALID_REQUEST",
                "reason": "Expected --verify-offline-directory <directory> <planSha256> <inventorySha256>"}}),
        };
        println!("{response}");
        let flag = args[0].to_str().unwrap_or_default();
        let anchor_command = matches!(flag, "anchor" | "--issue-expectation-stage1" | "--issue-expectation-stage2" | "--seal-expectation");
        if (anchor_command && response["ok"] != true)
            || (flag == "--verify-contract-match" && args.len() == 5 && response["output"]["overall"] != "CONTRACT_BACKED_VERIFIED")
            || (flag == "--verify-governance-evidence" && (response["ok"] != true || response["output"]["overall"] == "REFUSED"))
            || (flag == "--verify-engine-authorization-vectors" && response["output"]["ok"] != true) {
            std::process::exit(1);
        }
        return;
    }
    let mut request = Vec::new();
    let response = match io::stdin().read_to_end(&mut request) {
        Ok(_) => verifier::dispatch(&request),
        Err(error) => json!({"ok": false, "error": {"code": "IO", "reason": error.to_string()}}),
    };
    println!("{response}");
}
