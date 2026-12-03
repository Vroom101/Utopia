//! A bounded dispatch test through the same retail Runtime used by the host.
#[path = "../src/wave3/mod.rs"]
mod wave3;
mod support;

use std::time::Duration;
use std::path::PathBuf;

use agent_runtime::process::{AgentCommand, AgentProcess, ProcessConfig, Timeouts};
use serde_json::{Value, json};

fn launch(selector: &str) -> AgentProcess {
    // Cargo supplies the binary for this package's tests. An explicit binary override
    // instead exercises the exact exported artifact and must resolve as given.
    let path = std::env::var_os("AGENTCAPITAL_BIN_NATIVE_POLICY")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_native-policy")));
    assert!(path.is_absolute() && path.is_file(), "invalid native-policy executable {}", path.display());
    let mut command = AgentCommand::new(path).env("AGENTCAPITAL_CAL_POLICY", selector);
    if cfg!(windows) {
        command = command.inherit_env("SystemRoot");
    }
    let mut init = support::init_frame(0, 2);
    for key in ["schemaVersion", "type", "turn", "id"] {
        init.as_object_mut().unwrap().remove(key);
    }
    let mut config = ProcessConfig::retail(command, init);
    config.timeouts = Timeouts {
        init: Duration::from_secs(5),
        message: Duration::from_secs(2),
        turn: Duration::from_secs(5),
    };
    AgentProcess::spawn(config).unwrap()
}

#[test]
fn offline_selectors_deliver_distinct_policy_intents_through_the_retail_runtime() {
    let mut idle = launch("idle");
    let mut trader = launch("trader");
    assert_ne!(idle.pid(), trader.pid());
    let empty = support::Sim::new(1);
    let idle_first = idle.turn(1, &empty.o).unwrap();
    let trader_first = trader.turn(1, &empty.o).unwrap();
    for result in [&idle_first, &trader_first] {
        assert_eq!(result.output["failure"], Value::Null, "{}", result.output);
        assert_eq!(result.output["termination"], "WAIT");
        assert_eq!(result.output["hostFrames"][0]["type"], "INIT");
        assert_eq!(result.output["hostFrames"][1]["type"], "OBSERVATION");
        assert!(result.byte_counters.turn_bytes > 0);
    }
    assert_eq!(idle_first.accepted_frames.len(), 1);
    assert_eq!(trader_first.accepted_frames.len(), 2);
    let intent: Value = serde_json::from_str(&trader_first.accepted_frames[0]).unwrap();
    assert_eq!(intent["intent"], json!({"type":"build", "role":"Trader"}));
    let active = support::Sim::new(2).active("Trader", 1);
    let buy = trader.turn(2, &active.o).unwrap();
    let intent: Value = serde_json::from_str(&buy.accepted_frames[0]).unwrap();
    assert_eq!(intent["intent"]["pool"], "PART");
    let rejected = support::Sim::new(3).active("Trader", 1);
    let next = trader.turn(3, &rejected.o).unwrap();
    assert_eq!(next.output["failure"], Value::Null);
    for frame in next.accepted_frames {
        let frame: Value = serde_json::from_str(&frame).unwrap();
        assert_ne!(frame["intent"]["type"], "produce");
    }
    idle.finish();
    trader.finish();
}

#[test]
fn all_ordinary_selectors_have_distinct_traces_on_the_same_lawful_history() {
    let states = [
        support::Sim::new(1),
        support::Sim::new(2).pools((4_000, 40_000_000), (400, 60_000_000)),
        support::Sim::new(3).active("Producer", 1).active("Manufacturer", 1)
            .active("Trader", 1).inv(40, 24, 6).warehouse(6),
        support::Sim::new(4).active("Trader", 1).inv(0, 0, 10).warehouse(10),
    ];
    let selectors = ["idle", "buy_and_hold", "producer", "manufacturer", "trader", "adaptive"];
    let trace = |selector, seat, index: &str, seed: &str| {
        let mut init = support::init_frame(seat, 2);
        init["matchIndex"] = index.into();
        init["agentSeed"] = seed.into();
        let init = wave3::obs::parse_init(&init).unwrap();
        let policy = wave3::dispatch::spec(selector).unwrap().policy();
        let mut agent = wave3::agent::Agent::new(init, policy);
        states.iter().map(|s| agent.reply(&s.turn.to_string(), &s.o)).collect::<Vec<_>>()
    };
    let traces: Vec<_> = selectors.iter().map(|&s| {
        let first = trace(s, 0, "0", &"0".repeat(64));
        assert_eq!(first, trace(s, 5, "183", &"a".repeat(64)));
        first
    }).collect();
    for (index, a) in traces.iter().enumerate() {
        assert!(traces[index + 1..].iter().all(|b| a != b), "{}", selectors[index]);
    }
}
