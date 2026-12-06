//! No node or Agent is started. The valid authorization reaches the closed RPC socket.
#[path = "support/anchor.rs"]
mod anchor;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use match_integration::{canon, config, fixture, run, sha256_hex};
use serde_json::{Value, json};

const RUNNER: &str = env!("CARGO_BIN_EXE_agentcapital-match");

struct Test {
    root: PathBuf,
    config: Value,
    one: Value,
    two: Value,
    executables: Value,
    admission: Value,
}

impl Test {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("anchor-{}-{name}", std::process::id()));
        fs::create_dir_all(root.join(run::ADMISSION)).unwrap();
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3).unwrap();
        let cast = anchor::cast().canonicalize().unwrap();
        let config = json!({
            "mode": "uniswap-v4-local", "rpc": {"host": "127.0.0.1", "port": "1", "chainId": "31337"},
            "ruleset": repo.join("fixtures/golden/retail/ruleset-0.9.p20.json"),
            "match": {"seasonId": "1", "stage": "0", "scenarioIndex": "0", "matchIndex": "0", "attempt": "1"},
            "scenarioSeed": "b66f297a8127989795d04bb733e7c42b3d99a93369aae307d76c7b946bfc76ae", "tierId": "1",
            "seats": (["idle", "buy_and_hold", "producer", "manufacturer", "trader", "adaptive"].map(|policy| json!({"policy": policy}))),
            "agentExecutable": RUNNER, "foundryBin": cast.parent().unwrap(), "solc": "unused", "contractsDir": repo,
            "procLog": root.join("process.log"),
        });
        let cfg = config::parse(&config, &root).unwrap();
        static RUNNER_SHA: OnceLock<String> = OnceLock::new();
        let runner_sha = RUNNER_SHA.get_or_init(|| sha256_hex(&fs::read(RUNNER).unwrap()));
        let manifest = fixture::manifest(&cfg, runner_sha).unwrap();
        let ids = fixture::identities(&manifest, 31337).unwrap();
        let hex_word = |bytes: &[u8]| format!("0x{}", hex::encode(bytes));
        let manifest_digest = canonical_codec::sha256_json::retail("MATCH_MANIFEST", "match-manifest",
            &canon(&manifest).unwrap(), "0.9").unwrap();
        let one = json!({
            "format": "utopia-contract-expectation-stage1/v1", "chainId": "31337",
            "ackSigner": anchor::SIGNER, "logicalMatchId": hex_word(&ids.logical_match_id),
            "attempt": "0", "attemptId": hex_word(&ids.attempt_id),
            "scenarioId": hex_word(&ids.scenario_id), "scenarioSeedCommitment": hex_word(&cfg.scenario_seed),
            "firstTurn": "1", "matchDomain": hex_word(&ids.match_domain),
            "matchManifestSha256": hex::encode(manifest_digest), "rulesetSha256": hex::encode(ids.ruleset_sha256),
        });
        let two = json!({
            "format": "utopia-contract-expectation-stage2/v1", "genesisHash": hex_word(&[1; 32]),
            "authority": hex_word(&[2; 20]), "bindingDigest": hex_word(&[3; 32]),
            "admissionTransaction": hex_word(&[4; 32]), "admissionBlock": "27", "admissionBlockHash": hex_word(&[5; 32]),
            "operators": {"swapOperator": hex_word(&[6; 20]), "shockOperator": hex_word(&[7; 20])},
            "issuedBeforeCompletion": true, "authorityStatusAtIssue": "1", "headBlockAtIssue": "27", "lastOrdinalAtIssue": "0",
        });
        let mut admission = json!({"format": run::ADMISSION_FORMAT, "attemptId": one["attemptId"], "authority": two["authority"],
            "rpcPort": "1", "bindingDigest": two["bindingDigest"], "chainViewId": two["genesisHash"],
            "admissionTransaction": two["admissionTransaction"], "admissionBlock": two["admissionBlock"], "files": {}});
        for (name, value) in [("deploy-input.json", json!({})), ("deploy-manifest.json", json!({})),
            ("broadcast-run-latest.json", json!({})), ("match-manifest.json", manifest)] {
            let bytes = canon(&value).unwrap();
            fs::write(root.join(run::ADMISSION).join(name), &bytes).unwrap();
            admission["files"][name] = json!(sha256_hex(&bytes));
        }
        Self { root, config, one, two, admission,
            executables: json!({"agentcapitalMatchSha256": runner_sha, "nativePolicySha256": runner_sha,
                "verifierSha256": "ab".repeat(32)}) }
    }

    fn write(&self, path: &str, value: &Value) {
        fs::write(self.root.join(path), canon(value).unwrap()).unwrap();
    }

    fn issue(&self, test_key: u8) -> String {
        let mut two = self.two.clone();
        let (payload, ack) = anchor::signed(&self.one, &mut two, self.executables.clone(), test_key);
        self.write("stage1.json", &self.one);
        self.write("stage2.json", &two);
        self.write("anchor-ack.json", &ack);
        self.write("config.json", &self.config);
        self.write("admission/deployment-manifest.json", &self.admission);
        payload["stage1Sha256"].as_str().unwrap().to_owned()
    }

    fn refuses(&self, pin: &str, exit: i32, code: &str) {
        self.refuses_command("play", pin, exit, code)
    }

    fn refuses_command(&self, command: &str, pin: &str, exit: i32, code: &str) {
        let output = Command::new(RUNNER).current_dir(&self.root).args([command, "--config", "config.json",
            "--out", ".", "--stage1", "stage1.json", "--stage2", "stage2.json", "--anchor-ack", "anchor-ack.json",
            "--stage1-sha256", pin]).output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(exit), "{stderr}");
        assert!(stderr.contains(code), "{stderr}");
        assert!(!self.root.join("process.log").exists(), "no Agent or Foundry subprocess may be spawned");
        assert!(!self.root.join("settlement").exists(), "no economic journal");
        assert!(!self.root.join("contract-match-v1").exists(), "no observation or bundle publication");
    }
}

#[test]
fn play_refuses_missing_stage2_or_ack_before_preparing_agents() {
    let t = Test::new("missing");
    let pin = t.issue(1);
    fs::remove_file(t.root.join("stage2.json")).unwrap();
    t.refuses(&pin, 3, "ANCHOR_STAGE2_MISSING");
    fs::remove_file(t.root.join("anchor-ack.json")).unwrap();
    t.refuses(&pin, 3, "ANCHOR_ACK_MISSING");
    t.refuses_command("run", &pin, 3, "ANCHOR_ACK_MISSING");
}

#[test]
fn play_refuses_changed_stage_digests() {
    let t = Test::new("digest");
    let pin = t.issue(1);
    t.refuses(&"ab".repeat(32), 7, "ANCHOR_STAGE1_DIGEST");
    t.write("stage2.json", &t.two);
    t.refuses(&pin, 7, "ANCHOR_STAGE2_DIGEST");
}

#[test]
fn play_refuses_unsigned_legacy_or_non_pinned_signer() {
    let t = Test::new("signer");
    let pin = t.issue(2);
    t.refuses(&pin, 4, "ANCHOR_ACK_SIGNATURE");
    t.write("anchor-ack.json", &json!({"format": "utopia-contract-anchor-ack/v2"}));
    t.refuses(&pin, 4, "ANCHOR_ACK_UNSIGNED");
    t.write("anchor-ack.json", &json!({"attemptId": t.one["attemptId"], "stage2Sha256": "00".repeat(32)}));
    t.refuses(&pin, 4, "LEGACY_UNSIGNED");
}

#[test]
fn play_rejects_producer_replacement_of_stage1_signer() {
    let t = Test::new("replaced-trust-root");
    let orchestrator_pin = t.issue(1);
    let generated = Command::new(anchor::cast()).args(["wallet", "new", "--json"]).output().unwrap();
    assert!(generated.status.success());
    let wallet: Value = serde_json::from_slice(&generated.stdout).unwrap();
    let producer = &wallet["data"][0];
    let producer_address = producer["address"].as_str().unwrap().to_ascii_lowercase();
    assert_ne!(producer_address, anchor::SIGNER);

    let mut one = t.one.clone();
    one["ackSigner"] = json!(producer_address);
    let mut two = t.two.clone();
    let (payload, ack) = anchor::signed_with_key(&one, &mut two, t.executables.clone(),
        producer["private_key"].as_str().unwrap());
    let producer_pin = payload["stage1Sha256"].as_str().unwrap();
    assert_ne!(producer_pin, orchestrator_pin);
    t.write("stage1.json", &one);
    t.write("stage2.json", &two);
    t.write("anchor-ack.json", &ack);

    // The substituted files authenticate each other and reach RPC if their digest is supplied as the trust root.
    t.refuses(producer_pin, 1, "ANVIL_UNAVAILABLE");
    let presented_pin = &orchestrator_pin;
    t.refuses(presented_pin, 7, "ANCHOR_STAGE1_DIGEST");
}

#[test]
fn play_refuses_wrong_executable_commitment() {
    let mut t = Test::new("exe");
    t.executables["agentcapitalMatchSha256"] = json!("12".repeat(32));
    let pin = t.issue(1);
    t.refuses(&pin, 5, "agentcapitalMatchSha256");
}

#[test]
fn play_refuses_ack_for_another_deployment_genesis_or_binding() {
    let mut t = Test::new("deployment");
    for (field, wrong, code, exit) in [
        ("authority", format!("0x{}", "12".repeat(20)), "ANCHOR_ADMISSION_MISMATCH: authority", 7),
        ("genesisHash", format!("0x{}", "12".repeat(32)), "ANCHOR_GENESIS_MISMATCH", 6),
        ("bindingDigest", format!("0x{}", "34".repeat(32)), "ANCHOR_ADMISSION_MISMATCH: bindingDigest", 7),
    ] {
        let original = std::mem::replace(&mut t.two[field], json!(wrong));
        let pin = t.issue(1);
        t.refuses(&pin, exit, code);
        t.two[field] = original;
    }
}

#[test]
fn play_refuses_wrong_match_and_attempt() {
    let mut t = Test::new("match");
    for field in ["logicalMatchId", "attemptId", "matchManifestSha256"] {
        let original = std::mem::replace(&mut t.one[field], json!("ab".repeat(32)));
        let pin = t.issue(1);
        t.refuses(&pin, 7, &format!("ANCHOR_MATCH_MISMATCH: {field}"));
        t.one[field] = original;
    }
}

#[test]
fn valid_authorization_reaches_only_the_closed_rpc_socket() {
    let t = Test::new("valid");
    let pin = t.issue(1);
    t.refuses(&pin, 1, "ANVIL_UNAVAILABLE");
}

#[test]
fn admit_and_play_refuse_other_modes_and_play_refuses_recovery() {
    let t = Test::new("modes");
    let pin = t.issue(1);
    let input = run::AnchorInput { stage1: &t.root.join("stage1.json"), stage2: &t.root.join("stage2.json"),
        ack: &t.root.join("anchor-ack.json"), stage1_sha256: &pin };
    let mut cfg = config::parse(&t.config, &t.root).unwrap();
    cfg.mode = config::Mode::NativeReference;
    assert_eq!(run::admit(&cfg, &t.root).unwrap_err().code, "UNSUPPORTED_MODE");
    assert_eq!(run::play(&cfg, &t.root, &input).unwrap_err().code, "UNSUPPORTED_MODE");
    cfg.mode = config::Mode::UniswapV4Local;
    cfg.recovery_test = true;
    assert_eq!(run::play(&cfg, &t.root, &input).unwrap_err().code, "CONFIG");
    assert_eq!(run::admit(&cfg, &t.root).unwrap_err().code, "CONFIG");
    cfg.recovery_test = false;
    assert_eq!(run::admit(&cfg, &t.root).unwrap_err().code, "BUNDLE_EXISTS");
}
