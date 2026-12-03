//! One complete Match: real Agent processes, authoritative engine steps, full protocol evidence.

use agent_runtime::{ByteCounters, process::{AgentCommand, AgentProcess, FailureEvidence, ProcessConfig, Timeouts}};
use canonical_codec::{B256, parse_unsigned};
use serde_json::{Value, json};

use crate::evidence::ProtocolLog;
use crate::{RetailScenario, scenario::Scenario};
use crate::state;
use crate::util::{Result, RunnerError, dec, num, typed};

/// What `play` needs: the committed Ruleset, the Match manifest (with Seat seeds) and, per Seat,
/// the command that starts that Seat's native Agent.
pub struct MatchSetup<'a> {
    pub rules: &'a Value,
    pub manifest: &'a Value,
    pub commands: Vec<AgentCommand>,
    /// Record the exact Observation frames written to every Seat pipe (needs the `delivered-capture` build).
    pub capture_delivered: bool,
}

/// One Observation frame exactly as written to a live Agent's stdin pipe.
#[derive(Clone, Debug)]
pub struct Delivered {
    pub seat: usize,
    pub turn: u16,
    pub bytes: Vec<u8>,
}

/// How one Seat's process behaved. `pid` is the operating-system process id of the real Agent.
#[derive(Clone, Debug)]
pub struct SeatReport {
    pub seat: usize,
    pub pid: u32,
    pub final_status: String,
    pub failure_evidence: Option<FailureEvidence>,
    pub accepted_frames: usize,
    pub exit_code: Option<i32>,
    pub killed: bool,
    /// Time spent creating the Runtime process and its host-side handlers, when capture is enabled.
    pub spawn_elapsed: Option<std::time::Duration>,
}

/// The recorded Match, ready to be written as evidence.
pub struct Played {
    pub genesis_sha256: String,
    pub events: Vec<Value>,
    pub inputs: Vec<Value>,
    pub observations: Vec<Value>,
    pub frames: Vec<Value>,
    pub terminal_balances: Value,
    pub final_marks: Vec<Value>,
    pub final_state: Value,
    pub seats: Vec<SeatReport>,
    /// Observable facts the evidence formats cannot yet express (reported, never hidden).
    pub gaps: Vec<String>,
    /// Exact pipe bytes, only when `MatchSetup::capture_delivered` was requested.
    pub delivered: Vec<Delivered>,
}

const SEATS: usize = 6;

struct Live {
    process: AgentProcess,
    report: SeatReport,
    match_bytes: u128,
}

fn wait_message(version: &str, turn: u16, id: u16) -> Value {
    json!({"schemaVersion": version, "type": "WAIT", "id": dec(id), "turn": dec(turn)})
}

fn step(rules: &Value, state: &Value, context: &Value, sequence: &str, inputs: &[Value], sizes: &[Value],
    failures: &[Value]) -> Result<Value> {
    Ok(economy_engine::step(&json!({
        "ruleset": rules, "prevState": state, "scenarioContext": context, "lastEventSequence": sequence,
        "agentInputs": inputs, "agentInputPayloadBytes": sizes, "runtimeFailureObservations": failures,
    }))?)
}

fn seat_hashes(events: &[Value]) -> Vec<(usize, String)> {
    events.iter().filter(|event| event["type"] == "OBSERVATION_ISSUED").map(|event| {
        let seat = event["payload"]["seat"].as_str().and_then(|text| text.parse().ok()).unwrap_or(usize::MAX);
        (seat, event["payload"]["observationSha256"].as_str().unwrap_or_default().to_owned())
    }).collect()
}

/// A tournament Match: the manifest is checked against the closed production schema, then played.
pub fn play(setup: MatchSetup<'_>) -> Result<Played> {
    if setup.rules["schemaVersion"] == "0.9" {
        canonical_codec::validate_json::retail_anchored("match-manifest", setup.manifest.to_string().as_bytes(), "0.9")?;
    }
    play_checked(setup, false)
}

/// The same Match loop for an offline calibration Match. `setup.manifest` is the execution projection of an
/// `OfflineExecutionContext` (never a production manifest); the context validated it before building it.
pub(crate) fn play_offline(setup: MatchSetup<'_>) -> Result<Played> {
    play_checked(setup, true)
}

fn play_checked(setup: MatchSetup<'_>, offline: bool) -> Result<Played> {
    let rules = setup.rules;
    let manifest = setup.manifest;
    let retail = rules["schemaVersion"] == "0.9";
    let version = if retail { "0.9" } else { "0.8" };
    if setup.commands.len() != SEATS {
        return Err(RunnerError::new("SETUP", "six Agent commands are required"));
    }
    let turns: u16 = parse_unsigned(rules["match"]["turns"].as_str().unwrap_or_default())?;
    let tier: u8 = parse_unsigned(manifest["tierId"].as_str().unwrap_or_default())?;
    let priority: u8 = parse_unsigned(manifest["priorityBaseSeat"].as_str().unwrap_or_default())?;
    let tier_name = ["Constrained", "Standard", "Expanded"][usize::from(tier)];
    let budget = num(&rules["attemptBudgets"][tier_name])?;
    let scenario_seed: B256 = manifest["scenarioSeed"].as_str().unwrap_or_default().parse()
        .map_err(|_| RunnerError::new("SCHEMA", "invalid scenarioSeed"))?;
    let timeouts = Timeouts::from_runtime_configuration(&rules["runtime"])?;

    let mut scenario_retail = if retail { Some(RetailScenario::new(scenario_seed, rules.to_string().as_bytes())?) } else { None };
    let genesis_state = match &scenario_retail {
        Some(scenario) => retail_genesis(scenario, rules, manifest, tier)?,
        None => state::genesis(rules, tier, priority)?,
    };
    let genesis_sha256 = economy_digest(retail, "STATE", "game-state", &genesis_state)?;
    if retail && manifest["genesisStateSha256"] != genesis_sha256 {
        return Err(RunnerError::new("WRONG_GENESIS", "Match manifest genesis digest differs from the resolved state"));
    }
    let mut events = vec![json!({
        "schemaVersion": version, "turn": "1", "sequence": "1", "type": "MATCH_START",
        "payload": {"genesisStateSha256": genesis_sha256},
    })];

    if retail {
        let homes: Vec<_> = genesis_state["customers"].as_array().expect("resolved customers").iter().map(|customer| {
            json!({"customerId":customer["customerId"],"homeId":customer["homeId"]})
        }).collect();
        events.push(json!({
            "schemaVersion":version,"turn":"1","sequence":"2","type":"TOWN_GENERATED",
            "payload":{"town":genesis_state["town"],"customerHomes":homes},
        }));
    }

    if setup.capture_delivered && !cfg!(any(test, feature = "delivered-capture")) {
        return Err(RunnerError::new("SETUP", "this build lacks the delivered-capture feature"));
    }
    #[cfg(any(test, feature = "delivered-capture"))]
    let mut receivers = Vec::new();
    let mut live = Vec::with_capacity(SEATS);
    for (seat, command) in setup.commands.into_iter().enumerate() {
        let mut init = json!({
            "matchIndex": manifest["matchIndex"], "seatId": dec(seat), "tierId": manifest["tierId"],
            "agentSeed": manifest["seats"][seat]["agentSeed"], "forecastEnabled": rules["forecastEnabled"],
            "limits": {"attempts": dec(budget), "turnCaps": rules["turnCaps"],
                "byteLimits": rules["runtime"]["byteLimits"]},
        });
        let mut config = if retail {
            let retail_rules = &rules["npc"]["retail"];
            for field in ["listing", "storeLimitPerSeat", "storeConstructionMgc", "storeUpkeepMgc",
                          "onlineSetupMgc", "onlineFulfilmentMgc", "physicalTravelLimit"] {
                init["retailRules"][field] = retail_rules[field].clone();
            }
            ProcessConfig::retail(command, init)
        } else {
            ProcessConfig::new(command, init)
        };
        config.timeouts = timeouts;
        config.forecast_fee_mgc = num(&rules["forecast"]["feeMgc"])?;
        #[cfg(any(test, feature = "delivered-capture"))]
        {
            let (sender, receiver) = std::sync::mpsc::channel();
            if setup.capture_delivered {
                receivers.push((seat, receiver));
                config.observation_capture = Some(sender);
            } else {
                #[cfg(test)]
                {
                    let index = num(&manifest["matchIndex"])? as usize;
                    crate::observation_agreement::CAPTURES.with_borrow_mut(|captures| captures.push((index, seat, receiver)));
                    config.observation_capture = Some(sender);
                }
            }
        }
        let spawn_started = setup.capture_delivered.then(std::time::Instant::now);
        let process = AgentProcess::spawn(config).map_err(|error| {
            if matches!(&error, agent_runtime::process::ProcessError::Spawn(cause)
                if cause.kind() == std::io::ErrorKind::OutOfMemory)
            {
                let code = if offline { "OFFLINE_HOST_RESOURCE_EXHAUSTION" } else { "HOST_RESOURCE_EXHAUSTION" };
                RunnerError::new(code, error.to_string())
            } else {
                RunnerError::from(error)
            }
        })?;
        live.push(Live {
            report: SeatReport {
                seat, pid: process.pid(), final_status: "ACTIVE".into(), failure_evidence: None,
                accepted_frames: 0, exit_code: None, killed: false,
                spawn_elapsed: spawn_started.map(|start| start.elapsed()),
            },
            process,
            match_bytes: 0,
        });
    }

    let mut scenario = Scenario::new(scenario_seed, rules);
    let mut state = genesis_state;
    let mut protocol = ProtocolLog::default();
    let mut observations_log = Vec::new();
    let mut gaps = Vec::new();

    for turn in 1..=turns {
        let context = if let Some(scenario) = &mut scenario_retail {
            let mut resolved = scenario.draw(turn)?;
            resolved["tierId"] = manifest["tierId"].clone();
            resolved["priorityBaseSeat"] = manifest["priorityBaseSeat"].clone();
            resolved
        } else {
            let draw = scenario.draw(turn)?;
            json!({
                "tierId": manifest["tierId"], "priorityBaseSeat": manifest["priorityBaseSeat"],
                "regime": draw.regime, "demandQty": dec(draw.demand_qty), "demandCapMgc": dec(draw.demand_cap_mgc),
                "forecastSignal": draw.forecast_signal, "scenarioSeed": manifest["scenarioSeed"],
            })
        };
        let sequence = events.last().unwrap()["sequence"].as_str().unwrap().to_owned();

        // Dry step with every ACTIVE Seat waiting: yields the START events and Observation digests.
        let active: Vec<usize> = (0..SEATS).filter(|seat| state["seats"][*seat]["status"] == "ACTIVE").collect();
        let dry_inputs: Vec<Value> = active.iter().enumerate()
            .map(|(order, seat)| json!({"seatId": dec(seat), "message": wait_message(version, turn, order as u16 + 1)})).collect();
        let dry_sizes = if retail {
            dry_inputs.iter().map(|input| dec(input["message"].to_string().len())).collect()
        } else {
            vec![dec(57); dry_inputs.len()]
        };
        let dry = step(rules, &state, &context, &sequence, &dry_inputs, &dry_sizes, &[])?;
        let dry_events = dry["events"].as_array().unwrap();
        let expected = seat_hashes(dry_events);
        let rebuilt = if retail {
            state::retail_observations(&state, rules, turn, budget, dry_events)?
        } else {
            state::observations(&state, rules, turn, budget, dry_events)?
        };
        #[cfg(test)]
        let rebuilt = {
            let mut rebuilt = rebuilt;
            if crate::observation_agreement::ALTER_FIRST.replace(false) {
                rebuilt[0].1["cashMgc"] = dec(1);
            }
            rebuilt
        };
        let delivered: Vec<_> = rebuilt.into_iter().map(|(seat, observation)| {
            let digest = economy_digest(retail, "OBSERVATION", "observation", &observation)?;
            Ok((seat, observation, digest))
        }).collect::<Result<_>>()?;
        let mut actual = delivered.iter().map(|(seat, _, digest)| (*seat, digest));
        for (seat, digest) in &expected {
            if actual.next() != Some((*seat, digest)) {
                return Err(RunnerError::new("OBSERVATION_MISMATCH",
                    format!("Turn {turn} Seat {seat}: rebuilt Observation differs from the engine digest")));
            }
        }
        if let Some((seat, _)) = actual.next() {
            return Err(RunnerError::new("OBSERVATION_MISMATCH",
                format!("Turn {turn} Seat {seat}: rebuilt Observation has no engine commitment")));
        }

        let mut turn_inputs = Vec::new();
        let mut turn_sizes = Vec::new();
        let mut failures = Vec::new();
        for (seat, observation, digest) in delivered {
            let seat_live = &mut live[seat];
            let outcome = seat_live.process.turn(turn, &observation)?;
            if outcome.observation_sha256.map(hex::encode).as_deref() != Some(digest.as_str()) {
                return Err(RunnerError::new("OBSERVATION_MISMATCH",
                    format!("Turn {turn} Seat {seat}: host digest differs from the engine digest")));
            }
            observations_log.push(json!({"turn": dec(turn), "seatId": dec(seat), "observation": observation}));
            let mut counters = ByteCounters { match_bytes: seat_live.match_bytes, ..ByteCounters::default() };
            for raw in &outcome.accepted_frames {
                turn_inputs.push(protocol.accept(turn, seat, raw.as_bytes(), &mut counters, retail)?);
                turn_sizes.push(dec(raw.len()));
            }
            if outcome.byte_counters != counters {
                return Err(RunnerError::new("BYTE_COUNTER_MISMATCH", "host counters differ from recorded frames"));
            }
            seat_live.match_bytes = counters.match_bytes;
            seat_live.report.accepted_frames += outcome.accepted_frames.len();
            if let Some(failure) = outcome.failure_evidence {
                let reason = failure.code;
                // The engine derives protocol violations from transport-accepted inputs.
                if reason != "PROTOCOL_VIOLATION" {
                    failures.push(json!({"beforeInput": dec(turn_inputs.len()), "seatId": dec(seat), "reason": reason}));
                }
                seat_live.report.final_status = "INACTIVE".into();
                if matches!(reason, "MALFORMED" | "BYTE_LIMIT" | "MESSAGE_LIMIT")
                    && !protocol.reject(&failure, &rules["runtime"]["byteLimits"])?
                {
                    gaps.push(format!("Turn {turn} Seat {seat}: captured payload does not establish {reason} in the byte-counter sidecar"));
                }
                seat_live.report.failure_evidence = Some(failure);
            }
        }

        let real = step(rules, &state, &context, &sequence, &turn_inputs, &turn_sizes, &failures)?;
        let real_events = real["events"].as_array().unwrap();
        if seat_hashes(real_events) != expected {
            return Err(RunnerError::new("OBSERVATION_MISMATCH",
                format!("Turn {turn}: the real step issued different Observations")));
        }
        events.extend(real_events.iter().cloned());
        state = real["state"].clone();
    }

    let mut seats = Vec::new();
    for mut seat in live {
        let finished = seat.process.finish();
        seat.report.exit_code = finished.exit_code;
        seat.report.killed = finished.killed;
        seats.push(seat.report);
    }
    let mut delivered = Vec::new();
    #[cfg(any(test, feature = "delivered-capture"))]
    for (seat, receiver) in receivers {
        for bytes in receiver.try_iter() {
            let frame = canonical_codec::parse_json(&bytes)?;
            delivered.push(Delivered { seat, turn: num(&frame["turn"])? as u16, bytes });
        }
    }
    let end = events.last().filter(|event| event["type"] == "MATCH_END")
        .ok_or_else(|| RunnerError::new("MATCH_END", "the engine did not emit MATCH_END"))?;
    let final_marks = end["payload"]["finalMarks"].as_array().cloned().unwrap_or_default();
    let mut terminal_balances = json!({
        "FACILITY": state["sinks"]["FACILITY"], "FEE": state["sinks"]["FEE"],
        "RECIPE": state["sinks"]["RECIPE"], "SEIZURE": state["sinks"]["SEIZURE"],
        "agents": state["seats"].as_array().unwrap().iter().map(|seat| seat["cashMgc"].clone()).collect::<Vec<_>>(),
        "npcTreasuryMgc": state["npcTreasuryMgc"],
        "rawPoolMgc": state["pools"]["RAW"]["reserveMgc"], "partPoolMgc": state["pools"]["PART"]["reserveMgc"],
    });
    if retail {
        terminal_balances.as_object_mut().expect("balance object").remove("npcTreasuryMgc");
        terminal_balances["GENESIS_PART"] = state["sinks"]["GENESIS_PART"].clone();
        let wallets: Vec<_> = state["customers"].as_array().expect("resolved customers").iter().map(|customer| {
            json!({"customerId":customer["customerId"],"walletMgc":customer["walletMgc"]})
        }).collect();
        terminal_balances["npcWallets"] = json!(wallets);
    }
    Ok(Played {
        genesis_sha256, events,
        inputs: protocol.inputs, observations: observations_log, frames: protocol.frames,
        terminal_balances, final_marks, final_state: state, seats, gaps, delivered,
    })
}

fn economy_digest(retail: bool, domain: &str, schema: &str, value: &Value) -> Result<String> {
    if retail {
        Ok(hex::encode(canonical_codec::sha256_json::retail(
            domain, schema, value.to_string().as_bytes(), "0.9",
        )?))
    } else {
        typed(schema, domain, value)
    }
}

/// The typed STATE digest a retail Match manifest commits to, resolved from the Scenario seed.
pub(crate) fn retail_genesis_sha(rules: &Value, scenario_seed: &str, tier: u8) -> Result<String> {
    let seed: B256 = scenario_seed.parse().map_err(|_| RunnerError::new("SCHEMA", "invalid scenarioSeed"))?;
    let scenario = RetailScenario::new(seed, rules.to_string().as_bytes())?;
    economy_digest(true, "STATE", "game-state", &scenario.initial_state(tier)?)
}

fn retail_genesis(scenario: &RetailScenario, rules: &Value, manifest: &Value, tier: u8) -> Result<Value> {
    let genesis = scenario.genesis();
    let runtime = economy_digest(true, "RUNTIME_CONFIGURATION", "runtime-configuration", &rules["runtime"])?;
    if manifest["rulesetSha256"] != genesis["rulesetSha256"] || manifest["runtimeConfigurationSha256"] != runtime {
        return Err(RunnerError::new("WRONG_COMMITMENT", "Match Ruleset or Runtime configuration differs from the anchor"));
    }
    if manifest["priorityBaseSeat"] != genesis["priorityBaseSeat"] {
        return Err(RunnerError::new("PRIORITY_BASE_MISMATCH", "Match priority differs from Stream 19"));
    }
    scenario.initial_state(tier)
}

