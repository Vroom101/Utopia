//! Production tests: real `native-agent` child processes driven by the real agent-runtime host.

use std::time::{Duration, Instant};

use agent_runtime::process::{AgentCommand, AgentProcess, ProcessConfig, Timeouts};
use canonical_codec::{sha256_json, validate_json};
use serde_json::{Value, json};

const AGENT: &str = env!("CARGO_BIN_EXE_native-agent");

fn init(seat: &str) -> Value {
    let mut config: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/valid/runtime-message--init.json"
    ))
    .unwrap();
    for header in ["schemaVersion", "type", "turn", "id"] {
        config.as_object_mut().unwrap().remove(header);
    }
    config["seatId"] = json!(seat);
    config
}

fn command(fault: Option<&str>) -> AgentCommand {
    let mut command = AgentCommand::new(AGENT);
    if cfg!(windows) {
        command = command.inherit_env("SystemRoot");
    }
    if let Some(fault) = fault {
        command = command.env("AGENTCAPITAL_TEST_FAULT", fault);
    }
    command
}

fn config(seat: &str, fault: Option<&str>) -> ProcessConfig {
    let mut config = ProcessConfig::new(command(fault), init(seat));
    config.timeouts = Timeouts {
        init: Duration::from_secs(5),
        message: Duration::from_millis(1500),
        turn: Duration::from_secs(5),
    };
    config
}

fn observation() -> Value {
    let frame: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/valid/runtime-message--observation.json"
    ))
    .unwrap();
    frame["observation"].clone()
}

fn with_producer(mut observation: Value, raw: &str) -> Value {
    observation["activeFacilities"]["Producer"] = json!("1");
    observation["remainingCapacity"]["Producer"] = json!("40");
    observation["inventory"]["RAW"] = json!(raw);
    observation
}

fn intents(accepted: &[String]) -> Vec<Value> {
    accepted
        .iter()
        .map(|frame| serde_json::from_str::<Value>(frame).unwrap())
        .filter(|frame| frame["type"] == "INTENT")
        .map(|frame| frame["intent"].clone())
        .collect()
}

fn pid_alive(pid: u32) -> bool {
    use std::process::Command;
    if cfg!(windows) {
        let out = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
    } else {
        Command::new("kill").args(["-0", &pid.to_string()]).status().unwrap().success()
    }
}

#[test]
fn handshake_and_multi_turn_exchange_with_real_process() {
    let mut agent = AgentProcess::spawn(config("0", None)).unwrap();

    let t1 = agent.turn(1, &observation()).unwrap();
    assert_eq!(t1.output["failure"], Value::Null, "{}", t1.output);
    assert_eq!(t1.output["status"], "ACTIVE");
    assert_eq!(t1.output["termination"], "WAIT");
    assert_eq!(t1.output["hostFrames"][0]["type"], "INIT");
    assert_eq!(t1.output["hostFrames"][1]["type"], "OBSERVATION");
    assert_eq!(intents(&t1.accepted_frames), vec![json!({"type": "build", "role": "Producer"})]);
    for frame in &t1.accepted_frames {
        validate_json("runtime-message", frame.as_bytes()).unwrap();
    }
    let acks: Vec<_> = t1.output["hostFrames"].as_array().unwrap().iter()
        .filter(|f| f["type"] == "INTENT_ACK").collect();
    assert_eq!(acks.len(), 1);
    assert_eq!(acks[0]["result"]["status"], "ACCEPTED");
    assert_eq!(acks[0]["replyTo"], acks[0]["id"]);

    // The digest is that of the delivered Observation payload.
    let delivered = serde_json::to_vec(&t1.output["decodedObservation"]).unwrap();
    assert_eq!(t1.observation_sha256, Some(sha256_json("OBSERVATION", "observation", &delivered).unwrap()));

    let t2 = agent.turn(2, &with_producer(observation(), "0")).unwrap();
    assert_eq!(t2.output["failure"], Value::Null);
    assert_eq!(t2.output["hostFrames"][0]["type"], "OBSERVATION", "INIT only once");
    let produced = intents(&t2.accepted_frames);
    assert_eq!(produced, vec![json!({"type": "produce", "role": "Producer", "qty": "40"})]);

    let t3 = agent.turn(3, &with_producer(observation(), "40")).unwrap();
    let kinds: Vec<_> = intents(&t3.accepted_frames).iter().map(|i| i["type"].clone()).collect();
    assert_eq!(kinds, vec![json!("swap"), json!("produce")]);

    // Reply bytes are recorded as the byte counters the Match needs.
    let total: usize = [&t1, &t2, &t3].iter()
        .flat_map(|t| t.accepted_frames.iter()).map(String::len).sum();
    assert_eq!(t3.byte_counters.match_bytes as usize, total);
    assert_eq!(
        t3.byte_counters.turn_bytes as usize,
        t3.accepted_frames.iter().map(String::len).sum::<usize>()
    );

    let report = agent.finish();
    assert_eq!(report.exit_code, Some(0));
    assert!(!report.killed);
}

#[test]
fn real_timeout_is_observed_and_child_is_reaped() {
    let mut cfg = config("0", Some("sleep"));
    cfg.timeouts.message = Duration::from_millis(300);
    let mut agent = AgentProcess::spawn(cfg).unwrap();
    let pid = agent.pid();
    let started = Instant::now();
    let outcome = agent.turn(1, &observation()).unwrap();
    assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    assert!(started.elapsed() >= Duration::from_millis(300));
    assert_eq!(outcome.output["failure"], "TIMEOUT");
    assert_eq!(outcome.output["status"], "INACTIVE");
    assert_eq!(outcome.output["termination"], "FATAL");
    assert!(agent.has_exited(), "child must be killed and reaped");
    assert!(!pid_alive(pid));
}

#[test]
fn real_crash_is_observed() {
    let mut agent = AgentProcess::spawn(config("0", Some("crash"))).unwrap();
    let outcome = agent.turn(1, &observation()).unwrap();
    assert_eq!(outcome.output["failure"], "CRASH");
    assert_eq!(outcome.output["status"], "INACTIVE");
    assert!(agent.has_exited());
}

#[test]
fn real_malformed_reply_is_observed() {
    let mut agent = AgentProcess::spawn(config("0", Some("garbage"))).unwrap();
    let outcome = agent.turn(1, &observation()).unwrap();
    assert_eq!(outcome.output["failure"], "MALFORMED");
    assert_eq!(outcome.output["exceededLimit"], Value::Null);
    assert!(agent.has_exited());
}

#[test]
fn oversize_reply_is_a_message_bytes_violation() {
    let mut agent = AgentProcess::spawn(config("0", Some("oversize"))).unwrap();
    let outcome = agent.turn(1, &observation()).unwrap();
    assert_eq!(outcome.output["failure"], "MALFORMED");
    assert_eq!(outcome.output["exceededLimit"], "MESSAGE_BYTES");
    assert!(agent.has_exited());
}

#[test]
fn repeated_protocol_violations_end_participation() {
    let mut agent = AgentProcess::spawn(config("0", Some("violation"))).unwrap();
    let outcome = agent.turn(1, &observation()).unwrap();
    assert_eq!(outcome.output["failure"], "PROTOCOL_VIOLATION");
    assert!(agent.has_exited());
}

#[test]
fn same_observations_give_identical_reply_bytes_across_runs() {
    fn run() -> Vec<String> {
        let mut agent = AgentProcess::spawn(config("2", None)).unwrap();
        let mut replies = Vec::new();
        for (turn, obs) in [
            (1u16, observation()),
            (2, {
                let mut o = observation();
                o["activeFacilities"]["Trader"] = json!("1");
                o["remainingCapacity"]["Trader"] = json!("10");
                o
            }),
        ] {
            replies.extend(agent.turn(turn, &obs).unwrap().accepted_frames);
        }
        agent.finish();
        replies
    }
    let first = run();
    assert!(first.len() >= 3, "{first:?}");
    assert_eq!(first, run());
}

#[test]
fn environment_is_cleared_except_for_the_allow_list() {
    let probe = |allow: bool| {
        let mut command = AgentCommand::new(AGENT).env("AGENTCAPITAL_TEST_FAULT", "envprobe");
        if cfg!(windows) {
            command = command.inherit_env("SystemRoot");
        }
        if allow {
            command = command.inherit_env("PATH");
        }
        let mut cfg = config("0", None);
        cfg.command = command;
        let mut agent = AgentProcess::spawn(cfg).unwrap();
        let outcome = agent.turn(1, &observation()).unwrap();
        outcome.accepted_frames[0].clone()
    };
    assert!(probe(true).contains("\"id\":\"101\""));
    assert!(probe(false).contains("\"id\":\"102\""));
}

#[test]
fn nonzero_exit_at_shutdown_is_reported() {
    let mut agent = AgentProcess::spawn(config("0", Some("badexit"))).unwrap();
    agent.turn(1, &observation()).unwrap();
    let report = agent.finish();
    assert_eq!(report.exit_code, Some(7));
}

#[test]
fn dropping_the_handle_kills_the_child() {
    let agent = AgentProcess::spawn(config("0", Some("sleep"))).unwrap();
    let pid = agent.pid();
    assert!(pid_alive(pid));
    drop(agent);
    assert!(!pid_alive(pid));
}

#[test]
fn missing_program_is_a_spawn_error() {
    let cfg = ProcessConfig::new(AgentCommand::new("definitely-not-a-real-agent-binary"), init("0"));
    assert!(AgentProcess::spawn(cfg).is_err());
}

#[test]
fn inactive_seat_is_skipped_without_delivery() {
    let mut agent = AgentProcess::spawn(config("0", None)).unwrap();
    let mut obs = observation();
    obs["seatStatuses"][0] = json!("INACTIVE");
    let outcome = agent.turn(1, &obs).unwrap();
    assert_eq!(outcome.output["termination"], "SKIPPED");
    assert_eq!(outcome.observation_sha256, None);
    assert!(outcome.accepted_frames.is_empty());
}

fn kinds(accepted: &[String]) -> Vec<String> {
    intents(accepted).iter().map(|i| i["type"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn manufacturer_buys_inputs_produces_and_sells_parts() {
    let mut agent = AgentProcess::spawn(config("1", None)).unwrap();
    let t1 = agent.turn(1, &observation()).unwrap();
    assert_eq!(intents(&t1.accepted_frames), vec![json!({"type": "build", "role": "Manufacturer"})]);
    let mut obs = observation();
    obs["activeFacilities"]["Manufacturer"] = json!("1");
    obs["remainingCapacity"]["Manufacturer"] = json!("20");
    obs["inventory"]["PART"] = json!("20");
    let t2 = agent.turn(2, &obs).unwrap();
    assert_eq!(t2.output["failure"], Value::Null);
    assert_eq!(kinds(&t2.accepted_frames), ["swap", "swap", "produce"]);
    let swaps = intents(&t2.accepted_frames);
    assert_eq!((swaps[0]["pool"].as_str(), swaps[0]["direction"].as_str()), (Some("PART"), Some("sell")));
    assert_eq!((swaps[1]["pool"].as_str(), swaps[1]["direction"].as_str()), (Some("RAW"), Some("buy")));
    assert_eq!(swaps[1]["minOut"], "40");
    for frame in &t2.accepted_frames {
        validate_json("runtime-message", frame.as_bytes()).unwrap();
    }
}

#[test]
fn trader_buys_parts_produces_goods_and_offers_them() {
    let mut agent = AgentProcess::spawn(config("2", None)).unwrap();
    let mut obs = observation();
    obs["activeFacilities"]["Trader"] = json!("1");
    obs["remainingCapacity"]["Trader"] = json!("10");
    obs["inventory"]["GOODS"] = json!("10");
    let t = agent.turn(5, &obs).unwrap();
    assert_eq!(t.output["failure"], Value::Null);
    assert_eq!(kinds(&t.accepted_frames), ["offer_goods", "swap", "produce"]);
    let offer = &intents(&t.accepted_frames)[0];
    let ask: u128 = offer["askMgc"].as_str().unwrap().parse().unwrap();
    assert!((20_000..=200_000).contains(&ask) && ask % 1000 == 0, "{offer}");
}

#[test]
fn unprofitable_or_finished_game_passes_or_liquidates() {
    let mut agent = AgentProcess::spawn(config("0", None)).unwrap();
    let mut obs = with_producer(observation(), "0");
    obs["pools"]["RAW"]["reserveMgc"] = json!("20000000"); // spot 5 GC, below the 8 GC recipe fee
    let t = agent.turn(5, &obs).unwrap();
    // Only the (affordable) second facility: nothing is produced or traded at a loss.
    assert_eq!(kinds(&t.accepted_frames), ["build"]);
    assert_eq!(t.output["termination"], "WAIT");
    let late = agent.turn(58, &with_producer(observation(), "30")).unwrap();
    assert_eq!(kinds(&late.accepted_frames), ["swap"], "liquidate, start nothing that cannot finish");
}
