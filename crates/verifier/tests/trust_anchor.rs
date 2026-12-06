//! Exercise issuance and verification against captured RPC responses. No EVM or Agents run.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, atomic::{AtomicBool, AtomicU64, Ordering}};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use verifier::EvidenceFiles;

const SIGNER: &str = "0x7e5f4552091a69125d5dfcb7b8c2659029395bdf";
const ADMISSION: u64 = 27;
const VERIFIER: &str = env!("CARGO_BIN_EXE_verifier");

fn canonical(value: &Value) -> Vec<u8> {
    canonical_codec::canonicalize_json(value.to_string().as_bytes()).unwrap()
}

fn sha(bytes: &[u8]) -> String {
    hex::encode(canonical_codec::sha256_raw(bytes))
}

fn decode(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap()
}

fn cast() -> PathBuf {
    std::env::var_os("UTOPIA_ANCHOR_CAST").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("cast"))
}

fn invoke_cli(args: &[&Path]) -> (Option<i32>, Value) {
    let output = Command::new(VERIFIER).args(args).output().unwrap();
    let value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("invalid verifier response ({e}): {}", String::from_utf8_lossy(&output.stderr)));
    (output.status.code(), value)
}

fn cli(args: &[&Path], code: i32) -> Value {
    let (status, value) = invoke_cli(args);
    assert_eq!(status, Some(code), "{value}");
    value
}

fn serve(mut stream: TcpStream, response: impl FnOnce(Value) -> Value) {
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut reader = BufReader::new(&stream);
    let mut len = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            len = value.trim().parse().unwrap();
        }
        if line == "\r\n" || line.is_empty() { break }
    }
    let mut body = vec![0; len];
    reader.read_exact(&mut body).unwrap();
    let reply = response(decode(&body)).to_string();
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).unwrap();
}

struct RpcFixture {
    port: u16,
    head: Arc<AtomicU64>,
    settled_at_admission: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl RpcFixture {
    fn new(capture: Value, expected: &Value, deployment: &Value) -> Self {
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = socket.local_addr().unwrap().port();
        socket.set_nonblocking(true).unwrap();
        let head = Arc::new(AtomicU64::new(ADMISSION));
        let settled_at_admission = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let (current_head, settled, stopped) = (head.clone(), settled_at_admission.clone(), stop.clone());
        let tx = deployment["admissionTransaction"].as_str().unwrap().to_owned();
        let authority = expected["authority"].clone();
        let block = &capture["blocks"][ADMISSION as usize];
        let raw_log = capture["receipts"][&tx]["logs"].as_array().unwrap().iter()
            .find(|log| log["address"] == authority).unwrap();
        let mut log = raw_log.clone();
        log["transactionHash"] = json!(tx);
        log["blockNumber"] = json!(format!("0x{ADMISSION:x}"));
        log["blockHash"] = block["hash"].clone();
        let receipt = json!({"transactionHash": tx, "to": authority, "status": "0x1",
            "blockNumber": log["blockNumber"], "blockHash": block["hash"], "logs": [log]});
        let thread = thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                match socket.accept() {
                    Ok((stream, _)) => serve(stream, |request| {
                        let params = &request["params"];
                        let number = |s: &Value| u64::from_str_radix(s.as_str().unwrap().trim_start_matches("0x"), 16).unwrap();
                        let result = match request["method"].as_str().unwrap() {
                            "eth_chainId" => json!("0x7a69"),
                            "eth_blockNumber" => json!(format!("0x{:x}", current_head.load(Ordering::Relaxed))),
                            "eth_getBlockByNumber" => {
                                let block = &capture["blocks"][number(&params[0]) as usize];
                                json!({"hash": block["hash"], "transactions": block["txs"].as_array().unwrap().iter()
                                    .map(|item| item["hash"].clone()).collect::<Vec<_>>()})
                            }
                            "eth_getLogs" => {
                                assert_eq!(params[0]["address"], authority);
                                json!([log])
                            }
                            "eth_getTransactionReceipt" => {
                                assert_eq!(params[0], tx);
                                receipt.clone()
                            }
                            "eth_call" => {
                                let block = number(&params[1]);
                                let state = &capture["state"][block.to_string()];
                                if params[0]["to"] == authority {
                                    let view = &state["authority"];
                                    let mut words = vec!["0".repeat(64); 15];
                                    words[0] = format!("{:064x}", view["status"].as_str().unwrap().parse::<u8>().unwrap());
                                    for (index, field) in [(5, "bindingDigest"), (7, "journalDigest"),
                                        (13, "swapOperator"), (14, "shockOperator")] {
                                        let value = view[field].as_str().unwrap().trim_start_matches("0x");
                                        words[index] = format!("{value:0>64}");
                                    }
                                    json!(format!("0x{}", words.concat()))
                                } else {
                                    let ordinal = if block == ADMISSION && settled.load(Ordering::Relaxed) { 1 }
                                        else { state["lastOrdinal"].as_str().unwrap().parse::<u64>().unwrap() };
                                    json!(format!("0x{ordinal:064x}"))
                                }
                            }
                            method => panic!("unexpected RPC {method}"),
                        };
                        json!({"jsonrpc": "2.0", "id": request["id"], "result": result})
                    }),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(2)),
                    Err(e) => panic!("RPC fixture: {e}"),
                }
            }
        });
        Self { port, head, settled_at_admission, stop, thread: Some(thread) }
    }
}

impl Drop for RpcFixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.thread.take().unwrap().join();
    }
}

fn history() -> (PathBuf, PathBuf) {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    (repo.join("contracts/uniswap-v4/script/u4/runs/qual1/out/contract-match-v1"),
     repo.with_file_name("Utopia_U3_U4_prep").join("qual1"))
}

fn index(files: &mut EvidenceFiles) -> String {
    let mut value = decode(&files.remove("bundle.json").unwrap());
    value["files"] = json!(files.iter().map(|(path, bytes)| json!({"path": path, "sha256": sha(bytes),
        "bytes": bytes.len().to_string()})).collect::<Vec<_>>());
    let bytes = canonical(&value);
    let digest = sha(&bytes);
    files.insert("bundle.json".to_owned(), bytes);
    digest
}

fn write_bundle(dst: &Path, files: &EvidenceFiles) {
    for (path, bytes) in files {
        let path = dst.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

fn sign_fixture(mut payload: Value, key: &str) -> Value {
    payload.as_object_mut().unwrap().remove("signature");
    let message = format!("0x{}", sha(&canonical(&payload)));
    let output = Command::new(cast()).args(["wallet", "sign", &message, "--private-key", key]).output().unwrap();
    assert!(output.status.success());
    payload["signature"] = json!(String::from_utf8(output.stdout).unwrap().trim());
    payload
}

#[test]
fn legacy_qual1_has_passing_economics_and_a_nonqualifying_legacy_anchor() {
    let (bundle, historical) = history();
    let result = cli(&[Path::new("--verify-contract-match"), &bundle, &historical.join("chain-capture.v1.json"),
        &historical.join("expectation.json")], 0);
    let report = &result["output"];
    assert_eq!(report["overall"], "REJECTED");
    assert_eq!(report["anchor"]["ackVerified"], false);
    assert_eq!(report["anchor"]["status"], "LEGACY_UNSIGNED");
    assert_eq!(report["results"], json!({"A_nativeReplay": "PASS", "B_contractReconciliation": "PASS", "C_chainEvidence": "PASS"}));
}

#[test]
fn verify_and_seal_reject_producer_replacement_of_stage1_signer() {
    let (historical_bundle, historical) = history();
    let mut files = verifier::read_contract_bundle(&historical_bundle).unwrap();
    let capture_path = historical.join("chain-capture.v1.json");
    let capture = decode(&std::fs::read(&capture_path).unwrap());
    let end = capture["toBlock"].as_str().unwrap().parse().unwrap();
    let mut expected = decode(&std::fs::read(historical.join("expectation.json")).unwrap());
    let deployment = decode(&files["deployment/manifest.json"]);
    let rpc = RpcFixture::new(capture, &expected, &deployment);
    let port = rpc.port.to_string();
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("replaced-trust-root-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let one_path = root.join("stage1.json");
    let two_path = root.join("stage2.json");
    let ack_path = root.join("ack.json");
    let issued = cli(&[Path::new("--issue-expectation-stage1"), &historical_bundle.join("match/match-manifest.json"),
        &historical_bundle.join("match/ruleset.json"), Path::new("31337"), Path::new(SIGNER), &one_path], 0);
    let orchestrator_pin = issued["output"]["sha256"].as_str().unwrap();
    cli(&[Path::new("--issue-expectation-stage2"), &one_path, Path::new(&port),
        Path::new(expected["authority"].as_str().unwrap()), &two_path], 0);
    let mut one = decode(&std::fs::read(&one_path).unwrap());
    let mut two = decode(&std::fs::read(&two_path).unwrap());
    let generated = Command::new(cast()).args(["wallet", "new", "--json"]).output().unwrap();
    assert!(generated.status.success());
    let wallet = decode(&generated.stdout);
    let producer = &wallet["data"][0];
    let producer_address = producer["address"].as_str().unwrap().to_ascii_lowercase();
    assert_ne!(producer_address, SIGNER);

    one["ackSigner"] = json!(producer_address);
    let one = canonical(&one);
    let producer_pin = sha(&one);
    assert_ne!(producer_pin, orchestrator_pin);
    two["ackSigner"] = json!(producer_address);
    two["stage1Sha256"] = json!(producer_pin);
    let two_bytes = canonical(&two);
    let runner_digest = "33".repeat(32);
    let policy_digest = decode(&files["match/match-manifest.json"])["seats"][0]["artifactSha256"].clone();
    let mut payload = json!({"format": "utopia-contract-anchor-ack/v2", "stage1Sha256": producer_pin,
        "stage2Sha256": sha(&two_bytes), "executables": {"agentcapitalMatchSha256": runner_digest,
            "nativePolicySha256": policy_digest, "verifierSha256": sha(&std::fs::read(VERIFIER).unwrap())}});
    for field in ["chainId", "logicalMatchId", "attempt", "attemptId", "scenarioId", "scenarioSeedCommitment",
        "matchManifestSha256", "rulesetSha256", "matchDomain", "firstTurn", "ackSigner", "genesisHash", "authority",
        "bindingDigest", "admissionTransaction", "admissionBlock", "admissionBlockHash", "operators"] {
        payload[field] = two[field].clone();
    }
    let ack = canonical(&sign_fixture(payload, producer["private_key"].as_str().unwrap()));
    for (name, path, bytes) in [("anchor/stage1.json", &one_path, one), ("anchor/stage2.json", &two_path, two_bytes),
        ("anchor/anchor-ack.json", &ack_path, ack)] {
        std::fs::write(path, &bytes).unwrap();
        files.insert(name.to_owned(), bytes);
    }
    cli(&[Path::new("anchor"), Path::new("ack-verify"), &one_path, &two_path, &ack_path, Path::new(&producer_pin)], 0);

    // Re-index the actual substituted bytes, keeping every independent Match and chain expectation unchanged.
    // This leaves the trusted stage-1 pin as the deciding check even when the bundle passes custody validation.
    expected["bundleSha256"] = json!(index(&mut files));
    let bundle = root.join("bundle");
    let expected_path = root.join("expectation.json");
    let sealed = root.join("sealed.json");
    write_bundle(&bundle, &files);
    std::fs::write(&expected_path, canonical(&expected)).unwrap();
    rpc.head.store(end, Ordering::Relaxed);
    let presented_pin = Path::new(orchestrator_pin);
    let (verify_exit, verdict) = invoke_cli(&[Path::new("--verify-contract-match"), &bundle, &capture_path,
        &expected_path, presented_pin]);
    let (seal_exit, seal) = invoke_cli(&[Path::new("--seal-expectation"), &one_path, &two_path, &ack_path,
        presented_pin, Path::new(&port), &bundle, &sealed]);
    assert_eq!((verify_exit, verdict["output"]["anchor"]["status"].as_str(), seal_exit, seal["error"]["code"].as_str()),
        (Some(1), Some("ANCHOR_STAGE1_DIGEST"), Some(1), Some("ANCHOR_STAGE1_DIGEST")));
    assert_eq!(verdict["output"]["overall"], "REJECTED");
    assert_eq!(verdict["output"]["anchor"]["ackVerified"], false);
    assert!(!sealed.exists());
}

#[test]
fn signed_ack_issuance_seal_and_independent_verification() {
    let (historical_bundle, historical) = history();
    let mut files = verifier::read_contract_bundle(&historical_bundle).unwrap();
    let capture_path = historical.join("chain-capture.v1.json");
    let bytes = std::fs::read(&capture_path).unwrap();
    let capture = decode(&bytes);
    let mut expectation = decode(&std::fs::read(historical.join("expectation.json")).unwrap());
    let deployment = decode(&files["deployment/manifest.json"]);
    let rpc = RpcFixture::new(capture.clone(), &expectation, &deployment);
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("signed-ack-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let out = root.join("bundle");
    let (one, two, ack, sealed) = (root.join("stage1.json"), root.join("stage2.json"), root.join("ack.json"), root.join("sealed.json"));
    let first = cli(&[Path::new("--issue-expectation-stage1"), &historical_bundle.join("match/match-manifest.json"),
        &historical_bundle.join("match/ruleset.json"), Path::new("31337"), Path::new(SIGNER), &one], 0);
    let pin = Path::new(first["output"]["sha256"].as_str().unwrap());
    let port = rpc.port.to_string();
    let authority = Path::new(expectation["authority"].as_str().unwrap());
    let stage2_cmd = Path::new("--issue-expectation-stage2");
    let retrospective = root.join("retrospective.json");
    let end = capture["toBlock"].as_str().unwrap().parse().unwrap();
    rpc.head.store(end, Ordering::Relaxed);
    assert_eq!(cli(&[stage2_cmd, &one, Path::new(&port), authority, &retrospective], 1)["error"]["code"], "ATTEMPT_NOT_ADMITTED");
    assert!(!retrospective.exists());
    rpc.head.store(ADMISSION, Ordering::Relaxed);
    rpc.settled_at_admission.store(true, Ordering::Relaxed);
    assert_eq!(cli(&[stage2_cmd, &one, Path::new(&port), authority, &retrospective], 1)["error"]["code"], "ATTEMPT_ALREADY_SETTLING");
    rpc.settled_at_admission.store(false, Ordering::Relaxed);
    cli(&[stage2_cmd, &one, Path::new(&port), authority, &two], 0);

    let key = format!("0x{:064x}", 1);
    let password = root.join("password.txt");
    std::fs::write(&password, "public test fixture").unwrap();
    let imported = Command::new(cast()).args(["wallet", "import", "fixture", "--private-key", &key,
        "--unsafe-password", "public test fixture", "--keystore-dir"]).arg(&root).output().unwrap();
    assert!(imported.status.success(), "{}", String::from_utf8_lossy(&imported.stderr));
    let keystore = root.join("fixture");
    let policy = root.join("synthetic-policy");
    std::fs::write(&policy, b"fixture policy executable").unwrap();
    let anchor = Path::new("anchor");
    let issue = Path::new("ack-issue");
    cli(&[anchor, issue, &one, &two, pin, Path::new(&port), Path::new(VERIFIER), &policy, &keystore, &password, &ack], 0);
    let checked = cli(&[anchor, Path::new("ack-verify"), &one, &two, &ack, pin], 0);
    assert_eq!(checked["output"]["signer"], SIGNER);
    assert_eq!(checked["output"]["bindingsChecked"]["executables"]["nativePolicySha256"], sha(b"fixture policy executable"));

    // For the historical capture the native policy artifact digest is fixed. Re-sign the scratch fixture for that
    // archived artifact; the public fixture key never authorizes anything outside this test.
    let mut signed = checked["output"]["bindingsChecked"].clone();
    signed["executables"]["nativePolicySha256"] = decode(&files["match/match-manifest.json"])["seats"][0]["artifactSha256"].clone();
    signed = sign_fixture(signed, &key);
    std::fs::write(&ack, canonical(&signed)).unwrap();
    for (path, original) in [("anchor/stage1.json", &one), ("anchor/stage2.json", &two), ("anchor/anchor-ack.json", &ack)] {
        files.insert(path.to_owned(), std::fs::read(original).unwrap());
    }
    let mut turns = decode(&files["settlement/turns.json"]);
    turns["qualifying"] = json!(false);
    files.insert("settlement/turns.json".to_owned(), canonical(&turns));
    expectation["bundleSha256"] = json!(index(&mut files));
    write_bundle(&out, &files);
    rpc.head.store(end, Ordering::Relaxed);
    let seal = Path::new("--seal-expectation");
    let mut invalid = decode(&std::fs::read(&two).unwrap());
    invalid["issuedBeforeCompletion"] = json!(false);
    std::fs::write(&retrospective, canonical(&invalid)).unwrap();
    assert_eq!(cli(&[seal, &retrospective, &out, &sealed], 1)["error"]["code"], "ANCHOR_STAGE2_RETROSPECTIVE");
    let mut false_ack = signed.clone();
    false_ack["stage2Sha256"] = json!(sha(&canonical(&invalid)));
    let false_ack_path = root.join("retrospective-ack.json");
    std::fs::write(&false_ack_path, canonical(&sign_fixture(false_ack, &key))).unwrap();
    assert_eq!(cli(&[seal, &one, &retrospective, &false_ack_path, pin, Path::new(&port), &out, &sealed], 1)
        ["error"]["code"], "ANCHOR_STAGE2_RETROSPECTIVE");
    cli(&[seal, &one, &two, &ack, pin, Path::new(&port), &out, &sealed], 0);
    assert_eq!(decode(&std::fs::read(&sealed).unwrap()), expectation);
    let report = cli(&[Path::new("--verify-contract-match"), &out, &capture_path, &sealed, pin], 0)["output"].clone();
    assert_eq!(report["anchor"]["ackVerified"], true);
    assert_eq!(report["captureSha256"], sha(&bytes));
    assert_eq!(report["overall"], "CONTRACT_BACKED_VERIFIED");

    let check = |name: &str, files: &mut EvidenceFiles, want: &str| {
        let bundle = root.join(name);
        let expected = root.join(format!("{name}.json"));
        let mut expectation = expectation.clone();
        expectation["bundleSha256"] = json!(index(files));
        write_bundle(&bundle, files);
        std::fs::write(&expected, canonical(&expectation)).unwrap();
        let verdict = cli(&[Path::new("--verify-contract-match"), &bundle, &capture_path, &expected, pin], 1);
        assert_eq!(verdict["output"]["anchor"]["status"], want, "{verdict}");
        assert_eq!(verdict["output"]["anchor"]["ackVerified"], false);
        assert_eq!(verdict["output"]["overall"], "REJECTED");
    };
    let mut missing = files.clone();
    missing.remove("anchor/anchor-ack.json");
    check("missing-ack", &mut missing, "ANCHOR_ACK_MISSING");
    let mut unsigned = files.clone();
    let mut bad_ack = signed.clone();
    bad_ack.as_object_mut().unwrap().remove("signature");
    unsigned.insert("anchor/anchor-ack.json".to_owned(), canonical(&bad_ack));
    check("unsigned-ack", &mut unsigned, "ANCHOR_ACK_UNSIGNED");

    for (field, digest, want) in [
        ("genesisHash", "55", "ANCHOR_EXPECTATION_MISMATCH"),
        ("admissionBlockHash", "66", "ANCHOR_CAPTURE_MISMATCH"),
    ] {
        let mut other = files.clone();
        let mut stage = decode(&other["anchor/stage2.json"]);
        stage[field] = json!(format!("0x{}", digest.repeat(32)));
        let stage = canonical(&stage);
        let mut changed = signed.clone();
        changed[field] = json!(format!("0x{}", digest.repeat(32)));
        changed["stage2Sha256"] = json!(sha(&stage));
        other.insert("anchor/stage2.json".to_owned(), stage);
        other.insert("anchor/anchor-ack.json".to_owned(), canonical(&sign_fixture(changed, &key)));
        check(field, &mut other, want);
    }
}
