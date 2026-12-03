//! Production tests through the real `match-runner`, `native-agent`, `verifier` binaries and the
//! real viewer harness. Nothing here is canned: every assertion reads evidence from a real run.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};

use common::*;
use serde_json::{Value, json};

const STARTING_CASH: i128 = 10_000_000;

fn count(events: &[Value], kind: &str) -> usize {
    events.iter().filter(|event| event["type"] == kind).count()
}

fn ruleset() -> Value {
    json(&workspace_root().join("tests/schema/fixtures/valid/ruleset--candidate.json"))
}

fn n(value: &Value) -> i128 {
    value.as_str().unwrap().parse().unwrap()
}

/// Slice 1: all 60 Turns with six real native Agent processes, recorded as an ordered trace.
#[test]
fn six_real_agents_play_sixty_turns_and_record_the_trace() {
    let run = honest();
    for index in 0..3 {
        let events = trace_events(run, index);
        assert_eq!(events[0]["type"], "MATCH_START");
        assert_eq!(events.last().unwrap()["type"], "MATCH_END");
        assert_eq!(count(&events, "TURN_STATE_DIGEST"), 60, "match {index}");
        assert_eq!(count(&events, "RUNTIME_FAILURE"), 0, "match {index}");
        for seat in 0..6 {
            let seat = seat.to_string();
            let is_seat = |event: &Value| event["payload"]["seat"] == seat;
            // Bankruptcy occurs after collection. The Seat plays that Turn, then stops.
            let played_through = events.iter().find(|event| event["type"] == "BANKRUPTCY" && is_seat(event))
                .map_or(60, |event| n(&event["turn"]));
            for kind in ["OBSERVATION_ISSUED", "WAIT_RECEIVED"] {
                let turns: Vec<_> = events.iter().filter(|event| event["type"] == kind && is_seat(event))
                    .map(|event| n(&event["turn"])).collect();
                assert_eq!(turns, (1..=played_through).collect::<Vec<_>>(), "match {index} Seat {seat} {kind}");
            }
        }
        assert_eq!(count(&events, "REGIME_UPDATED"), 60);
        for (position, event) in events.iter().enumerate() {
            assert_eq!(event["sequence"], (position + 1).to_string());
        }
        let turns: Vec<u32> = events.iter().map(|event| event["turn"].as_str().unwrap().parse().unwrap()).collect();
        assert!(turns.windows(2).all(|pair| pair[0] <= pair[1]), "Turns never decrease");
        assert_eq!(*turns.last().unwrap(), 60);
    }
}

/// The Agents are real OS processes: six distinct live pids per Match, none the runner's own, every
/// child reaped, and the executable that ran is the one the provenance sidecars hash.
#[test]
fn agents_are_real_operating_system_processes() {
    let run = honest();
    let summary = json(&run.join("run-summary.json"));
    let mut all = std::collections::BTreeSet::new();
    for played in summary["matches"].as_array().unwrap() {
        let pids: Vec<u64> = played["seats"].as_array().unwrap().iter().map(|seat| seat["pid"].as_u64().unwrap()).collect();
        assert_eq!(pids.iter().collect::<std::collections::BTreeSet<_>>().len(), 6, "six distinct pids");
        all.extend(pids);
        for seat in played["seats"].as_array().unwrap() {
            assert_eq!(seat["finalStatus"], "ACTIVE");
            assert!(seat["acceptedFrames"].as_u64().unwrap() >= 60, "at least one frame per Turn");
            assert_eq!(seat["exitCode"], 0, "SHUTDOWN is honoured by a clean exit");
        }
    }
    assert_eq!(all.len(), 18, "every Match started fresh processes");
    assert!(!all.contains(&u64::from(std::process::id())));

    let exe = std::fs::read(&bins().agent).unwrap();
    let sha = hex::encode(canonical_codec::sha256_raw(&exe));
    let build = std::fs::read_dir(run.join("bundle/builds")).unwrap().next().unwrap().unwrap().path();
    assert_eq!(json(&build.join("native-build-provenance.json"))["executableSha256"], sha.as_str());
}

/// At least one real, non-trivial economic transition per role type, in every Match.
#[test]
fn every_role_type_performs_real_economic_transitions() {
    let run = honest();
    for index in 0..3 {
        let events = trace_events(run, index);
        let of = |seat: usize, kind: &str| -> Vec<&Value> {
            events.iter().filter(|event| event["type"] == kind && (event["payload"]["seat"] == seat.to_string()
                || event["payload"]["job"]["owner"] == seat.to_string())).collect()
        };
        for seat in 0..6usize {
            let role = ["Producer", "Manufacturer", "Trader"][seat % 3];
            assert!(!of(seat, "FACILITY_BUILT").is_empty(), "match {index} seat {seat} builds");
            assert!(!of(seat, "FACILITY_ACTIVATED").is_empty());
            let started: Vec<_> = of(seat, "JOB_STARTED");
            assert!(started.iter().all(|event| event["payload"]["job"]["role"] == role));
            assert!(started.len() >= 5, "match {index} seat {seat} ({role}) starts production");
            assert!(!of(seat, "JOB_COMPLETED").is_empty(), "match {index} seat {seat} completes jobs");
            let swaps: Vec<_> = of(seat, "SWAP_EXECUTED");
            let swapped = |pool: &str, direction: &str| swaps.iter().any(|event| event["payload"]["pool"] == pool
                && event["payload"]["direction"] == direction && n(&event["payload"]["amountOut"]) > 0);
            match role {
                "Producer" => assert!(swapped("RAW", "sell"), "Producer sells RAW into the AMM"),
                "Manufacturer" => assert!(swapped("RAW", "buy") && swapped("PART", "sell"), "Manufacturer buys RAW, sells PART"),
                _ => {
                    assert!(swapped("PART", "buy"), "Trader buys PART");
                    let fills = of(seat, "GOODS_FILLED");
                    assert!(!fills.is_empty(), "Trader sells GOODS to the NPC (seat {seat}, match {index})");
                    assert!(fills.iter().all(|fill| n(&fill["payload"]["paidMgc"]) == n(&fill["payload"]["qty"]) * n(&fill["payload"]["askMgc"])));
                }
            }
        }
        assert!(count(&events, "CHARGES_APPLIED") > 0, "mandatory charges are applied");
        assert!(count(&events, "DEMAND_DRAWN") == 60);
    }
}

/// Independent recomputation of every Seat's cash, inventory, salvage and profit from the trace.
fn recompute(events: &[Value], rules: &Value) -> Vec<(i128, i128)> {
    let mut cash = [STARTING_CASH; 6];
    let mut inventory = [[0i128; 3]; 6]; // RAW, PART, GOODS
    let resource = |name: &str| ["RAW", "PART", "GOODS"].iter().position(|r| *r == name).unwrap();
    let role_output = |name: &str| ["Producer", "Manufacturer", "Trader"].iter().position(|r| *r == name).unwrap();
    for event in events {
        let p = &event["payload"];
        match event["type"].as_str().unwrap() {
            "LEDGER_TRANSFER" => {
                let amount = n(&p["amountMgc"]);
                if p["from"]["kind"] == "AGENT" { cash[n(&p["from"]["seat"]) as usize] -= amount; }
                if p["to"]["kind"] == "AGENT" { cash[n(&p["to"]["seat"]) as usize] += amount; }
            }
            "SWAP_EXECUTED" => {
                let (seat, pool) = (n(&p["seat"]) as usize, resource(p["pool"].as_str().unwrap()));
                if p["direction"] == "buy" { inventory[seat][pool] += n(&p["amountOut"]); } else { inventory[seat][pool] -= n(&p["amountIn"]); }
            }
            "JOB_STARTED" => {
                let (seat, job) = (n(&p["seat"]) as usize, &p["job"]);
                inventory[seat][0] -= n(&job["inputsConsumed"]["RAW"]);
                inventory[seat][1] -= n(&job["inputsConsumed"]["PART"]);
            }
            "JOB_COMPLETED" => {
                let job = &p["job"];
                inventory[n(&job["owner"]) as usize][role_output(job["role"].as_str().unwrap())] += n(&job["quantity"]);
            }
            "GOODS_FILLED" => inventory[n(&p["seat"]) as usize][2] -= n(&p["qty"]),
            "RESOURCE_DESTROYED" if !p["reason"].as_str().unwrap().ends_with("WORK_IN_PROGRESS") => {
                inventory[n(&p["seat"]) as usize][resource(p["resource"].as_str().unwrap())] -= n(&p["qty"]);
            }
            _ => {}
        }
    }
    (0..6).map(|seat| {
        let salvage: i128 = ["RAW", "PART", "GOODS"].iter().enumerate()
            .map(|(i, name)| inventory[seat][i] * n(&rules["salvageMgc"][*name])).sum();
        (cash[seat], cash[seat] + salvage)
    }).collect()
}

/// Scores equal an independent recomputation from the trace: profit = (cash + salvage) - starting cash.
#[test]
fn final_scores_equal_an_independent_recomputation_from_the_trace() {
    let run = honest();
    let rules = ruleset();
    assert_eq!(n(&rules["match"]["startingCashMgc"]), STARTING_CASH);
    let summary = json(&run.join("run-summary.json"));
    let mut participant: BTreeMap<usize, i128> = BTreeMap::new();
    for index in 0..3 {
        let events = trace_events(run, index);
        let trace_end: Value = serde_json::from_str(std::fs::read_to_string(match_dir(run, index).join("trace.jsonl")).unwrap()
            .lines().last().unwrap()).unwrap();
        let marks = events.last().unwrap()["payload"]["finalMarks"].as_array().unwrap().clone();
        let recomputed = recompute(&events, &rules);
        for (seat, (cash, mark)) in recomputed.iter().enumerate() {
            assert_eq!(n(&marks[seat]["cashMgc"]), *cash, "match {index} seat {seat} cash");
            assert_eq!(n(&marks[seat]["finalMarkMgc"]), *mark, "match {index} seat {seat} final mark");
            assert_eq!(n(&marks[seat]["profitMgc"]), mark - STARTING_CASH, "match {index} seat {seat} profit");
            assert_eq!(n(&trace_end["terminalBalances"]["agents"][seat]), *cash, "terminal balance");
            assert_eq!(summary["matches"][index]["scores"][seat]["profitMgc"], marks[seat]["profitMgc"]);
        }
        // Conservation: Agents, NPC, pools and sinks still total the supply fixed at genesis.
        let t = &trace_end["terminalBalances"];
        let total: i128 = t["agents"].as_array().unwrap().iter().map(n).sum::<i128>() + n(&t["npcTreasuryMgc"])
            + n(&t["rawPoolMgc"]) + n(&t["partPoolMgc"]) + n(&t["FEE"]) + n(&t["FACILITY"]) + n(&t["RECIPE"]) + n(&t["SEIZURE"]);
        assert_eq!(total, 229_000_000, "supply conserved");
        participant.insert(n(&json(&match_dir(run, index).join("match-manifest.json"))["tierId"]) as usize, mark_profit(&marks[0]));
    }
    // The stage result carries the Submission's (Seat 0) profit per Tier.
    let result = json(&run.join("bundle/stages/qualification-result.json"));
    let tiers = &result["rankings"][0]["tierScores"];
    for (tier, name) in ["Constrained", "Standard", "Expanded"].iter().enumerate() {
        assert_eq!(n(&tiers[*name]), participant[&tier], "{name}");
    }
}

fn mark_profit(mark: &Value) -> i128 {
    n(&mark["profitMgc"])
}

fn base64_decode(text: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62, b'/' => 63, _ => panic!("not base64"),
    };
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(4) {
        let pad = chunk.iter().filter(|c| **c == b'=').count();
        let word = chunk.iter().filter(|c| **c != b'=').fold(0u32, |word, c| (word << 6) | u32::from(value(*c))) << (6 * pad);
        out.extend(&word.to_be_bytes()[1..4 - pad]);
    }
    out
}

fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.insert(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// Two independent runs (fresh processes, same definition) produce byte-identical evidence.
#[test]
fn two_runs_produce_byte_identical_bundles() {
    let first = honest();
    let second = scratch("determinism");
    let output = run_into(&second, &[]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let (a, b) = (tree(&first.join("bundle")), tree(&second.join("bundle")));
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    for (path, bytes) in &a {
        assert!(bytes == &b[path], "{path} differs between runs");
    }
    assert!(a.len() > 30);
    assert_eq!(std::fs::read(first.join("chain-evidence.json")).unwrap(), std::fs::read(second.join("chain-evidence.json")).unwrap());
    // The run summary alone differs: it carries the (non-deterministic) process ids.
    assert_ne!(json(&first.join("run-summary.json"))["matches"][0]["seats"][0]["pid"],
        json(&second.join("run-summary.json"))["matches"][0]["seats"][0]["pid"]);
    // A different Scenario changes the evidence.
    let other = scratch("scenario-1");
    let output = run_into(&other, &["--scenario", "1"]);
    assert!(output.status.success());
    assert_ne!(tree(&other.join("bundle"))["season-manifest.json"], a["season-manifest.json"]);
}

/// A crashing Agent (injected through the Agent's own fault hook) leaves that Seat INACTIVE and
/// the Match complete; the verifier accepts the recorded Runtime failure.
#[test]
fn a_crashing_agent_goes_inactive_and_the_match_completes() {
    let out = scratch("fault");
    let output = run_into(&out, &["--fault", "3=crash"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let summary = json(&out.join("run-summary.json"));
    for (index, played) in summary["matches"].as_array().unwrap().iter().enumerate() {
        let seat = &played["seats"][3];
        assert_eq!((seat["finalStatus"].as_str(), seat["failure"].as_str(), seat["failureTurn"].as_u64()),
            (Some("INACTIVE"), Some("CRASH"), Some(1)));
        assert!(played["seats"].as_array().unwrap().iter().enumerate().all(|(i, s)| i == 3 || s["finalStatus"] == "ACTIVE"));
        assert_trusted_failure(&out, index, &seat["failureEvidence"], "CRASH");
        assert_eq!(seat["failureEvidence"]["termination"]["killed"], false);
        assert_eq!(seat["failureEvidence"]["termination"]["exitCode"], 3);

        let events = trace_events(&out, index);
        assert_eq!(count(&events, "TURN_STATE_DIGEST"), 60, "the Match still runs all 60 Turns");
        assert_eq!(events.last().unwrap()["type"], "MATCH_END");
        let failures: Vec<_> = events.iter().filter(|event| event["type"] == "RUNTIME_FAILURE").collect();
        assert_eq!(failures.len(), 1);
        assert_eq!((failures[0]["payload"]["seat"].as_str(), failures[0]["payload"]["reason"].as_str(), failures[0]["turn"].as_str()),
            (Some("3"), Some("CRASH"), Some("1")));
        let for_seat = |kind: &str, seat: &str| events.iter().filter(|e| e["type"] == kind && e["payload"]["seat"] == seat).count();
        assert_eq!(for_seat("OBSERVATION_ISSUED", "3"), 1, "no Observation after the failure");
        assert_eq!(for_seat("WAIT_RECEIVED", "3"), 0);
        for seat in ["0", "1", "2", "4", "5"] {
            // Seats play every Turn unless the economy genuinely bankrupts them (bankruptcy lands in MANDATORY_CHARGES, so the Turn itself is played).
            let bankrupt = events.iter().find(|e| e["type"] == "BANKRUPTCY" && e["payload"]["seat"] == seat);
            let expected = bankrupt.map_or(60, |e| e["turn"].as_str().unwrap().parse::<usize>().unwrap());
            assert_eq!(for_seat("WAIT_RECEIVED", seat), expected, "match {index} seat {seat}");
        }
        // An INACTIVE Seat keeps its cash (no facilities, so no mandatory charges): profit 0.
        let marks = events.last().unwrap()["payload"]["finalMarks"].as_array().unwrap().clone();
        assert_eq!(n(&marks[3]["profitMgc"]), 0);
    }
    let report = assert_verified_fault(&out);
    assert_trust_disclosed(&report);
}

/// Fault runs exercise the same CLI, child processes and independent verifier as an honest run.
fn fault_run(mode: &str, reason: &str, turn: u16, rules: Option<Value>) -> (std::path::PathBuf, Value) {
    let out = scratch(mode);
    let fault = format!("3={mode}");
    let custom = out.join("test-rules.json");
    let mut args = vec!["--fault", &fault];
    if let Some(rules) = rules {
        std::fs::write(&custom, serde_json::to_vec(&rules).unwrap()).unwrap();
        args.extend(["--ruleset", custom.to_str().unwrap()]);
    }
    let output = run_into(&out, &args);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let summary = json(&out.join("run-summary.json"));
    for (index, played) in summary["matches"].as_array().unwrap().iter().enumerate() {
        let seats = played["seats"].as_array().unwrap();
        let failed = &seats[3];
        assert!(failed["pid"].is_u64());
        assert_eq!(failed["finalStatus"], "INACTIVE");
        assert_eq!(failed["failure"], reason);
        assert_eq!(failed["failureTurn"], turn);
        let evidence = &failed["failureEvidence"];
        assert_eq!(evidence["seatId"], "3");
        assert_eq!(evidence["turn"], turn.to_string());
        assert_eq!(evidence["code"], reason);
        assert_eq!(evidence["termination"]["reaped"], true);
        if let Some(payload) = evidence["rawPayloadHex"].as_str() {
            assert!(payload.len() <= 2 * agent_runtime::process::MAX_FAILURE_PAYLOAD_BYTES);
        }
        let events = trace_events(&out, index);
        assert_eq!(count(&events, "TURN_STATE_DIGEST"), 60);
        assert_eq!(events.last().unwrap()["type"], "MATCH_END");
        let failures: Vec<_> = events.iter().filter(|event| event["type"] == "RUNTIME_FAILURE").collect();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0]["payload"], json!({"seat": "3", "reason": reason}));
        assert_eq!(failures[0]["turn"], turn.to_string());
        for (seat, row) in seats.iter().enumerate().filter(|(seat, _)| *seat != 3) {
            assert!(row["pid"].is_u64());
            assert_eq!(row["finalStatus"], "ACTIVE");
            assert_eq!(row["failure"], Value::Null);
            assert_eq!(row["exitCode"], 0);
            assert_eq!(row["killedByHost"], false);
            let is_seat = |event: &Value| event["payload"]["seat"] == seat.to_string();
            let played_through = events.iter().find(|event| event["type"] == "BANKRUPTCY" && is_seat(event))
                .map_or(60, |event| n(&event["turn"]));
            let waits: Vec<_> = events.iter().filter(|event| event["type"] == "WAIT_RECEIVED" && is_seat(event))
                .map(|event| n(&event["turn"])).collect();
            assert_eq!(waits, (1..=played_through).collect::<Vec<_>>(), "match {index} Seat {seat}");
        }
    }
    let sidecars: Vec<_> = (0..3).flat_map(|index| {
        let folder = match_dir(&out, index);
        ["agent-inputs", "byte-counter-sidecar", "observation-sidecar"].map(|name| (name, folder.join(format!("{name}.json"))))
    }).collect();
    schema_check(&sidecars.iter().map(|(name, path)| (*name, path.as_path())).collect::<Vec<_>>());
    (out, summary)
}

fn assert_verified_fault(out: &Path) -> Value {
    let response = verify(out);
    assert_eq!(response["ok"], true, "{response}");
    let report = &response["output"];
    assert_eq!(report["failedChecks"], json!([]), "{report}");
    assert_eq!(report["transitions"], "TRACE_VERIFIED");
    assert_eq!(report["commitment"], "COMMITMENT_VERIFIED");
    assert_eq!(report["evidence"], "COMPLETE");
    assert_eq!(report["execution"], "EXECUTION_NOT_VERIFIED");
    report.clone()
}

fn assert_trust_disclosed(report: &Value) {
    assert!(report["trustedFacts"].as_array().unwrap().iter().any(|fact| {
        fact.as_str().unwrap().contains("Runtime timeouts and crashes")
    }));
}

fn assert_trusted_failure(out: &Path, index: usize, failure: &Value, code: &str) {
    assert_eq!(failure["code"], code);
    assert_eq!(failure["rawPayloadHex"], Value::Null);
    assert_eq!(failure["truncated"], false);
    assert_eq!(failure["id"], Value::Null);
    assert_eq!(failure["replyTo"], Value::Null);
    let counters = json!({"turnMessages":"0","turnBytes":"0","matchBytes":"0"});
    assert_eq!(failure["countersBefore"], counters);
    assert_eq!(failure["countersAfter"], counters);
    assert_eq!(failure["termination"]["reaped"], true);
    let sidecar = json(&match_dir(out, index).join("byte-counter-sidecar.json"));
    assert!(sidecar["frames"].as_array().unwrap().iter().all(|frame| frame["seatId"] != "3"));
}

#[test]
fn a_sleeping_agent_times_out_and_the_verifier_discloses_its_trust() {
    let (out, summary) = fault_run("sleep", "TIMEOUT", 1, None);
    assert_trust_disclosed(&assert_verified_fault(&out));
    for (index, played) in summary["matches"].as_array().unwrap().iter().enumerate() {
        let failure = &played["seats"][3]["failureEvidence"];
        assert_trusted_failure(&out, index, failure, "TIMEOUT");
        assert_eq!(failure["termination"]["killed"], true);
    }
}

#[test]
fn malformed_frame_replays_with_its_original_bytes() {
    let (out, summary) = fault_run("garbage", "MALFORMED", 1, None);
    assert_verified_fault(&out);
    for (index, played) in summary["matches"].as_array().unwrap().iter().enumerate() {
        let failure = &played["seats"][3]["failureEvidence"];
        assert_eq!(failure["rawPayloadHex"], hex::encode(b"not json {\xff"));
        assert_eq!(failure["truncated"], false);
        assert_eq!(failure["id"], Value::Null);
        assert_eq!(failure["replyTo"], Value::Null);
        assert_eq!(failure["termination"]["reaped"], true);
        let sidecar = json(&match_dir(&out, index).join("byte-counter-sidecar.json"));
        let frames = sidecar["frames"].as_array().unwrap();
        let row = frames.iter().find(|frame| frame["seatId"] == "3").unwrap();
        assert_eq!(row["failure"], "MALFORMED");
        assert_eq!(row["rawPayloadHex"], failure["rawPayloadHex"]);
        assert_eq!(row["countersBefore"], row["countersAfter"]);
        assert_eq!(row["countersAfter"], json!({"turnMessages":"0","turnBytes":"0","matchBytes":"0"}));
    }
}

#[test]
fn oversize_frame_replays_from_the_bounded_prefix_that_triggered_the_gate() {
    let (out, summary) = fault_run("oversize", "MALFORMED", 1, None);
    assert_verified_fault(&out);
    let prefix = hex::encode(vec![b'a'; 4097]);
    for (index, played) in summary["matches"].as_array().unwrap().iter().enumerate() {
        let failure = &played["seats"][3]["failureEvidence"];
        assert_eq!(failure["truncated"], true);
        assert_eq!(failure["rawPayloadHex"], prefix);
        let sidecar = json(&match_dir(&out, index).join("byte-counter-sidecar.json"));
        let rejected = sidecar["frames"].as_array().unwrap().iter().find(|row| row["seatId"] == "3").unwrap();
        assert_eq!(rejected["rawPayloadHex"], prefix);
        assert_eq!(rejected["failure"], "MALFORMED");
        assert_eq!(rejected["countersBefore"], rejected["countersAfter"]);
    }
}

#[test]
fn byte_limit_counts_exact_whitespace_and_preserves_the_rejected_frame() {
    let (out, summary) = fault_run("byte-flood", "BYTE_LIMIT", 1, None);
    assert_verified_fault(&out);
    for (index, played) in summary["matches"].as_array().unwrap().iter().enumerate() {
        let failure = &played["seats"][3]["failureEvidence"];
        assert_eq!(failure["id"], "21");
        assert_eq!(failure["truncated"], false);
        assert_eq!(failure["termination"]["reaped"], true);
        let folder = match_dir(&out, index);
        let sidecar = json(&folder.join("byte-counter-sidecar.json"));
        let rows: Vec<_> = sidecar["frames"].as_array().unwrap().iter()
            .filter(|row| row["seatId"] == "3").collect();
        assert_eq!(rows.len(), 5);
        for row in &rows {
            let raw = hex::decode(row["rawPayloadHex"].as_str().unwrap()).unwrap();
            assert_eq!(raw.len(), 4096);
            assert!(raw.ends_with(&[b' '; 100]));
        }
        let rejected = rows[4];
        assert_eq!(rejected["failure"], "BYTE_LIMIT");
        assert_eq!(rejected["rawPayloadHex"], failure["rawPayloadHex"]);
        assert_eq!(rejected["countersBefore"], rejected["countersAfter"]);
        assert_eq!(rejected["countersAfter"], json!({"turnMessages":"4","turnBytes":"16384","matchBytes":"16384"}));
        let inputs = json(&folder.join("agent-inputs.json"));
        assert_eq!(inputs["inputs"].as_array().unwrap().iter().filter(|row| row["seatId"] == "3").count(), 4);
    }
}

#[test]
fn message_limit_rejects_the_ninth_frame_without_charging_counters() {
    // A small committed budget lets the faulty Seat exhaust attempts on Turn 1 and send eight
    // transport-valid requests on Turn 2 without hitting the economic intent cap first.
    let mut rules = ruleset();
    rules["attemptBudgets"] = json!({"Constrained": "1", "Standard": "1", "Expanded": "1"});
    let (out, summary) = fault_run("message-flood", "MESSAGE_LIMIT", 2, Some(rules));
    assert_verified_fault(&out);
    for (index, played) in summary["matches"].as_array().unwrap().iter().enumerate() {
        let failure = &played["seats"][3]["failureEvidence"];
        assert_eq!(failure["id"], "41");
        assert_eq!(failure["truncated"], false);
        let folder = match_dir(&out, index);
        let sidecar = json(&folder.join("byte-counter-sidecar.json"));
        let rows: Vec<_> = sidecar["frames"].as_array().unwrap().iter()
            .filter(|row| row["seatId"] == "3" && row["turn"] == "2").collect();
        assert_eq!(rows.len(), 9);
        let rejected = rows[8];
        assert_eq!(rejected["failure"], "MESSAGE_LIMIT");
        assert_eq!(rejected["rawPayloadHex"], failure["rawPayloadHex"]);
        assert_eq!(rejected["countersBefore"], rows[7]["countersAfter"]);
        assert_eq!(rejected["countersBefore"], rejected["countersAfter"]);
        assert_eq!(rejected["countersAfter"]["turnMessages"], "8");
        let inputs = json(&folder.join("agent-inputs.json"));
        let inputs = inputs["inputs"].as_array().unwrap();
        let cursor = n(&rejected["beforeInput"]) as usize;
        assert_eq!(inputs[cursor - 1]["message"]["id"], "40");
        assert_eq!(inputs[cursor]["seatId"], "4");
        assert_eq!(inputs.iter().filter(|row| row["seatId"] == "3" && row["message"]["turn"] == "2").count(), 8);
    }
}

#[test]
fn fatal_phase_violation_is_reconstructed_from_transport_accepted_frames() {
    let (out, summary) = fault_run("phase-violation", "PROTOCOL_VIOLATION", 1, None);
    assert_verified_fault(&out);
    for (index, played) in summary["matches"].as_array().unwrap().iter().enumerate() {
        let failure = &played["seats"][3]["failureEvidence"];
        assert_eq!(failure["id"], "19");
        assert_eq!(failure["truncated"], false);
        assert_eq!(failure["countersBefore"]["turnMessages"], "2");
        assert_eq!(failure["countersAfter"]["turnMessages"], "3");
        let events = trace_events(&out, index);
        let violations: Vec<_> = events.iter().filter(|event| event["type"] == "PROTOCOL_VIOLATION").collect();
        assert_eq!(violations.len(), 3);
        for (i, event) in violations.iter().enumerate() {
            assert_eq!(event["payload"], json!({"seat":"3","reason":"PHASE","violations":(i + 1).to_string()}));
        }
        let folder = match_dir(&out, index);
        let sidecar = json(&folder.join("byte-counter-sidecar.json"));
        let rows: Vec<_> = sidecar["frames"].as_array().unwrap().iter().filter(|row| row["seatId"] == "3").collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2]["failure"], Value::Null);
        assert_eq!(rows[2]["rawPayloadHex"], failure["rawPayloadHex"]);
        let inputs = json(&folder.join("agent-inputs.json"));
        assert_eq!(inputs["inputs"].as_array().unwrap().iter().filter(|row| row["seatId"] == "3").count(), 3);
    }
}

#[test]
fn wrong_turn_future_wait_is_a_verified_protocol_failure() {
    let (out, summary) = fault_run("violation", "PROTOCOL_VIOLATION", 1, None);
    let messages = (1..=3).map(|id| wrong_turn_wait("60", &id.to_string())).collect::<Vec<_>>();
    assert_wrong_turn_frames(&out, &summary, 1, &messages, None, "PROTOCOL_VIOLATION");
}

#[test]
fn wrong_turn_earlier_agent_error_is_a_verified_protocol_failure() {
    let (out, summary) = fault_run("wrong-turn-earlier", "PROTOCOL_VIOLATION", 2, None);
    let messages = [("33", "1"), ("34", "2"), ("35", "1")].map(|(id, turn)| {
        json!({"schemaVersion":"0.8","type":"ERROR","turn":turn,"id":id,"message":"test error"})
    });
    assert_wrong_turn_frames(&out, &summary, 2, &messages, None, "PROTOCOL_VIOLATION");
}

#[test]
fn wrong_turn_and_reused_request_id_preserve_prior_attempts_and_discard_only_pending_intents() {
    let (out, summary) = fault_run("wrong-turn-after-intents", "PROTOCOL_VIOLATION", 2, None);
    let wrong = wrong_turn_build("1", 33);
    let valid = wrong_turn_build("2", 33);
    let messages = [wrong.clone(), valid.clone(), valid, wrong];
    assert_wrong_turn_frames(&out, &summary, 2, &messages, None, "PROTOCOL_VIOLATION");
    for index in 0..3 {
        let events = trace_events(&out, index);
        let seat_events = |kind| events.iter().filter(move |event| event["type"] == kind && event["payload"]["seat"] == "3");
        let attempts: Vec<_> = seat_events("INTENT_COLLECTED")
            .map(|event| (n(&event["turn"]), n(&event["payload"]["attemptsUsed"]))).collect();
        assert_eq!(attempts, [(1, 1), (2, 2)]);
        let violations: Vec<_> = seat_events("PROTOCOL_VIOLATION").map(|event| n(&event["sequence"])).collect();
        let collected = n(&seat_events("INTENT_COLLECTED").nth(1).unwrap()["sequence"]);
        assert!(violations[0] < collected && collected < violations[1]);
        assert_eq!(seat_events("FACILITY_BUILT").map(|event| n(&event["turn"])).collect::<Vec<_>>(), [1]);
        assert_eq!(seat_events("ACTION_ACCEPTED").map(|event| n(&event["turn"])).collect::<Vec<_>>(), [1]);
        assert_eq!(seat_events("ACTION_REJECTED").count(), 0);
        let fees: Vec<_> = events.iter().filter(|event| event["type"] == "LEDGER_TRANSFER"
            && event["payload"]["reason"] == "ACTION_FEE" && event["payload"]["from"]["seat"] == "3")
            .map(|event| n(&event["turn"])).collect();
        assert_eq!(fees, [1]);
        let discarded: Vec<_> = seat_events("INTENT_DISCARDED").collect();
        assert_eq!(discarded.len(), 1);
        assert_eq!(discarded[0]["turn"], "2");
        assert_eq!(discarded[0]["payload"], json!({"seat":"3","intentIndex":"0","reason":"PROTOCOL_VIOLATION"}));
    }

    // Move a real offending frame to its claimed Turn and recompute the file and commitment hashes.
    let relative = "matches/0-0/attempt-1/byte-counter-sidecar.json";
    let tampered = scratch("wrong-turn-reanchored");
    copy_dir(&out, &tampered);
    let mut sidecar = json(&tampered.join("bundle").join(relative));
    let offending = sidecar["frames"].as_array_mut().unwrap().iter_mut()
        .find(|row| row["seatId"] == "3" && row["turn"] == "2").unwrap();
    offending["turn"] = json!("1");
    rewrite_evidence(&tampered, relative, &serde_json::to_vec(&sidecar).unwrap());
    let response = verify(&tampered);
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(response["output"]["commitment"], "COMMITMENT_VERIFIED", "{response}");
    assert_eq!(response["output"]["transitions"], "VERIFICATION_FAILED", "{response}");
    assert_eq!(response["output"]["failedChecks"], json!(["BYTE_COUNTER_MISMATCH"]), "{response}");
}

#[test]
fn wrong_turn_byte_limit_precedes_frame_size_and_protocol_checks() {
    let messages = [wrong_turn_build("1", 17), wrong_turn_build("1", 18), wrong_turn_build("1", 19),
        wrong_turn_build("1", 20), wrong_turn_build("2", 21)];
    let (out, summary) = fault_run("wrong-turn-byte-limit", "BYTE_LIMIT", 1, None);
    assert_wrong_turn_frames(&out, &summary, 1, &messages, Some(&[4096, 4096, 4096, 4096, 4097]), "BYTE_LIMIT");

    // Allow the full frame at the message and Turn gates, so only the Match byte gate is exceeded.
    let mut rules = ruleset();
    rules["runtime"]["byteLimits"] = json!({"maxMessageBytes":"81920","maxTurnBytes":"98304","maxMatchBytes":"65536"});
    let (out, summary) = fault_run("wrong-turn-match-byte-limit", "BYTE_LIMIT", 1, Some(rules));
    assert_wrong_turn_frames(&out, &summary, 1, &messages,
        Some(&[4096, 4096, 4096, 4096, 64 * 1024]), "BYTE_LIMIT");
}

#[test]
fn wrong_turn_message_limit_precedes_byte_and_protocol_checks() {
    let mut rules = ruleset();
    rules["attemptBudgets"] = json!({"Constrained":"1","Standard":"1","Expanded":"1"});
    let (out, summary) = fault_run("wrong-turn-message-limit", "MESSAGE_LIMIT", 2, Some(rules));
    let mut messages = (33..=40).map(|id| wrong_turn_build("2", id)).collect::<Vec<_>>();
    messages.push(wrong_turn_build("1", 41));
    assert_wrong_turn_frames(&out, &summary, 2, &messages,
        Some(&[2048, 2048, 2048, 2048, 2048, 2048, 2048, 2048, 0]), "MESSAGE_LIMIT");
    for index in 0..3 {
        let events = trace_events(&out, index);
        let attempts: Vec<_> = events.iter()
            .filter(|event| event["type"] == "INTENT_COLLECTED" && event["payload"]["seat"] == "3")
            .map(|event| (n(&event["turn"]), n(&event["payload"]["attemptsUsed"]))).collect();
        assert_eq!(attempts, [(1, 1)]);
    }
}

#[test]
fn wrong_turn_with_forbidden_reply_to_is_malformed() {
    let (out, summary) = fault_run("wrong-turn-reply-to", "MALFORMED", 1, None);
    let mut message = wrong_turn_wait("2", "5");
    message["replyTo"] = json!("999");
    assert_wrong_turn_frames(&out, &summary, 1, &[message], None, "MALFORMED");
}

fn wrong_turn_wait(turn: &str, id: &str) -> Value {
    json!({"schemaVersion":"0.8","type":"WAIT","turn":turn,"id":id})
}

fn wrong_turn_build(turn: &str, id: u16) -> Value {
    json!({"schemaVersion":"0.8","type":"INTENT","turn":turn,"id":id.to_string(),
        "intent":{"type":"build","role":"Producer"}})
}

fn assert_wrong_turn_frames(
    out: &Path, summary: &Value, turn: u8, messages: &[Value], padded_sizes: Option<&[usize]>,
    reason: &str,
) {
    assert_verified_fault(out);
    for (index, played) in summary["matches"].as_array().unwrap().iter().enumerate() {
        let evidence = &played["seats"][3]["failureEvidence"];
        assert_eq!(evidence["termination"]["killed"], true);
        let folder = match_dir(out, index);
        let inputs = json(&folder.join("agent-inputs.json"));
        let frames = json(&folder.join("byte-counter-sidecar.json"));
        let all_rows = frames["frames"].as_array().unwrap();
        let rows: Vec<_> = all_rows.iter().filter(|row| row["seatId"] == "3" && row["turn"] == turn.to_string()).collect();
        assert_eq!(rows.len(), messages.len());
        let mut match_bytes = all_rows.iter().filter(|row| row["seatId"] == "3" && n(&row["turn"]) < i128::from(turn))
            .map(|row| row["rawPayloadHex"].as_str().unwrap().len() / 2).sum::<usize>();
        let (mut turn_bytes, mut turn_messages) = (0, 0);
        let counters = |messages: usize, bytes: usize, total: usize| json!({
            "turnMessages":messages.to_string(),"turnBytes":bytes.to_string(),"matchBytes":total.to_string()
        });
        for (i, (row, message)) in rows.iter().zip(messages).enumerate() {
            let mut raw = serde_json::to_vec(message).unwrap();
            if let Some(size) = padded_sizes.map(|sizes| sizes[i]).filter(|size| *size != 0) {
                raw.resize(size, b' ');
            }
            assert_eq!(row["rawPayloadHex"], hex::encode(&raw));
            assert_eq!(row["countersBefore"], counters(turn_messages, turn_bytes, match_bytes));
            let cursor = n(&row["beforeInput"]) as usize;
            if i + 1 != rows.len() || reason == "PROTOCOL_VIOLATION" {
                assert_eq!(row["failure"], Value::Null);
                assert_eq!(inputs["inputs"][cursor], json!({"seatId":"3","message":message}));
                turn_messages += 1;
                turn_bytes += raw.len();
                match_bytes += raw.len();
            } else {
                assert_eq!(row["failure"], reason);
                assert_eq!(inputs["inputs"][cursor]["seatId"], "4");
            }
            assert_eq!(row["countersAfter"], counters(turn_messages, turn_bytes, match_bytes));
        }
        let terminal = rows.last().unwrap();
        for key in ["rawPayloadHex", "countersBefore", "countersAfter"] {
            assert_eq!(terminal[key], evidence[key]);
        }
        assert_eq!(evidence["truncated"], reason == "BYTE_LIMIT");
        assert_eq!(evidence["replyTo"], Value::Null);
        let terminal_id = if matches!(reason, "BYTE_LIMIT" | "MALFORMED") { Value::Null } else {
            messages.last().unwrap()["id"].clone()
        };
        assert_eq!(evidence["id"], terminal_id);
        let events = trace_events(out, index);
        let violations: Vec<_> = events.iter().filter(|event| event["type"] == "PROTOCOL_VIOLATION"
            && event["payload"]["seat"] == "3").collect();
        // The byte case already exceeded the economic intent cap on its fourth, current-Turn frame.
        let expected = match reason { "PROTOCOL_VIOLATION" => 3, "BYTE_LIMIT" => 1, _ => 0 };
        assert_eq!(violations.len(), expected);
        for (i, event) in violations.iter().enumerate() {
            assert_eq!(event["turn"], turn.to_string());
            assert_eq!(event["payload"]["violations"], (i + 1).to_string());
            assert_eq!(event["payload"]["reason"], if reason == "BYTE_LIMIT" { "TURN_CAP" } else { "PHASE" });
        }
        assert!(!events.iter().any(|event| event["type"] == "WAIT_RECEIVED"
            && event["payload"]["seat"] == "3" && n(&event["turn"]) >= i128::from(turn)));
    }
    assert!(summary["matches"].as_array().unwrap().iter().all(|played| played["evidenceGaps"] == json!([])));
}

/// Evidence documents conform to the frozen JSON Schemas (including those the codec cannot check).
#[test]
fn evidence_conforms_to_the_frozen_schemas() {
    let run = honest();
    let mut pairs = vec![("chain-evidence", run.join("chain-evidence.json"))];
    for index in 0..3 {
        let folder = match_dir(run, index);
        for (schema, file) in [("match-manifest", "match-manifest.json"), ("agent-inputs", "agent-inputs.json"),
            ("observation-sidecar", "observation-sidecar.json"), ("byte-counter-sidecar", "byte-counter-sidecar.json")] {
            pairs.push((schema, folder.join(file)));
        }
    }
    pairs.push(("receipts", run.join("bundle/chain/receipts.json")));
    pairs.push(("season-manifest", run.join("bundle/season-manifest.json")));
    pairs.push(("evidence-manifest", run.join("bundle/stages/qualification-evidence-manifest.json")));
    let borrowed: Vec<(&str, &Path)> = pairs.iter().map(|(schema, path)| (*schema, path.as_path())).collect();
    schema_check(&borrowed);
}

/// The runner never reorders authoritative events: the verifier receives exactly the bytes the
/// runner wrote, and the honest bundle is accepted as written.
#[test]
fn the_verifier_sees_exactly_the_bytes_the_runner_wrote() {
    let run = honest();
    let written = honest_digest();
    assert_eq!(&tree_digest(run), written, "nothing touched the evidence after the runner finished");

    // The request envelope carries every bundle file byte for byte.
    let request = cli(&["verification-request", "--run", run.to_str().unwrap()]);
    assert!(request.status.success());
    let envelope: Value = serde_json::from_slice(&request.stdout).unwrap();
    let bundle = envelope["input"]["bundle"].as_object().unwrap();
    let on_disk = tree(&run.join("bundle"));
    assert_eq!(bundle.keys().collect::<Vec<_>>(), on_disk.keys().collect::<Vec<_>>());
    for (path, bytes) in &on_disk {
        assert_eq!(base64_decode(bundle[path].as_str().unwrap()), *bytes, "{path} reached the verifier unchanged");
    }

    assert_eq!(envelope["input"]["chain"], json(&run.join("chain-evidence.json")));
    let report = verify_request(request.stdout);
    assert_eq!(report["output"]["failedChecks"], json!([]), "{report}");
    assert_eq!(report["output"]["transitions"], "TRACE_VERIFIED");
    assert_eq!(report["output"]["commitment"], "COMMITMENT_VERIFIED");
    assert_eq!(report["output"]["evidence"], "COMPLETE");
    assert_eq!(&tree_digest(run), written, "verification does not modify the evidence");

    // Authoritative order: ACTION_ACCEPTED follows the transition it records, as the engine emitted it.
    for index in 0..3 {
        let events = trace_events(run, index);
        let accepted: Vec<usize> = (0..events.len()).filter(|i| events[*i]["type"] == "ACTION_ACCEPTED").collect();
        assert!(!accepted.is_empty());
        for position in accepted {
            let before = events[position - 1]["type"].as_str().unwrap();
            assert!(matches!(before, "FACILITY_BUILT" | "JOB_STARTED" | "SWAP_EXECUTED" | "OFFER_RESERVED"),
                "match {index} position {position}: ACTION_ACCEPTED follows {before}");
        }
    }
}

/// The honest bundle, exactly as written, is accepted with a complete report.
#[test]
fn the_verifier_accepts_the_honest_bundle() {
    let (run, response) = verified();
    assert_eq!(response["ok"], true, "{response}");
    let report = &response["output"];
    assert_eq!(report["failedChecks"], json!([]), "{report}");
    assert_eq!(report["transitions"], "TRACE_VERIFIED");
    assert_eq!(report["commitment"], "COMMITMENT_VERIFIED");
    assert_eq!(report["evidence"], "COMPLETE");
    assert_eq!(report["validity"], "NOT_INVALIDATED");
    assert_eq!(report["mode"], "EXHIBITION");
    assert_eq!(report["ruleset"], "NOT_CALIBRATED");
    assert_eq!(report["execution"], "EXECUTION_NOT_VERIFIED");
    // The executable references are verified byte-for-byte against the bundle.
    let executables: Vec<_> = report["externalReferences"].as_array().unwrap().iter()
        .filter(|reference| reference["kind"] == "NATIVE_EXECUTABLE").collect();
    assert_eq!(executables.len(), 7);
    assert!(executables.iter().all(|reference| reference["contentVerification"] == "VERIFIED"));
    std::fs::write(run.join("report-only.json"), serde_json::to_vec(report).unwrap()).unwrap();
    schema_check(&[("verification-report", &run.join("report-only.json"))]);
}

fn assert_rejection(run: &Path, code: &str) {
    let report = verify(run);
    assert_eq!(report["output"]["failedChecks"], json!([code]), "{report}");
    assert_eq!(report["output"]["transitions"], "VERIFICATION_FAILED");
}

fn altered_document(label: &str, path: &str, edit: impl FnOnce(&mut Value)) -> std::path::PathBuf {
    let run = scratch(label);
    copy_dir(honest(), &run);
    let mut document = json(&run.join("bundle").join(path));
    edit(&mut document);
    rewrite_evidence(&run, path, &serde_json::to_vec(&document).unwrap());
    run
}

#[test]
fn observation_sidecar_requires_frozen_shape() {
    let run = altered_document("observation-shape", "matches/0-0/attempt-1/observation-sidecar.json", |doc| {
        doc["observations"][0]["observation"]["waitReceived"] = json!(false);
    });
    assert_rejection(&run, "SCHEMA");
}

#[test]
fn verifier_reconstructs_observation_even_when_all_commitments_are_recomputed() {
    let run = altered_document("observation-consistency", "matches/0-0/attempt-1/observation-sidecar.json", |doc| {
        doc["observations"][0]["observation"]["cashMgc"] = json!("1");
    });
    let first = &json(&match_dir(&run, 0).join("observation-sidecar.json"))["observations"][0];
    let digest = canonical_codec::sha256_json("OBSERVATION", "observation",
        &serde_json::to_vec(&first["observation"]).unwrap()).unwrap();
    rewrite_match(&run, 0, |events| {
        let event = events.iter_mut().find(|event| event["type"] == "OBSERVATION_ISSUED").unwrap();
        assert_eq!(event["payload"]["seat"], first["seatId"]);
        assert_eq!(event["turn"], first["turn"]);
        event["payload"]["observationSha256"] = json!(hex::encode(digest));
    });
    assert_rejection(&run, "WRONG_OBSERVATION");
}

#[test]
fn byte_counter_sidecar_requires_frozen_shape() {
    let run = altered_document("frame-shape", "matches/0-0/attempt-1/byte-counter-sidecar.json", |doc| {
        let raw = doc["frames"][0]["rawPayloadHex"].as_str().unwrap().to_ascii_uppercase();
        assert_ne!(doc["frames"][0]["rawPayloadHex"], raw);
        doc["frames"][0]["rawPayloadHex"] = json!(raw);
    });
    assert_rejection(&run, "SCHEMA");
}

#[test]
fn byte_counter_sidecar_must_match_raw_frame_totals() {
    let run = altered_document("frame-totals", "matches/0-0/attempt-1/byte-counter-sidecar.json", |doc| {
        doc["frames"][0]["countersAfter"]["matchBytes"] = json!("0");
    });
    assert_rejection(&run, "BYTE_COUNTER_MISMATCH");
}

#[test]
fn provenance_checks_schema_and_exact_executable_hash() {
    let roster = json(&honest().join("bundle/roster.json"));
    let artifact = roster["entries"][0]["artifactSha256"].as_str().unwrap();
    let path = format!("builds/{artifact}/native-build-provenance.json");
    let shape = altered_document("provenance-shape", &path, |doc| doc["executableSha256"] = json!("bad"));
    assert_rejection(&shape, "SCHEMA");
    let inconsistent = altered_document("provenance-executable", &path, |doc| {
        doc["executableSha256"] = json!("0".repeat(64));
    });
    assert_rejection(&inconsistent, "PROVENANCE_EXECUTABLE_MISMATCH");
}

#[test]
fn chain_and_receipts_require_frozen_shape_even_when_their_copies_agree() {
    let run = altered_document("receipt-shape", "chain/receipts.json", |doc| {
        doc["registrations"][0]["unrecognized"] = json!(true);
    });
    let path = run.join("chain-evidence.json");
    let mut chain = json(&path);
    chain["registrations"][0]["unrecognized"] = json!(true);
    std::fs::write(path, serde_json::to_vec(&chain).unwrap()).unwrap();
    assert_rejection(&run, "SCHEMA");
}

#[test]
fn chain_evidence_requires_frozen_shape_and_consistent_seed() {
    for (label, change, code) in [
        ("chain-shape", json!("invalid"), "SCHEMA"),
        ("chain-seed", json!("1".repeat(64)), "WRONG_COMMITMENT"),
    ] {
        let run = scratch(label);
        copy_dir(honest(), &run);
        let path = run.join("chain-evidence.json");
        let mut chain = json(&path);
        if label == "chain-shape" {
            chain["submissionClose"]["unrecognized"] = change;
        } else {
            chain["season"]["targetBlockHash"] = change;
            rewrite_evidence(&run, "season-manifest.json", &serde_json::to_vec(&chain["season"]).unwrap());
            let mut receipts = json(&run.join("bundle/chain/receipts.json"));
            receipts["season"] = chain["season"].clone();
            rewrite_evidence(&run, "chain/receipts.json", &serde_json::to_vec(&receipts).unwrap());
            chain["qualificationCommitment"] = json(&path)["qualificationCommitment"].clone();
        }
        std::fs::write(path, serde_json::to_vec(&chain).unwrap()).unwrap();
        assert_rejection(&run, code);
    }
}

#[test]
fn receipts_check_shape_and_equality_to_independent_chain_data() {
    let shape = altered_document("receipts-shape", "chain/receipts.json", |doc| {
        doc["registrations"][0]["timestamp"] = json!(99);
    });
    assert_rejection(&shape, "SCHEMA");
    let inconsistent = altered_document("receipts-clock", "chain/receipts.json", |doc| {
        doc["registrations"][0]["timestamp"] = json!("98");
    });
    assert_rejection(&inconsistent, "WRONG_COMMITMENT");
}

/// Tampered copies (hashes recomputed so they are self-consistent) are rejected with specific checks.
#[test]
fn tampered_bundles_are_rejected_with_specific_failed_checks() {
    let (verified_run, _) = verified();

    // 1. Inflate a Trader's NPC sale payment: the transfer no longer matches the clearing rule.
    let inflated = scratch("tamper-sale");
    copy_dir(verified_run, &inflated);
    rewrite_match(&inflated, 1, |events| {
        let fill = events.iter_mut().find(|e| e["type"] == "LEDGER_TRANSFER" && e["payload"]["reason"] == "GOODS_FILL").unwrap();
        let amount = n(&fill["payload"]["amountMgc"]) + 1_000_000;
        fill["payload"]["amountMgc"] = Value::String(amount.to_string());
    });
    let report = verify(&inflated);
    assert_eq!(report["output"]["failedChecks"], json!(["TREASURY_OVERPAYMENT"]), "{report}");
    assert_eq!(report["output"]["transitions"], "VERIFICATION_FAILED");
    assert_eq!(report["output"]["commitment"], "COMMITMENT_VERIFIED", "hashes were recomputed, so only the transition is wrong");

    // 2. Inflate a Seat's published final mark and profit: the verifier derives a different profit.
    let marks = scratch("tamper-marks");
    copy_dir(verified_run, &marks);
    rewrite_match(&marks, 1, |events| {
        let end = events.iter_mut().find(|e| e["type"] == "MATCH_END").unwrap();
        let row = &mut end["payload"]["finalMarks"][2];
        for key in ["cashMgc", "finalMarkMgc", "profitMgc"] {
            row[key] = Value::String((n(&row[key]) + 5_000_000).to_string());
        }
    });
    let report = verify(&marks);
    assert_eq!(report["output"]["failedChecks"], json!(["WRONG_PROFIT"]), "{report}");
    assert_eq!(report["output"]["transitions"], "VERIFICATION_FAILED");
}

fn harness(request: &Value) -> Value {
    let mut child = Command::new("node").arg(workspace_root().join("apps/web/replay-harness.mjs"))
        .current_dir(workspace_root()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    use std::io::Write;
    let mut stdin = child.stdin.take().unwrap();
    let body = serde_json::to_vec(request).unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(&body).unwrap());
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn replay_boundaries_require_shape_and_financial_consistency() {
    let (run, response) = verified();
    let report_path = run.join("malformed-replay-report.json");
    let replay_path = run.join("replay-boundaries.json");
    let generate = || cli(&["to-replay", "--bundle", run.to_str().unwrap(), "--verification",
        report_path.to_str().unwrap(), "--out", replay_path.to_str().unwrap()]);
    std::fs::write(&report_path, serde_json::to_vec(&response["output"]).unwrap()).unwrap();
    let result = generate();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let original = json(&replay_path);
    let load = |input: Value| harness(&json!({"schemaVersion": "0.8", "op": "load", "input": input}));
    assert_eq!(load(original.clone())["ok"], true);

    let mut shape = original.clone();
    shape["initialState"]["phase"] = json!("COLLECTION");
    assert_eq!(load(shape)["error"]["code"], "INVALID_REPLAY");
    let mut inconsistent = original;
    inconsistent["financialUpdates"][0]["cashMgc"] = json!("1");
    assert_eq!(load(inconsistent)["error"]["code"], "REPLAY_FINANCIAL_MISMATCH");

    std::fs::write(&report_path, b"{}").unwrap();
    let result = generate();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).starts_with("SCHEMA:"));
}

/// `to-replay` output is schema-valid, loads in the viewer, and seeking Turn 60 reproduces the
/// trace's final scores; intermediate seeks agree with an independent ledger replay.
#[test]
fn the_verified_bundle_replays_through_the_viewer_to_the_final_scores() {
    let (run, _) = verified();
    for index in [0usize, 1] {
        let out = run.join(format!("replay-{index}.json"));
        let output = cli(&["to-replay", "--bundle", run.to_str().unwrap(), "--match", &index.to_string(),
            "--verification", run.join("verification-report.json").to_str().unwrap(), "--out", out.to_str().unwrap()]);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        schema_check(&[("replay-viewer-input", &out)]);
        let replay = json(&out);
        assert_eq!(replay["verification"]["transitions"], "TRACE_VERIFIED");
        assert_eq!(replay["initialState"]["turn"], "0");

        assert_eq!(harness(&json!({"schemaVersion": "0.8", "op": "load", "input": replay})), json!({"ok": true, "output": {}}));
        let events = trace_events(run, index);
        let marks = events.last().unwrap()["payload"]["finalMarks"].as_array().unwrap().clone();
        let at = |turn: &str| harness(&json!({"schemaVersion": "0.8", "op": "seek", "input": {"replay": replay, "turn": turn}}));

        let end = at("60");
        assert_eq!(end["ok"], true, "{end}");
        let state = &end["output"];
        assert_eq!(state["turn"], "60");
        assert_eq!(state["finalMarks"], json!(marks));
        for seat in 0..6 {
            assert_eq!(state["seats"][seat]["cashMgc"], marks[seat]["cashMgc"], "match {index} seat {seat}");
            let intents = events.iter().filter(|e| e["type"] == "INTENT_COLLECTED" && e["payload"]["seat"] == seat.to_string()).count();
            assert_eq!(state["seats"][seat]["attemptsUsed"], intents.to_string());
        }
        assert_eq!(state["verification"]["transitions"], "TRACE_VERIFIED");

        // Mid-match: the viewer's cash equals an independent ledger replay through Turn 30.
        let mid = at("30");
        let upto: Vec<Value> = events.iter().filter(|e| e["turn"].as_str().unwrap().parse::<u32>().unwrap() <= 30).cloned().collect();
        let (cash, _) = recompute(&upto, &ruleset())[2];
        assert_eq!(mid["output"]["seats"][2]["cashMgc"], cash.to_string());
        let genesis = at("0");
        assert!(genesis["output"]["seats"].as_array().unwrap().iter().all(|s| s["cashMgc"] == "10000000"));
    }
}
