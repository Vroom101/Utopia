//! LIVE: the full 60-Turn contract-backed Match on a fresh local Anvil (port 8602 unless `U4_LIVE_PORT` is set).
//! The test starts its own detached node with the `start-node` helper, runs the Match against it (the run itself
//! never starts or stops a node), and then stops the node it started through that node's own process handle.
//!
//! Marked `#[ignore]` because it deploys contracts, starts Anvil and twelve Agent processes and takes minutes; run it
//! explicitly with `cargo test --release --offline --locked --test live_match -- --ignored`. It is NOT part of the
//! default test count. It never skips: a missing Anvil, forge, cast, solc or `native-policy` executable FAILS it.
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

fn env_path(name: &str, default: PathBuf) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or(default)
}

fn required(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("set {name} for the authorized live test")))
}

fn verifier(executable: &Path, args: &[&Path], cast: &Path) -> match_integration::Result<serde_json::Value> {
    let output = Command::new(executable).args(args).env("UTOPIA_ANCHOR_CAST", cast).output()?;
    let response: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    if !output.status.success() || response["ok"] != true {
        return Err(match_integration::Error::new("LIVE_ANCHOR", response.to_string()));
    }
    Ok(response["output"].clone())
}

#[test]
#[ignore = "LIVE: starts Anvil and Agent processes; run explicitly with --ignored"]
fn live_contract_backed_match_completes_with_native_parity() {
    let repo = repo();
    let foundry = env_path("U2_FOUNDRY_BIN", PathBuf::from("C:/Users/avane/.foundry/bin"));
    let solc = env_path("U2_SOLC", PathBuf::from("C:/Users/avane/AppData/Roaming/svm/0.8.26/solc-0.8.26"));
    let agent = env_path("U4_NATIVE_POLICY", repo.join(format!("target/release/native-policy{}", std::env::consts::EXE_SUFFIX)));
    let verifier_executable = required("U4_VERIFIER");
    let signer = required("U4_ACK_SIGNER");
    let key = required("U4_ACK_KEYSTORE");
    let password = required("U4_ACK_PASSWORD_FILE");
    let runner = Path::new(env!("CARGO_BIN_EXE_agentcapital-match"));
    let cast = match_integration::node::executable(&foundry, "cast");
    for (label, path) in [("anvil", foundry.join(format!("anvil{}", std::env::consts::EXE_SUFFIX))),
        ("forge", foundry.join(format!("forge{}", std::env::consts::EXE_SUFFIX))),
        ("cast", foundry.join(format!("cast{}", std::env::consts::EXE_SUFFIX))), ("solc", solc.clone()),
        ("native-policy", agent.clone())] {
        assert!(path.is_file(), "LIVE PREREQUISITE MISSING (test fails, never skips): {label} at {}", path.display());
    }
    let port: u16 = std::env::var("U4_LIVE_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8602);
    let out = std::env::temp_dir().join(format!("u4-live-{}", std::process::id()));
    let config = json!({
        "mode": "uniswap-v4-local",
        "rpc": {"host": "127.0.0.1", "port": port.to_string(), "chainId": "31337"},
        "ruleset": repo.join("fixtures/golden/retail/ruleset-0.9.p20.json").display().to_string(),
        "match": {"seasonId": "1", "stage": "0", "scenarioIndex": "0", "matchIndex": "0", "attempt": "1"},
        "scenarioSeed": "b66f297a8127989795d04bb733e7c42b3d99a93369aae307d76c7b946bfc76ae", "tierId": "1",
        "seats": (["idle", "buy_and_hold", "producer", "manufacturer", "trader", "adaptive"].map(|p| json!({"policy": p}))),
        "agentExecutable": agent.display().to_string(), "foundryBin": foundry.display().to_string(),
        "solc": solc.display().to_string(), "contractsDir": repo.join("contracts/uniswap-v4").display().to_string(),
        "procLog": std::env::var("U4_PROC_LOG").ok(),
    });
    let mut config = config;
    if config["procLog"].is_null() {
        config.as_object_mut().unwrap().remove("procLog");
    }
    let cfg = match_integration::config::parse(&config, Path::new(".")).unwrap();
    let log = match_integration::node::ProcLog(cfg.proc_log.clone());
    let mut node = match_integration::node::start_detached(&foundry, port, &out.join("logs/anvil.stderr.log"), &log)
        .unwrap_or_else(|error| panic!("LIVE PREREQUISITE FAILED (test fails, never skips): {error}"));
    let result = (|| {
        let (manifest, _) = match_integration::run::match_manifest(&cfg)?;
        let manifest_path = out.join("issued-manifest.json");
        std::fs::write(&manifest_path, match_integration::canon(&manifest)?)?;
        let config_path = out.join("config.json");
        std::fs::write(&config_path, serde_json::to_vec(&config)?)?;
        let one = out.join("stage1.json");
        let two = out.join("stage2.json");
        let ack = out.join("anchor-ack.json");
        let port = port.to_string();
        let first = verifier(&verifier_executable, &[Path::new("--issue-expectation-stage1"), &manifest_path,
            Path::new(config["ruleset"].as_str().unwrap()), Path::new("31337"), &signer, &one], &cast)?;
        let pin = first["sha256"].as_str().unwrap();
        let admitted = match_integration::run::admit(&cfg, &out)?;
        verifier(&verifier_executable, &[Path::new("--issue-expectation-stage2"), &one, Path::new(&port),
            Path::new(admitted["authority"].as_str().unwrap()), &two], &cast)?;
        verifier(&verifier_executable, &[Path::new("anchor"), Path::new("ack-issue"), &one, &two, Path::new(pin),
            Path::new(&port), runner, &agent, &key, &password, &ack], &cast)?;
        let played = Command::new(runner).env("UTOPIA_ANCHOR_CAST", &cast).args([Path::new("play"), Path::new("--config"),
            &config_path, Path::new("--out"), &out, Path::new("--stage1"), &one, Path::new("--stage2"), &two,
            Path::new("--anchor-ack"), &ack, Path::new("--stage1-sha256"), Path::new(pin)]).output()?;
        if !played.status.success() {
            return Err(match_integration::Error::new("LIVE_PLAY", String::from_utf8_lossy(&played.stderr)));
        }
        Ok::<_, match_integration::Error>(serde_json::from_slice::<serde_json::Value>(&played.stdout)?)
    })();
    node.child.kill().expect("stop the node this test started");
    node.child.wait().expect("reap the node this test started");
    log.record(&format!("STOP anvil (live test) pid={}", node.pid));
    let summary = result.unwrap_or_else(|error| panic!("live Match failed: {error}"));
    assert_eq!(summary["turnsCommitted"], 60);
    assert_eq!(summary["shockSlots"], 4);
    assert!(summary["swaps"].as_u64().unwrap() >= 1, "at least one accepted swap");
    assert_eq!(summary["parityVerdict"], "NO_DIFFERENCE", "{}", summary["firstDifference"]);
    assert!(out.join("contract-match-v1/bundle.json").is_file());
    println!("U4 live bundle: {}", out.display());
}
