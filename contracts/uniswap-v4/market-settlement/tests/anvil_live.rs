mod common;
#[path = "anvil_live/c4b2.rs"]
mod c4b2;
#[path = "anvil_live/rpc_faults.rs"]
mod rpc_faults;
#[path = "anvil_live/start_gate.rs"] mod start_gate;
#[path = "anvil_live/start_recovery.rs"] mod start_recovery;
#[path = "anvil_live/governed_smoke.rs"] mod governed_smoke;

use std::fs;
use std::io::{self, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use agent_capital_identity::{self as identity, keccak256, word_address};
use common::*;
use market_settlement::chain::anvil::{AnvilPort, AttemptAuthorization};
use market_settlement::core::*;
use market_settlement::engine_start::EngineStart;
use market_settlement::fixtures::{p20_genesis_request, swap};
use market_settlement::manifest::{address, deployment, word};
use market_settlement::orchestrator::*;
use market_settlement::port::{ExecutionCall, Lookup, Preflight, SettlementPort};
use market_settlement::journal::{Journal, QuarantineReason};
use market_settlement::shocks::ShockSchedule;
use serde_json::{json, Value};

static FORGE: Mutex<()> = Mutex::new(());
const DEFAULT_BIN: &str = "C:/Users/avane/.foundry/bin";

struct Node {
    process: Child,
    port: u16,
    project: PathBuf,
    bin: PathBuf,
    evidence: PathBuf,
}

fn executable(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.into() }
}

fn live_gate_marker(outcome: &str, message: &str) {
    let thread = std::thread::current();
    let test = thread.name().expect("live test thread must be named");
    writeln!(io::stderr().lock(), "U2_LIVE_GATE {outcome} {test} | {message}")
        .expect("report live-test outcome");
}

fn live_environment_unavailable(message: &str) -> ! {
    live_gate_marker("ENVIRONMENT_UNAVAILABLE", message);
    panic!("{message}");
}

impl Node {
    fn start(name: &str) -> Option<Self> {
        let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let bin = std::env::var_os("U2_FOUNDRY_BIN").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(DEFAULT_BIN));
        let anvil = bin.join(executable("anvil"));
        for (name, label) in [("anvil", "Anvil"), ("forge", "Forge"), ("cast", "Cast")] {
            let path = bin.join(executable(name));
            match fs::metadata(&path) {
                Ok(metadata) if metadata.is_file() => continue,
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => live_environment_unavailable(&format!("could not inspect {}: {error}", path.display())),
            }
            let message = format!("{label} not found at {}", path.display());
            if std::env::var("U2_ALLOW_SKIP_LIVE").as_deref() == Ok("1") {
                live_gate_marker("EXPLICITLY_SKIPPED", &format!("NON-PASS (SKIPPED): {message} (U2_ALLOW_SKIP_LIVE=1)"));
                return None;
            }
            live_environment_unavailable(&format!("{message}. Set U2_ALLOW_SKIP_LIVE=1 only to opt out of live verification."));
        }
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 8545))
            .or_else(|e| if e.kind() == std::io::ErrorKind::AddrInUse { TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) } else { Err(e) })
            .unwrap_or_else(|error| live_environment_unavailable(&format!("reserve a free IPv4 loopback port for Anvil: {error}")));
        let port = socket.local_addr().unwrap().port();
        drop(socket);
        let evidence = project.join(format!("../../docs/integrations/uniswap/evidence/U2_C4B_evidence/run-{}/{name}", std::process::id()));
        fs::create_dir_all(&evidence).unwrap();
        let mut command = Command::new(anvil);
        command.args(["--host", "127.0.0.1", "--port", &port.to_string(), "--chain-id", "31337", "--silent"])
            .stdout(Stdio::null()).stderr(fs::File::create(evidence.join("anvil.stderr.log")).unwrap());
        #[cfg(windows)] {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let process = command.spawn().unwrap_or_else(|error| live_environment_unavailable(&format!("start Anvil: {error}")));
        let mut node = Self { process, port, project, bin, evidence };
        node.record("anvil-process", &json!({"pid": node.process.id(), "port": port, "chainId": 31337}));
        for _ in 0..25 {
            if let Some(status) = node.process.try_wait().unwrap() {
                live_environment_unavailable(&format!("Anvil exited {status}: {}", fs::read_to_string(node.evidence.join("anvil.stderr.log")).unwrap()));
            }
            match std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)) {
                Ok(_) => {
                    assert_eq!(node.cast(&["chain-id"]), "31337");
                    assert_eq!(node.cast(&["block-number"]), "0");
                    return Some(node);
                }
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => live_environment_unavailable(&format!("Anvil connection to 127.0.0.1:{port} failed: {e}")),
            }
        }
        live_environment_unavailable(&format!("Anvil failed to listen on 127.0.0.1:{port}"));
    }

    fn rpc_url(&self) -> String { format!("http://127.0.0.1:{}", self.port) }

    fn cast(&self, args: &[&str]) -> String {
        let output = Command::new(self.bin.join(executable("cast"))).args(args)
            .args(["--rpc-url", &self.rpc_url()]).output().unwrap();
        assert!(output.status.success(), "cast {args:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap().trim().into()
    }

    fn record(&self, name: &str, value: &Value) {
        let path = self.evidence.join(format!("{name}.json"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
    }

    fn reconnect(&self, manifest: &Value, schedule: &ShockSchedule, authority: &AttemptAuthorization) -> AnvilPort {
        AnvilPort::connect(self.port, self.bin.join(executable("cast")),
            deployment(manifest).unwrap(), schedule.clone(), authority).unwrap()
    }

    fn forge_attempt(&self, name: &str, input: &Value) -> (std::process::ExitStatus, String, Option<Value>) {
        let prefix = format!("script/c4b-{}-{name}", std::process::id());
        let input_path = format!("{prefix}.input.json");
        let output_path = format!("{prefix}.output.json");
        fs::write(self.project.join(&input_path), serde_json::to_vec_pretty(input).unwrap()).unwrap();
        let solc = std::env::var("U2_SOLC").unwrap_or_else(|_| "C:/Users/avane/AppData/Roaming/svm/0.8.26/solc-0.8.26".into());
        let output = Command::new(self.bin.join(executable("forge"))).current_dir(&self.project)
            .args(["script", "script/DeployU2Attempt.s.sol:DeployU2Attempt", "--sig", "run(string,string)",
                &input_path, &output_path, "--rpc-url", &self.rpc_url(), "--broadcast", "--unlocked", "--sender",
                input["owner"].as_str().unwrap(), "--slow", "--offline", "--use", &solc]).output().unwrap();
        let details = format!("forge exit={}\n{}\n{}", output.status, String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr));
        fs::write(self.evidence.join(format!("{name}-forge.log")), &details).unwrap();
        fs::remove_file(self.project.join(&input_path)).unwrap();
        let manifest = if output.status.success() {
            let path = self.project.join(&output_path);
            let manifest = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            fs::remove_file(path).unwrap();
            Some(manifest)
        } else { None };
        (output.status, details, manifest)
    }

    fn deploy(&self, name: &str, match_index: u32, first: &Value, history: &[Value], entries: &[(u32, bool, u64)])
        -> (AnvilPort, EngineStart, ShockSchedule, AttemptAuthorization, Value)
    {
        let template: Value = serde_json::from_slice(&fs::read(self.project.join("script/u2-attempt.local.json")).unwrap()).unwrap();
        let mut input = template;
        input["matchIndex"] = json!(match_index);
        let turn: u32 = first["scenarioContext"]["turn"].as_str().unwrap().parse().unwrap();
        input["firstTurn"] = json!(turn);
        let pools = &first["prevState"]["pools"];
        for (field, pool, reserve) in [
            ("rawQty", "RAW", "reserveQty"), ("rawMgc", "RAW", "reserveMgc"),
            ("partQty", "PART", "reserveQty"), ("partMgc", "PART", "reserveMgc"),
        ] {
            input[field] = json!(pools[pool][reserve].as_str().unwrap().parse::<u64>().unwrap());
        }
        let ty = typehashes();
        let season = word(&input["seasonId"], "season").unwrap();
        let logical = identity::logical_match_id(&ty, &season, 1, match_index);
        let attempt_id = identity::attempt_id(&ty, &logical, 0);
        let scenario_id = word(&input["scenarioId"], "scenario").unwrap();
        let ruleset_sha256 = word(&input["rulesetSha256"], "ruleset").unwrap();
        let domain = identity::match_domain(&ty, 31337, &attempt_id, &scenario_id, &ruleset_sha256);
        let deployer = address(&input["controllerDeployer"], "deployer").unwrap();
        let factory = market_settlement::canon::parse_hex20("0x4e59b44847b379578588920ca78fbf26c0b4956c").unwrap();
        let controller_artifact: Value = serde_json::from_slice(&fs::read(self.project
            .join("out/DeployU2Attempt.s.sol/U2AttemptController.json")).unwrap()).unwrap();
        let mut init = hex::decode(controller_artifact["bytecode"]["object"].as_str().unwrap().trim_start_matches("0x")).unwrap();
        init.extend(word_address(&deployer));
        let controller = keccak256(&[&[0xff][..], &factory, &attempt_id, &keccak256(&init)].concat());
        // A freshly created controller starts at nonce 1. Custodian, GC, then RAW.
        let raw_address: Address = keccak256(&[&[0xd6, 0x94][..], &controller[12..], &[3]].concat())[12..].try_into().unwrap();
        let leaves: Vec<_> = entries.iter().map(|&(turn, inject, magnitude)| {
            identity::shock_leaf(&ty, 31337, &domain, &scenario_id, turn, &raw_address, inject, magnitude)
        }).collect();
        let root = if leaves.is_empty() { keccak256(b"U2 empty shock schedule") } else { identity::merkle_root(&leaves) };
        input["shockScheduleRoot"] = json!(hex32(&root));
        input["shockTurns"] = json!(entries.iter().map(|entry| entry.0).collect::<Vec<_>>());
        input["shockInject"] = json!(entries.iter().map(|entry| entry.1).collect::<Vec<_>>());
        input["shockMagnitudePercent"] = json!(entries.iter().map(|entry| entry.2).collect::<Vec<_>>());
        let schedule = ShockSchedule::from_entries(60, entries.iter().map(|&(turn, inject, magnitude_percent)|
            (turn, ScheduledShock { inject, magnitude_percent }))).unwrap();

        // Verify the Engine anchor before broadcasting. The RAW address and domain, which enter the
        // schedule commitment, are already predictable. The actual full binding is checked again below.
        let (mut candidate, seats) = market_settlement::fixtures::test_binding(6);
        candidate.first_turn = turn;
        candidate.scenario_id = scenario_id;
        candidate.ruleset_sha256 = ruleset_sha256;
        candidate.match_domain = domain;
        candidate.raw = raw_address;
        candidate.shock_schedule_root = root;
        candidate.raw_genesis_qty = input["rawQty"].as_u64().unwrap().into();
        candidate.raw_genesis_mgc = input["rawMgc"].as_u64().unwrap().into();
        candidate.part_genesis_qty = input["partQty"].as_u64().unwrap().into();
        candidate.part_genesis_mgc = input["partMgc"].as_u64().unwrap().into();
        let candidate = DeploymentIdentity::new(candidate, seats).unwrap();
        EngineStart::verify(&candidate, &schedule, 1..=60, history, first).unwrap();
        let (status, details, manifest) = self.forge_attempt(name, &input);
        assert!(status.success(), "{details}");
        let manifest = manifest.unwrap();
        self.record(&format!("{name}-deployment"), &manifest);
        let broadcast: Value = serde_json::from_slice(&fs::read(self.project
            .join("broadcast/DeployU2Attempt.s.sol/31337/run-latest.json")).unwrap()).unwrap();
        self.record(&format!("{name}-broadcast"), &broadcast);

        let id = deployment(&manifest).unwrap();
        assert_eq!(id.attempt_id, attempt_id);
        assert_eq!(id.raw, raw_address);
        let mut auth_words = identity::encode(&[identity::word_u64(64), attempt_id, identity::word_u64(16)]);
        let mut title = [0; 32];
        title[..16].copy_from_slice(b"U2 local attempt");
        auth_words.extend(title);
        let auth = AttemptAuthorization { authority: id.authority, season_id: season, stage: 1, match_index,
            attempt: 0, scenario_id, ruleset_sha256, first_turn: turn, authorization_ref: keccak256(&auth_words) };
        let engine_start = EngineStart::verify(&id, &schedule, 1..=60, history, first).unwrap();
        let port = AnvilPort::connect(self.port, self.bin.join(executable("cast")), id, schedule.clone(), &auth).unwrap();
        (port, engine_start, schedule, auth, manifest)
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        if self.process.try_wait().ok().flatten().is_none() {
            self.process.kill().expect("stop this test's Anvil child");
        }
        self.process.wait().expect("reap this test's Anvil child");
    }
}

fn turn_request(base: &Value, prior: Option<&Value>, intents: &[Vec<Value>], shock: Option<(&str, u64)>) -> Value {
    let mut request = base.clone();
    if let Some(output) = prior {
        request["prevState"] = output["state"].clone();
        request["lastEventSequence"] = output["events"].as_array().unwrap().last().unwrap()["sequence"].clone();
    }
    let current = request["prevState"]["turn"].as_str().unwrap().parse::<u32>().unwrap() + 1;
    request["scenarioContext"]["turn"] = json!(current.to_string());
    request["scenarioContext"]["rawShock"] = shock.map_or(Value::Null, |(direction, magnitude)|
        json!({"direction": direction, "magnitudePercent": magnitude.to_string()}));
    let mut frames = Vec::new();
    for (seat, info) in request["prevState"]["seats"].as_array().unwrap().iter().enumerate() {
        if info["status"] != "ACTIVE" { continue; }
        for (i, intent) in intents.get(seat).into_iter().flatten().enumerate() {
            frames.push(json!({"seatId": seat.to_string(), "message": {
                "schemaVersion": "0.9", "type": "INTENT", "id": (i+1).to_string(),
                "turn": current.to_string(), "intent": intent
            }}));
        }
        frames.push(json!({"seatId": seat.to_string(), "message": {
            "schemaVersion": "0.9", "type": "WAIT", "id": "0", "turn": current.to_string()
        }}));
    }
    request["agentInputPayloadBytes"] = json!(frames.iter().map(|f| f["message"].to_string().len().to_string()).collect::<Vec<_>>());
    request["agentInputs"] = json!(frames);
    request
}

fn live_config(port: &AnvilPort, engine_start: EngineStart, schedule: ShockSchedule, tmp: &TempDir) -> Config {
    Config { mode: MarketMode::UniswapV4Local, policy: ProvenancePolicy::RequireChain,
        first_turn: port.identity().first_turn, identity: port.identity().clone(), schedule, root: tmp.path().to_path_buf(),
        engine_start: Some(engine_start) }
}

fn orchestrator(port: &AnvilPort, engine_start: EngineStart, schedule: ShockSchedule, tmp: &TempDir) -> Orchestrator<AnvilPort> {
    Orchestrator::create(live_config(port, engine_start, schedule, tmp), port.clone()).unwrap()
}

fn compare_turn(node: &Node, name: &str, port: &AnvilPort, orchestrator: &mut Orchestrator<AnvilPort>, request: &Value) -> Value {
    let expected = native(request);
    let pre = port.backing().unwrap();
    let before = port.head_block().unwrap();
    let ordinal_before = port.last_ordinal().unwrap();
    let committed = orchestrator.run_turn(request).unwrap_or_else(|error| panic!("{name}: {error:?}"));
    let after = port.head_block().unwrap();
    let post = port.backing().unwrap();
    assert_eq!(committed.output, expected, "full Engine state, economic events, fees and observation digests");
    assert_eq!(post["reserves"], expected["state"]["pools"]);
    let engine_gc = dec(&expected["state"]["pools"]["RAW"]["reserveMgc"]).unwrap()
        + dec(&expected["state"]["pools"]["PART"]["reserveMgc"]).unwrap();
    assert_eq!(post["marketGcBacking"], engine_gc.to_string());
    assert_eq!(post["assets"]["GC"]["hookClaims"], engine_gc.to_string());
    let expected_ops = count_events(&expected, "SWAP_EXECUTED") + count_events(&expected, "SHOCK_APPLIED");
    assert_eq!(port.last_ordinal().unwrap() - ordinal_before, expected_ops as u64);
    assert_eq!(after - before, expected_ops as u64, "exactly one real transaction per accepted operation");
    assert_eq!(committed.op_ids.len(), expected_ops);
    let actions: Vec<_> = committed.economic_rejections().map(|(class, event)| {
        assert_eq!(class.name(), "ECONOMIC_REJECTION");
        event.clone()
    }).collect();
    if expected_ops == 0 {
        assert!(!committed.evidence.claims_uniswap_execution());
        assert_eq!(pre, post);
        node.record(name, &json!({"classification": "ECONOMIC_REJECTION", "txHash": null,
            "receiptStatus": null, "blockBefore": before, "blockAfter": after,
            "ordinalBefore": ordinal_before, "ordinalAfter": port.last_ordinal().unwrap(),
            "rejections": actions, "pre": pre, "post": post, "engineOutput": expected}));
    } else {
        node.record(&format!("{name}-engine"), &expected);
        assert_eq!(contract_backed_gate(&committed.evidence).unwrap().len(), expected_ops);
        for (i, key) in committed.op_ids.iter().enumerate() {
            let op = orchestrator.prepared_op(key).unwrap();
            let mut evidence = port.operation_evidence(key).unwrap();
            assert_eq!(evidence["ordinal"], (ordinal_before + i as u64 + 1).to_string());
            assert_eq!(evidence["receiptStatus"], "0x1");
            evidence["operation"] = op.to_json();
            evidence["engineStateDigest"] = expected["stateDigest"].clone();
            node.record(&format!("{name}-op-{}", i+1), &evidence);
        }
    }
    committed.output
}

#[test]
fn live_engine_swaps_shocks_and_economic_rejections() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("engine") else { return; };
    let base = p20_genesis_request().unwrap();
    let min = (40_000_000_u128 * 1000).div_ceil(997 * 3999);
    let target = 10_u128;
    let target_input = ((40_000_000 + min) * 1000 * target).div_ceil(997 * (3999 - target));
    let padded = target_input + target_input / 20;
    let first = turn_request(&base, None, &[vec![swap("RAW", "buy", min, 1),
        swap("PART", "buy", 1_000_000, 1), swap("RAW", "buy", padded, target)]], None);
    let (port, start, schedule, _, _) = node.deploy("engine", 801, &first, &[], &[(2,true,10),(3,false,10)]);
    let tmp = TempDir::new("c4b-live-engine");
    let mut orch = orchestrator(&port, start, schedule, &tmp);
    let one = compare_turn(&node, "minimum-max-and-padded-buy", &port, &mut orch, &first);
    assert_eq!(count_events(&one, "SWAP_EXECUTED"), 3);
    let two = turn_request(&base, Some(&one), &[vec![swap("RAW","sell",5,0),swap("PART","sell",7,0)]], Some(("inject",10)));
    let two = compare_turn(&node, "injection-and-raw-part-sells", &port, &mut orch, &two);
    assert_eq!(count_events(&two, "SWAP_EXECUTED"), 2);
    let three = turn_request(&base, Some(&two), &[vec![swap("RAW","buy",100_400,1),swap("RAW","buy",150_000,1)]], Some(("drain",10)));
    let three = compare_turn(&node, "drain-and-repeated-swaps", &port, &mut orch, &three);
    assert_eq!(count_events(&three, "SWAP_EXECUTED"), 2);
    let raw = Reserves::from_json(&three["state"]["pools"]["RAW"]).unwrap();
    let one_under = (raw.mgc * 1000 * target).div_ceil(997 * (raw.qty - target)) - 1;
    let four = turn_request(&base, Some(&three), &[
        vec![swap("RAW","sell",81,u128::MAX / 8),swap("RAW","buy",1_000_001,0),swap("RAW","buy",one_under,target)],
        vec![swap("RAW","sell",1,80)]
    ], None);
    let four = compare_turn(&node, "economic-rejections-without-tx", &port, &mut orch, &four);
    let codes: Vec<_> = four["events"].as_array().unwrap().iter().filter(|event| event["type"] == "ACTION_REJECTED")
        .map(|event| event["payload"]["code"].as_str().unwrap()).collect();
    for code in ["QTY_CAP", "INPUT_CAP", "SLIPPAGE", "INSUFFICIENT_BALANCE"] {
        assert!(codes.contains(&code), "{codes:?}");
    }
    assert_eq!(fee_transfers(&four), 4);
    orch.finish().unwrap();
}

fn external_op(port: &AnvilPort, schedule: &ShockSchedule, request: &Value) -> MarketOperation {
    let turn = request["scenarioContext"]["turn"].as_str().unwrap().parse().unwrap();
    let raw = Reserves::from_json(&request["prevState"]["pools"]["RAW"]).unwrap();
    let plan = TurnPlan::new(turn, native(request)).unwrap();
    derive_operations_from(&plan, schedule.scheduled(turn), port.identity(), port.last_ordinal().unwrap(), raw.mgc)
        .unwrap().remove(0)
}

fn submit_external(node: &Node, name: &str, port: &AnvilPort, schedule: &ShockSchedule, op: &MarketOperation, status: u8) {
    let before = port.backing().unwrap();
    let call = ExecutionCall::for_operation(port.identity(), schedule, op, port.head_block().unwrap() + 16).unwrap();
    let signed = port.sign(op, &call).unwrap();
    port.broadcast(&signed, op).unwrap();
    let receipt: Value = serde_json::from_str(&node.cast(&["receipt", &hex32(&signed.tx_hash), "--json"])).unwrap();
    assert_eq!(receipt["status"], format!("0x{status:x}"));
    node.record(name, &json!({"logicalKey": op.id.hex(), "payloadCommitment": hex32(&op.payload_commitment),
        "ordinal": op.ordinal.to_string(), "txHash": hex32(&signed.tx_hash), "receiptStatus": receipt["status"],
        "receipt": receipt, "events": receipt["logs"], "pre": before, "post": port.backing().unwrap()}));
}

fn history_to_raw_ceiling(base: &Value) -> (Vec<Value>, Value, Vec<(u32, bool, u64)>) {
    let mut history = Vec::new();
    let mut last = None;
    let mut entries = Vec::new();
    for turn in 1..=30 {
        let intents = if turn == 1 { vec![vec![swap("RAW", "buy", 100_400, 1)]] } else { vec![] };
        let request = turn_request(base, last.as_ref(), &intents, Some(("inject", 10)));
        let out = native(&request);
        history.push(request);
        entries.push((turn, true, 10));
        if out["state"]["pools"]["RAW"]["reserveQty"] == "16000" { return (history, out, entries); }
        last = Some(out);
    }
    panic!("native injection history did not reach the RAW ceiling");
}

#[test]
fn live_later_first_turn_zero_realized_consecutive_shocks_and_duplicate_revert() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("later-first-turn") else { return; };
    let base = p20_genesis_request().unwrap();
    let (history, prior, mut entries) = history_to_raw_ceiling(&base);
    let first_turn = history.len() as u32 + 1;
    let first = turn_request(&base, Some(&prior), &[vec![swap("RAW", "sell", 1, 0)]], Some(("inject", 10)));
    entries.extend([(first_turn, true, 10), (first_turn + 1, true, 10)]);
    let (port, start, schedule, _, _) = node.deploy("later", 802, &first, &history, &entries);
    assert!(first_turn > 1);
    let tmp = TempDir::new("c4b-later");
    let mut orch = orchestrator(&port, start.clone(), schedule.clone(), &tmp);
    let first_request = first;
    let first = compare_turn(&node, "zero-injection-and-reserve-bound", &port, &mut orch, &first_request);
    assert_eq!(count_events(&first, "SWAP_EXECUTED"), 0);
    assert_eq!(count_events(&first, "SHOCK_APPLIED"), 1);
    assert!(first["events"].as_array().unwrap().iter().any(|event|
        event["type"] == "SHOCK_APPLIED" && event["payload"]["realizedQty"] == "0"));
    assert!(first["events"].as_array().unwrap().iter().any(|event|
        event["type"] == "ACTION_REJECTED" && event["payload"]["code"] == "RESERVE_BOUND"));

    let shock_id = logical_shock_id(port.identity(), first_turn, &port.identity().pool(Pool::Raw).pool_id);
    let mut duplicate = orch.prepared_op(&shock_id).unwrap();
    duplicate.ordinal += 1;
    let call = ExecutionCall::for_operation(port.identity(), &schedule, &duplicate, port.head_block().unwrap() + 16).unwrap();
    assert_eq!(port.preflight(&duplicate, &call).unwrap(), Preflight::Reverted { selector: "DuplicateShock".into() });
    submit_external(&node, "duplicate-shock-reverted", &port, &schedule, &duplicate, 0);
    assert_eq!(port.last_ordinal().unwrap(), 1);
    let second = turn_request(&base, Some(&first), &[], Some(("inject", 10)));
    let second = compare_turn(&node, "consecutive-zero-injection", &port, &mut orch, &second);
    let only_bound = turn_request(&base, Some(&second), &[vec![swap("RAW", "sell", 1, 0)]], None);
    let rejected = compare_turn(&node, "reserve-bound-without-transaction", &port, &mut orch, &only_bound);
    assert!(rejected["events"].as_array().unwrap().iter().any(|event|
        event["type"] == "ACTION_REJECTED" && event["payload"]["code"] == "RESERVE_BOUND"));
    assert_eq!(orch.finish().unwrap().shock_logs, 2);
    let fresh = TempDir::new("c4b-duplicate-slot");
    let mut recreated = orchestrator(&port, start, schedule, &fresh);
    let before = port.head_block().unwrap();
    let error = recreated.run_turn(&first_request).unwrap_err();
    assert!(matches!(error, SettleError::Quarantined { reason: QuarantineReason::UnjournaledSubmission, .. }));
    assert_eq!(port.head_block().unwrap(), before);
    node.record("duplicate-slot-refused-before-signing", &json!({"logicalKey": shock_id.hex(),
        "txHash": null, "headBefore": before, "headAfter": port.head_block().unwrap(), "error": error.to_string()}));
}

#[test]
fn live_later_first_turn_requires_verified_engine_start_for_every_constructor_and_policy() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("cp5-engine-start") else { return; };
    let base = p20_genesis_request().unwrap();
    let first = turn_request(&base, Some(&native(&base)), &[], None);
    let (port, start, schedule, _, _) = node.deploy("cp5-engine-start", 855, &first, &[base], &[]);
    assert_eq!(port.identity().first_turn, 2);
    let mut forged = first.clone();
    forged["prevState"]["seats"][0]["cashMgc"] = json!("20000000");
    forged["prevState"]["seats"][1]["cashMgc"] = json!("0");
    assert_ne!(first["prevState"], forged["prevState"]);
    assert_eq!(first["prevState"]["pools"], forged["prevState"]["pools"]);
    assert!(EngineStart::verify(port.identity(), &schedule, 1..=60,
        &[p20_genesis_request().unwrap()], &forged).is_err());

    let tmp = TempDir::new("cp5-engine-start-resume");
    drop(orchestrator(&port, start.clone(), schedule.clone(), &tmp));
    let mut accepted = Vec::new();
    for policy in [ProvenancePolicy::RequireChain, ProvenancePolicy::AllowTestDouble] {
        let without_proof = |tmp: &TempDir| Config { policy, engine_start: None,
            ..live_config(&port, start.clone(), schedule.clone(), tmp) };
        for (name, result) in [
            ("create", Orchestrator::create(without_proof(&TempDir::new("cp5-engine-create")), port.clone())),
            ("resume", Orchestrator::resume(without_proof(&tmp), port.clone())),
            ("new_for_tests", Orchestrator::new_for_tests(without_proof(&TempDir::new("cp5-engine-fixture")), port.clone())),
        ] {
            match result {
                Ok(_) => accepted.push((name, policy)),
                Err(SettleError::ExecutionAuthorization(detail)) =>
                    assert!(detail.contains("verified Engine start"), "{name}/{policy:?}: {detail}"),
                Err(other) => panic!("{name}/{policy:?}: {other:?}"),
            }
        }
    }
    assert!(accepted.is_empty(), "chain orchestrators accepted without verified EngineStart: {accepted:?}");
    for legacy_fixture_constructor in [false, true] {
        let fixture = TempDir::new("cp5-verified-start-fixture");
        let cfg = Config { policy: ProvenancePolicy::AllowTestDouble,
            ..live_config(&port, start.clone(), schedule.clone(), &fixture) };
        let result = if legacy_fixture_constructor { Orchestrator::new_for_tests(cfg, port.clone()) }
            else { Orchestrator::create(cfg, port.clone()) };
        assert!(matches!(result, Err(SettleError::ExecutionAuthorization(ref detail))
            if detail.contains("fixture execution requires a test-double port")));
    }
    assert_eq!(port.last_ordinal().unwrap(), 0);
}

#[test]
fn live_missing_foundry_requires_an_explicit_skip_opt_out() {
    let child = |opt_out: Option<&str>| {
        let bin = TempDir::new("cp5-missing-foundry");
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "live_pending_transaction_is_outcome_unknown_and_keeps_the_ledger_uncommitted"])
            .env("U2_FOUNDRY_BIN", bin.path().join("absent"))
            .env_remove("U2_ALLOW_SKIP_LIVE");
        if let Some(value) = opt_out { command.env("U2_ALLOW_SKIP_LIVE", value); }
        let output = command.output().unwrap();
        let diagnostics = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        (output.status, diagnostics)
    };
    let (status, diagnostics) = child(None);
    assert!(!status.success(), "missing Foundry passed without opt-out:\n{diagnostics}");
    assert!(diagnostics.contains("Anvil not found"), "{diagnostics}");
    let (status, diagnostics) = child(Some("1"));
    assert!(status.success() && diagnostics.contains("NON-PASS"), "{status}: {diagnostics}");
}

#[test]
fn live_refuses_missing_early_and_late_out_of_order_shocks_and_unjournaled_ordinals() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("shock-order") else { return; };
    let base = p20_genesis_request().unwrap();
    let (history, prior, entries) = history_to_raw_ceiling(&base);
    let turn = history.len() as u32 + 1;
    let init = turn_request(&base, Some(&prior), &[vec![swap("RAW","buy",100_400,1)]], Some(("inject",10)));
    let future = turn_request(&base, Some(&native(&turn_request(&base, Some(&prior), &[], Some(("inject",10))))),
        &[], Some(("inject",10)));
    let mut both = entries.clone();
    both.extend([(turn,true,10),(turn+1,true,10)]);
    let (port, start, schedule, _, _) = node.deploy("shock-order", 803, &init, &history, &both);

    let missing = turn_request(&base, Some(&prior), &[vec![swap("RAW","buy",100_400,1)]], None);
    let tmp = TempDir::new("c4b-missing");
    let mut missing_orch = orchestrator(&port, start.clone(), schedule.clone(), &tmp);
    let (before, ordinal_before) = (port.head_block().unwrap(), port.last_ordinal().unwrap());
    let error = missing_orch.run_turn(&missing).unwrap_err();
    assert!(matches!(error, SettleError::Quarantined { reason: QuarantineReason::ShockGateFailed, ref detail, .. }
        if detail == "MissingShock"), "{error:?}");
    assert_eq!((port.head_block().unwrap(), port.last_ordinal().unwrap()), (before, ordinal_before));
    node.record("missing-shock-refused", &json!({"error": error.to_string(), "head": before, "ordinal": ordinal_before, "txHash": null}));

    let tmp = TempDir::new("c4b-order");
    let cfg = || Config { mode: MarketMode::UniswapV4Local, policy: ProvenancePolicy::RequireChain,
        first_turn: turn, identity: port.identity().clone(), schedule: schedule.clone(),
        root: tmp.path().to_path_buf(), engine_start: Some(start.clone()) };
    drop(Orchestrator::create(cfg(), port.clone()).unwrap());
    let early = external_op(&port, &schedule, &future);
    submit_external(&node, "early-future-shock-mined", &port, &schedule, &early, 1);
    assert_eq!(port.last_ordinal().unwrap(), 1);
    let head = port.head_block().unwrap();
    let resumed = Orchestrator::resume(cfg(), port.clone());
    assert!(matches!(&resumed, Err(SettleError::Quarantined { reason: QuarantineReason::UnjournaledSubmission, .. })));
    node.record("early-shock-refused-on-resume", &json!({"txHash": null, "head": head, "ordinal": 1, "error": resumed.err().unwrap().to_string()}));
    assert_eq!((port.head_block().unwrap(), port.last_ordinal().unwrap()), (head, 1));

    let early_tmp = TempDir::new("cp5-live-early-gate");
    let mut early_orch = orchestrator(&port, start.clone(), schedule.clone(), &early_tmp);
    let refused_early = early_orch.run_turn(&init).unwrap_err();
    assert!(matches!(refused_early, SettleError::Quarantined {
        reason: QuarantineReason::ShockGateFailed, ref detail, ..
    } if detail == &format!("Unscheduled {{ turn: {} }}", turn + 1)), "{refused_early:?}");
    assert_eq!((port.head_block().unwrap(), port.last_ordinal().unwrap()), (head, 1));
    assert_eq!(port.last_ordinal().unwrap(), 1);
    node.record("early-shock-refused-before-signing", &json!({
        "txHash": null, "head": head, "ordinal": 1, "error": refused_early.to_string()
    }));

    // Execute the earlier Turn's still-unused slot after the future slot succeeds.
    let late = external_op(&port, &schedule, &init);
    submit_external(&node, "late-earlier-shock-mined", &port, &schedule, &late, 1);
    let logs = port.shock_logs(turn..turn + 2).unwrap();
    assert_eq!(logs.iter().map(|log| log.turn).collect::<Vec<_>>(), [turn + 1, turn]);
    assert!(matches!(market_settlement::shocks::gate_g3_finish(&schedule.window(turn, turn+1), &logs),
        Err(market_settlement::shocks::ShockGateError::OutOfOrder { .. })));
    let tmp = TempDir::new("c4b-out-of-order");
    let mut orch = orchestrator(&port, start, schedule, &tmp);
    let (before, ordinal_before) = (port.head_block().unwrap(), port.last_ordinal().unwrap());
    let refused = orch.run_turn(&init).unwrap_err();
    assert!(matches!(refused, SettleError::Quarantined { .. }));
    assert!(matches!(refused, SettleError::Quarantined {
        reason: QuarantineReason::ChainViewInconsistent, ref detail, ..
    } if detail.contains("mined calldata or signer differs from the authorized operation")), "{refused:?}");
    assert_eq!((port.head_block().unwrap(), port.last_ordinal().unwrap()), (before, ordinal_before));
    node.record("late-out-of-order-refused", &json!({"txHash": null, "head": before, "ordinal": ordinal_before,
        "positions": logs.iter().map(|log| log.position.to_string()).collect::<Vec<_>>(), "error": refused.to_string()}));
    let report = include_str!("../../../../docs/integrations/uniswap/U2_INTEGRATION_PARITY_REPORT.md");
    assert!(report.contains("ChainViewInconsistent (mined calldata or signer differs from the authorized operation)"),
        "the parity report must attribute the live orchestrator refusal to the observed reason");
}

#[test]
fn live_insufficient_capital_and_no_fee_cash_preserve_native_accounting() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("cash-and-fees") else { return; };
    let base = p20_genesis_request().unwrap();
    let mut prior = None;
    let mut history = Vec::new();
    for _ in 0..3 {
        let req = turn_request(&base, prior.as_ref(), &[vec![swap("PART","buy",1_000_000,1); 3]], None);
        let output = native(&req);
        assert_eq!(count_events(&output, "SWAP_EXECUTED"), 3);
        history.push(req);
        prior = Some(output);
    }
    let previous = prior.unwrap();
    let cash = dec(&previous["state"]["seats"][0]["cashMgc"]).unwrap();
    let candidate = |input| {
        let request = turn_request(&base, Some(&previous), &[vec![swap("PART","buy",input,1)]], None);
        let output = native(&request);
        (request, output)
    };
    let mut low = cash / 2;
    let mut high = cash - 1000;
    while low < high {
        let mid = (low + high).div_ceil(2);
        let (_, trial) = candidate(mid);
        if dec(&trial["state"]["seats"][0]["cashMgc"]).unwrap() >= 2000 { low = mid; } else { high = mid - 1; }
    }
    let (last_req, last) = candidate(low);
    let starting_cash = dec(&last["state"]["seats"][0]["cashMgc"]).unwrap();
    assert!((2000..3000).contains(&starting_cash), "cash fixture {starting_cash}");
    history.push(last_req);
    let first = turn_request(&base, Some(&last), &[vec![
        swap("RAW","buy",50_000,0), swap("RAW","sell",1,80), swap("RAW","buy",1,0),
    ]], None);
    let (port, start, schedule, _, _) = node.deploy("fees", 804, &first, &history, &[]);
    let tmp = TempDir::new("c4b-fees");
    let mut orch = orchestrator(&port, start, schedule, &tmp);
    let output = compare_turn(&node, "insufficient-and-no-fee-cash", &port, &mut orch, &first);
    let codes: Vec<_> = output["events"].as_array().unwrap().iter().filter(|event| event["type"] == "ACTION_REJECTED")
        .map(|event| event["payload"]["code"].as_str().unwrap()).collect();
    assert_eq!(codes, ["INSUFFICIENT_BALANCE", "INSUFFICIENT_BALANCE", "NO_FEE_CASH"]);
    assert_eq!(fee_transfers(&output), 2);
    orch.finish().unwrap();
}

fn governance_tx(node: &Node, name: &str, to: &str, input: &str, sender: &str, status: u8) {
    let call = json!({"to": to, "from": sender, "data": input, "gas": "0x2dc6c0"}).to_string();
    let result: Value = serde_json::from_str(&node.cast(&["rpc", "eth_sendTransaction", &call])).unwrap();
    let hash = result.as_str().unwrap();
    let receipt: Value = serde_json::from_str(&node.cast(&["receipt", hash, "--json"])).unwrap();
    assert_eq!(receipt["status"], format!("0x{status:x}"));
    node.record(name, &json!({"sentBy": sender, "to": to, "txHash": hash, "receiptStatus": receipt["status"],
        "events": receipt["logs"], "receipt": receipt}));
}

#[test]
fn live_authority_rejects_unauthorized_re_admission_and_port_refuses_altered_fenced_or_missing_binding() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("authorization") else { return; };
    let base = p20_genesis_request().unwrap();
    let (port, _, schedule, auth, manifest) = node.deploy("authorization", 805, &base, &[], &[]);
    let archive: Value = serde_json::from_slice(&fs::read(node.evidence.join("authorization-broadcast.json")).unwrap()).unwrap();
    let call = archive["transactions"].as_array().unwrap().iter()
        .find(|tx| tx["function"].as_str().is_some_and(|f| f.starts_with("admit("))).unwrap();
    let input = call["transaction"]["input"].as_str().unwrap();
    let authority = addr_hex(&port.identity().authority);
    let owner = manifest["owner"].as_str().unwrap();
    let operator = manifest["binding"]["swapOperator"].as_str().unwrap();
    governance_tx(&node, "unauthorized-admission", &authority, input, operator, 0);
    governance_tx(&node, "same-domain-re-admission", &authority, input, owner, 0);
    let mut redeploy: Value = serde_json::from_slice(&fs::read(node.project.join("script/u2-attempt.local.json")).unwrap()).unwrap();
    redeploy["matchIndex"] = json!(805);
    let before = port.head_block().unwrap();
    let (status, _, new_manifest) = node.forge_attempt("same-domain-redeployment", &redeploy);
    assert!(!status.success() && new_manifest.is_none());
    assert_eq!(port.head_block().unwrap(), before);
    node.record("same-domain-redeployment", &json!({"txHash": null, "forgeExit": status.code(),
        "attemptId": hex32(&port.identity().attempt_id), "matchDomain": hex32(&port.identity().match_domain),
        "headBefore": before, "headAfter": port.head_block().unwrap()}));
    let connect = |expected: DeploymentIdentity, auth: &AttemptAuthorization|
        AnvilPort::connect(node.port, node.bin.join(executable("cast")), expected, schedule.clone(), auth);
    for (name, field) in [("altered", "routesHash"), ("invalid-genesis", "rawGenesisQty")] {
        let mut changed = manifest.clone();
        changed["binding"][field] = if field == "routesHash" { json!(hex32(&[1;32])) } else { json!("3999") };
        let head = port.head_block().unwrap();
        let error = connect(deployment(&changed).unwrap(), &auth).err().expect("refusal");
        assert_eq!(port.head_block().unwrap(), head);
        node.record(name, &json!({"txHash": null, "head": head, "error": error.to_string()}));
    }
    let mut later = auth.clone();
    later.first_turn = 2;
    let error = connect(port.identity().clone(), &later).err().expect("invalid start rejected");
    node.record("unauthorized-first-turn", &json!({"txHash": null, "error": error.to_string()}));
    let mut missing_auth = auth.clone();
    missing_auth.match_index += 10_000;
    let mut missing = port.identity().binding().clone();
    let ty = typehashes();
    missing.logical_match_id = identity::logical_match_id(&ty, &missing_auth.season_id, missing_auth.stage, missing_auth.match_index);
    missing.attempt_id = identity::attempt_id(&ty, &missing.logical_match_id, 0);
    missing.match_domain = identity::match_domain(&ty, 31337, &missing.attempt_id, &missing.scenario_id, &missing.ruleset_sha256);
    let missing = DeploymentIdentity::new(missing, port.identity().seat_accounts().to_vec()).unwrap();
    let error = connect(missing, &missing_auth).err().expect("missing attempt rejected");
    node.record("missing-binding", &json!({"txHash": null, "error": error.to_string()}));

    // Deliberately force one native-invalid call through Anvil to exercise the real nested hook error decoder.
    let req = turn_request(&base, None, &[vec![swap("RAW","buy",100_400,1)]], None);
    let mut result = native(&req);
    for event in result["events"].as_array_mut().unwrap() {
        if event["type"] == "INTENT_COLLECTED" {
            event["payload"]["intent"]["minOut"] = json!("80");
        }
    }
    let plan = TurnPlan::new(1, result).unwrap();
    let operation = derive_operations(&plan, None, port.identity()).unwrap().remove(0);
    let probe = ExecutionCall::for_operation(port.identity(), &schedule, &operation, port.head_block().unwrap() + 16).unwrap();
    assert_eq!(port.preflight(&operation, &probe).unwrap(), Preflight::Reverted { selector: "SLIPPAGE".into() });
    submit_external(&node, "wrapped-slippage-transaction", &port, &schedule, &operation, 0);
    assert!(matches!(port.lookup(&operation.id).unwrap(),
        Lookup::Reverted(info) if info.selector.as_deref() == Some("SLIPPAGE") && info.proven_not_executable));
    let mut fence = keccak256(b"fence(bytes32,bytes32)")[..4].to_vec();
    fence.extend(identity::encode(&[port.identity().attempt_id, [0x52;32]]));
    governance_tx(&node, "owner-fences-attempt", &authority, &format!("0x{}", hex::encode(fence)), owner, 1);
    let error = connect(port.identity().clone(), &auth).err().expect("fenced attempt rejected");
    node.record("fenced-binding", &json!({"txHash": null, "error": error.to_string()}));
}

#[test]
fn live_pre_state_drift_fences_before_orchestrator_signs() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("reserve-drift") else { return; };
    let base = p20_genesis_request().unwrap();
    let first = turn_request(&base, None, &[vec![swap("RAW","buy",100_400,1)]], None);
    let (port, start, schedule, _, _) = node.deploy("drift", 806, &first, &[], &[(2,false,10)]);
    let future = turn_request(&base, Some(&native(&base)), &[], Some(("drain",10)));
    let early = external_op(&port, &schedule, &future);
    submit_external(&node, "future-drain-moves-reserves", &port, &schedule, &early, 1);
    assert_ne!(port.reserves(Pool::Raw).unwrap(), port.identity().genesis()[0]);
    let tmp = TempDir::new("c4b-drift");
    let mut orch = orchestrator(&port, start, schedule, &tmp);
    let (before, ordinal_before) = (port.head_block().unwrap(), port.last_ordinal().unwrap());
    let error = orch.run_turn(&first).unwrap_err();
    assert!(matches!(error, SettleError::Quarantined { reason: QuarantineReason::ReserveDivergence, ref detail, .. }
        if detail.starts_with("RAW chain ") && detail.contains("engine")), "{error:?}");
    assert_eq!((port.head_block().unwrap(), port.last_ordinal().unwrap()), (before, ordinal_before));
    node.record("wrong-pre-state-refused", &json!({"error": error.to_string(), "txHash": null,
        "headBefore": before, "headAfter": port.head_block().unwrap(),
        "ordinalBefore": ordinal_before, "ordinalAfter": port.last_ordinal().unwrap()}));
}

#[test]
fn live_pre_admission_rejects_duplicate_schedule_and_invalid_turn_or_genesis() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("admission-guards") else { return; };
    let sample: Value = serde_json::from_slice(&fs::read(node.project.join("script/u2-attempt.local.json")).unwrap()).unwrap();
    for (name, changes, reason) in [
        ("r3-duplicate-shocks", json!({"shockTurns":[1,1],"shockInject":[true,false],"shockMagnitudePercent":[10,10]}),
            "shock turns must be unique and ordered"),
        ("r4-outside-scenario", json!({"firstTurn":61}), "execution range"),
        ("r4-outside-authorized-range", json!({"firstTurn":1,"authorizedFirstTurn":2}), "execution range"),
        ("uint128-genesis-overflow", json!({"rawMgc":"340282366920938463463374607431768211456"}), "amount exceeds u128"),
        ("invalid-genesis-live-authority", json!({"rawQty":999}), "BadGenesis"),
    ] {
        let mut input = sample.clone();
        for (key, value) in changes.as_object().unwrap() { input[key] = value.clone(); }
        let before = node.cast(&["block-number"]);
        let (status, output, manifest) = node.forge_attempt(name, &input);
        assert!(!status.success() && manifest.is_none() && output.contains(reason), "{name}: {output}");
        assert_eq!(node.cast(&["block-number"]), before);
        node.record(name, &json!({"txHash": null, "preBlock": before, "postBlock": before,
            "forgeExit": status.code(), "reason": reason}));
    }
}

#[test]
fn live_pending_transaction_is_outcome_unknown_and_keeps_the_ledger_uncommitted() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("pending-outcome") else { return; };
    let base = p20_genesis_request().unwrap();
    let first = turn_request(&base, None, &[vec![swap("RAW","buy",100_400,1)]], None);
    let (port, start, schedule, _, _) = node.deploy("pending", 807, &first, &[], &[]);
    assert_eq!(node.cast(&["rpc", "anvil_setAutomine", "false"]), "null");
    let tmp = TempDir::new("c4b-pending");
    let mut orch = orchestrator(&port, start, schedule, &tmp);
    let before = port.head_block().unwrap();
    let error = orch.run_turn(&first).unwrap_err();
    assert_eq!(error.settlement_class(), Some(SettlementClass::OutcomeUnknown));
    assert_eq!(port.last_ordinal().unwrap(), 0);
    assert_eq!(port.head_block().unwrap(), before);
    assert!(live_checkpoint_paths(orch.journal().unwrap()).is_empty());
    let journal = orch.journal().unwrap();
    let id = journal.ops_of_turn(1)[0];
    assert!(matches!(port.lookup(&id).unwrap(), Lookup::Pending));
    let view = journal.op_view(&id).unwrap();
    let tx_hash = view.last_submitted.as_ref().unwrap()["txHash"].as_str().unwrap();
    let tx: Value = serde_json::from_str(&node.cast(&["rpc", "eth_getTransactionByHash", tx_hash])).unwrap();
    let receipt: Value = serde_json::from_str(&node.cast(&["rpc", "eth_getTransactionReceipt", tx_hash])).unwrap();
    assert!(receipt.is_null() && tx["blockHash"].is_null() && tx["hash"] == tx_hash);
    node.record("pending-outcome-unknown", &json!({"classification": SettlementClass::OutcomeUnknown.name(),
        "logicalKey": id.hex(), "payloadCommitment": view.op["payloadCommitment"], "ordinal": "1",
        "txHash": tx_hash, "transaction": tx, "receiptStatus": null, "headBefore": before,
        "headAfter": port.head_block().unwrap(), "ledgerCommitted": false}));
}

#[test]
fn live_expired_transaction_is_infrastructure_and_retries_the_same_ordinal() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("expiry") else { return; };
    let base = p20_genesis_request().unwrap();
    let request = turn_request(&base, None, &[vec![swap("RAW","buy",100_400,1)]], None);
    let (port, start, schedule, _, _) = node.deploy("expiry", 808, &request, &[], &[]);
    let tmp = TempDir::new("c4b-expiry");
    let mut orch = orchestrator(&port, start, schedule, &tmp);
    let cast = node.bin.join(executable("cast"));
    let rpc = node.rpc_url();
    orch.set_checkpoint(Box::new(move |event| {
        if event.point == MarketCheckpoint::BeforeBroadcast {
            let result = Command::new(&cast).args(["rpc", "anvil_mine", "0x11", "--rpc-url", &rpc]).output().unwrap();
            assert!(result.status.success(), "anvil_mine: {}", String::from_utf8_lossy(&result.stderr));
        }
        false
    }));
    let before = port.backing().unwrap();
    let error = orch.run_turn(&request).unwrap_err();
    assert_eq!(error.settlement_class(), Some(SettlementClass::InfrastructureFailure));
    assert_eq!(port.last_ordinal().unwrap(), 0);
    assert_eq!(port.backing().unwrap(), before);
    assert!(live_checkpoint_paths(orch.journal().unwrap()).is_empty());
    let journal = orch.journal().unwrap();
    let id = journal.ops_of_turn(1)[0];
    let view = journal.op_view(&id).unwrap();
    let old = view.last_submitted.as_ref().unwrap().clone();
    let failed: Value = serde_json::from_str(&node.cast(&["receipt", old["txHash"].as_str().unwrap(), "--json"])).unwrap();
    assert_eq!(failed["status"], "0x0");
    assert_eq!(view.last_body["revertSelector"], "Expired");
    node.record("expired-infrastructure-failure", &json!({"classification": SettlementClass::InfrastructureFailure.name(),
        "logicalKey": id.hex(), "payloadCommitment": view.op["payloadCommitment"], "ordinal": "1",
        "txHash": old["txHash"], "deadlineBlock": old["deadlineBlock"], "receiptStatus": failed["status"],
        "receipt": failed, "events": failed["logs"], "pre": before, "post": port.backing().unwrap()}));
    orch.set_checkpoint(Box::new(|_| false));
    compare_turn(&node, "expired-operation-retry", &port, &mut orch, &request);
    let view = orch.journal().unwrap().op_view(&id).unwrap();
    let new = view.last_submitted.as_ref().unwrap();
    assert_ne!(old["txHash"], new["txHash"]);
    assert!(new["deadlineBlock"].as_str().unwrap().parse::<u64>().unwrap()
        > old["deadlineBlock"].as_str().unwrap().parse::<u64>().unwrap());
    assert_eq!(port.last_ordinal().unwrap(), 1);
    orch.finish().unwrap();
}

fn live_checkpoint_paths(journal: &Journal) -> Vec<PathBuf> {
    match fs::read_dir(journal.dir().join("turn")) {
        Ok(entries) => entries.map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "checkpoint")).collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => panic!("read Turn checkpoints: {error}"),
    }
}
