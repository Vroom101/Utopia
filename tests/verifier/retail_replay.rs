use super::*;

pub(super) fn rules() -> Value {
    serde_json::from_str(include_str!("../../fixtures/golden/retail/ruleset-0.9.p20.json")).unwrap()
}

pub(super) fn manifest() -> Value {
    serde_json::from_str(include_str!("../schema/fixtures/retail/valid/match-manifest--retail.json")).unwrap()
}

pub(super) fn rebased_trace(manifest: &Value, events: &[Value]) -> Vec<u8> {
    framed_trace(manifest, events, json!({"schemaVersion": "0.9", "type": "TRACE_END",
        "status": "VOIDED", "reason": "HOST_CRASH"}))
}

pub(super) fn framed_trace(manifest: &Value, events: &[Value], end: Value) -> Vec<u8> {
    let manifest_hash = codec::sha256_json::retail("MATCH_MANIFEST", "match-manifest",
        &serde_json::to_vec(manifest).unwrap(), "0.9").unwrap();
    let mut previous = codec::sha256_event_genesis(&manifest_hash);
    let mut records = vec![json!({"schemaVersion": "0.9", "type": "TRACE_HEADER",
        "matchManifestSha256": hex::encode(manifest_hash)})];
    for (index, event) in events.iter().enumerate() {
        let mut event = event.clone();
        event["sequence"] = decimal(index + 1);
        previous = codec::sha256_event::retail(&previous, &serde_json::to_vec(&event).unwrap(), "0.9").unwrap();
        records.push(json!({"schemaVersion": "0.9", "type": "EVENT", "eventSha256": hex::encode(previous), "event": event}));
    }
    records.push(end);
    records.iter().map(Value::to_string).collect::<Vec<_>>().join("\n").into_bytes()
}

fn resolve_setup(events: &[Value]) -> Result<u128> {
    let rules = rules();
    let manifest = manifest();
    let trace = Trace::read(&rebased_trace(&manifest, events), &manifest)?;
    let mut replay = Match::new(&rules, &manifest, trace)?;
    replay.turn = 3;
    replay.seats[0].intents.push(json!({"type": "configure_sales", "outlet": {"channel": "ONLINE"},
        "askMgc": "120000", "stockTargetQty": "0"}));
    replay.resolve()?;
    Ok(replay.seats[0].cash)
}

#[test]
fn retail_rebased_first_online_setup_omission_fails_retail_setup_cost() {
    let mut expected: Vec<Value> = serde_json::from_str(include_str!("../../fixtures/verifier/retail-first-online-setup.json")).unwrap();
    expected.remove(1);
    assert_eq!(resolve_setup(&expected), Err("RETAIL_SETUP_COST"));
}

#[test]
fn retail_first_online_setup_at_zero_target_reconciles_cash() {
    let expected = serde_json::from_str::<Vec<Value>>(include_str!("../../fixtures/verifier/retail-first-online-setup.json")).unwrap();
    assert_eq!(resolve_setup(&expected), Ok(9_919_000));
}

#[test]
fn retail_genesis_is_regenerated_from_rules_and_seed() {
    let rules = rules();
    let manifest = manifest();
    let trace = Trace::read(&rebased_trace(&manifest, &[]), &manifest).unwrap();
    let replay = Match::new(&rules, &manifest, trace).unwrap();
    assert_eq!(replay.state_digest().unwrap(), manifest["genesisStateSha256"]);
}

#[test]
fn retail_start_rejects_same_total_reallocated_demand() {
    let vector: Value = serde_json::from_str(include_str!("../../fixtures/golden/retail/scenario-rng.json")).unwrap();
    let mut allocations = vector["turns"][0]["allocations"].clone();
    let source = allocations.as_array().unwrap().iter().position(|row| row["assignedQty"] == "1").unwrap();
    let target = allocations.as_array().unwrap().iter().position(|row| row["assignedQty"] == "0").unwrap();
    allocations[source]["assignedQty"] = decimal(0);
    allocations[target]["assignedQty"] = decimal(1);
    let events = [
        json!({"schemaVersion":"0.9","turn":"1","type":"REGIME_UPDATED","payload":{"regime":"HIGH"}}),
        json!({"schemaVersion":"0.9","turn":"1","type":"NPC_DEMAND_DRAWN","payload":{"qty":"20","allocations":allocations}}),
    ];
    let rules = rules();
    let manifest = manifest();
    let trace = Trace::read(&rebased_trace(&manifest, &events), &manifest).unwrap();
    let mut replay = Match::new(&rules, &manifest, trace).unwrap();
    replay.turn = 1;
    assert_eq!(replay.start(), Err("NPC_DEMAND_MISMATCH"));
}

pub(super) fn clearing_events() -> Vec<Value> {
    let vector: Value = serde_json::from_str(include_str!("../../fixtures/golden/retail/scenario-rng.json")).unwrap();
    let mut events = vec![
        json!({"schemaVersion":"0.9","turn":"1","type":"REGIME_UPDATED","payload":{"regime":"HIGH"}}),
        json!({"schemaVersion":"0.9","turn":"1","type":"NPC_DEMAND_DRAWN","payload":{"qty":"20","allocations":vector["turns"][0]["allocations"]}}),
    ];
    events.extend(serde_json::from_str::<Vec<Value>>(include_str!("../../fixtures/verifier/retail-online-clearing.json")).unwrap());
    events
}

fn replay_clearing(events: &[Value]) -> Result<(u128, u128, u128)> {
    replay_clearing_with(events, "20000", None, false)
}

fn replay_clearing_with(events: &[Value], ask: &str, wallet: Option<u128>, inactive: bool) -> Result<(u128, u128, u128)> {
    let rules = rules();
    let manifest = manifest();
    let trace = Trace::read(&rebased_trace(&manifest, events), &manifest)?;
    let mut replay = Match::new(&rules, &manifest, trace)?;
    replay.turn = 1;
    replay.start()?;
    replay.seats[0].inventory[2] = 1;
    replay.seats[0].intents.push(json!({"type":"configure_sales","outlet":{"channel":"ONLINE"},
        "askMgc":ask,"stockTargetQty":"1"}));
    replay.resolve()?;
    if let Some(wallet) = wallet {
        *replay.retail.as_mut().unwrap().wallet(17) = wallet;
    }
    if inactive {
        replay.seats[0].status = Status::Inactive;
    }
    replay.clear()?;
    replay.retail_record()?;
    Ok((replay.seats[0].cash, replay.seats[0].inventory[2], replay.sinks[0]))
}

#[test]
fn retail_reconstructs_online_winner_and_atomic_settlement() {
    assert_eq!(replay_clearing(&clearing_events()), Ok((9_935_000, 0, 5_000)));
}

#[test]
fn retail_rebased_missing_online_fulfilment_is_rejected() {
    let mut events = clearing_events();
    events.remove(9);
    assert_eq!(replay_clearing(&events), Err("NPC_FULFILMENT_MISSING"));
}

#[test]
fn retail_rebased_purchase_claims_distinguish_order_price_stock_and_online_order() {
    for (customer, ask, expected) in [
        ("18", "20000", "NPC_PURCHASE_ORDER"),
        ("17", "21000", "NPC_POSTED_PRICE"),
        ("0", "20000", "NPC_ONLINE_ORDER"),
    ] {
        let mut events = clearing_events();
        events[8]["payload"]["from"]["customerId"] = json!(customer);
        events[8]["payload"]["amountMgc"] = json!(ask);
        events[10]["payload"]["customerId"] = json!(customer);
        events[10]["payload"]["askMgc"] = json!(ask);
        assert_eq!(replay_clearing(&events), Err(expected), "{customer} {ask}");
    }
    let mut duplicate = clearing_events();
    let mut extra = duplicate[8..].to_vec();
    extra[2]["payload"]["grossTransferSequence"] = decimal(12);
    extra[2]["payload"]["fulfilment"]["feeTransferSequence"] = decimal(13);
    duplicate.extend(extra);
    assert_eq!(replay_clearing(&duplicate), Err("NPC_RESERVATION_DEPLETED"));

    let mut wrong_stock = clearing_events();
    wrong_stock[6]["payload"]["qty"] = decimal(2);
    assert_eq!(replay_clearing(&wrong_stock), Err("RETAIL_STOCK_MISMATCH"));
}

#[test]
fn retail_rebased_ineligible_nonpositive_and_overspending_claims_are_rejected() {
    for (ask, expected) in [("200000", "NPC_INELIGIBLE_SALE"), ("140000", "NPC_UTILITY_MISMATCH")] {
        let mut events = clearing_events();
        for index in [4, 7, 10] {
            events[index]["payload"]["askMgc"] = json!(ask);
        }
        events[8]["payload"]["amountMgc"] = json!(ask);
        assert_eq!(replay_clearing_with(&events, ask, None, false), Err(expected));
    }
    assert_eq!(replay_clearing_with(&clearing_events(), "20000", Some(19_999), false), Err("NPC_WALLET_OVERSPEND"));
    let inactive = clearing_events().into_iter().enumerate().filter_map(|(index, event)|
        (!(6..=7).contains(&index)).then_some(event)).collect::<Vec<_>>();
    assert_eq!(replay_clearing_with(&inactive, "20000", None, true), Err("RETAIL_SELLER_STATUS"));
}

#[test]
fn retail_rebased_purchase_requires_the_complete_sequence_and_fee_amount() {
    let mut missing = clearing_events();
    missing.truncate(8);
    assert_eq!(replay_clearing(&missing), Err("NPC_UTILITY_MISMATCH"));
    let mut wrong_fee = clearing_events();
    wrong_fee[9]["payload"]["amountMgc"] = decimal(3000);
    wrong_fee[10]["payload"]["fulfilment"]["feeMgc"] = decimal(3000);
    assert_eq!(replay_clearing(&wrong_fee), Err("NPC_FULFILMENT_COST"));
}

#[test]
fn retail_rebased_duplicate_first_online_setup_fails_retail_setup_cost() {
    let mut expected: Vec<Value> = serde_json::from_str(include_str!("../../fixtures/verifier/retail-first-online-setup.json")).unwrap();
    expected.insert(2, expected[1].clone());
    assert_eq!(resolve_setup(&expected), Err("RETAIL_SETUP_COST"));
}

fn event_case(name: &str) -> Vec<Value> {
    let vectors: Value = serde_json::from_str(include_str!("../../fixtures/golden/retail/event-order.json")).unwrap();
    vectors["cases"].as_array().unwrap().iter().find(|case| case["name"] == name).unwrap()["events"]
        .as_array().unwrap().clone()
}

fn charge_after_store(events: &[Value], cash: u128, with_job: bool) -> Result<(u128, Status, usize)> {
    let rules = rules();
    let manifest = manifest();
    let trace = Trace::read(&rebased_trace(&manifest, events), &manifest)?;
    let mut replay = Match::new(&rules, &manifest, trace)?;
    replay.turn = 3;
    replay.seats[0].intents.push(json!({"type":"open_retail_store","siteId":"0","askMgc":"119000","stockTargetQty":"12"}));
    replay.resolve()?;
    replay.turn = 4;
    let state = &mut replay.seats[0];
    state.status = Status::Inactive;
    state.cash = cash;
    state.inventory = [2, 3, 4];
    state.facilities[2] = 1;
    if with_job {
        state.jobs.push(Job { id: 1, role: 2, qty: 2, inputs: [0, 4], fee: 13_000, start: 3, finish: 5 });
    }
    replay.charge()?;
    let state = &replay.seats[0];
    Ok((state.cash, state.status, state.outlets.len()))
}

#[test]
fn retail_store_cost_upkeep_and_bankruptcy_match_b05() {
    let fixture = |name| {
        let mut events = event_case("store construction");
        events.extend(event_case(name).into_iter().map(|mut event| {
            event["turn"] = decimal(4);
            event
        }));
        events
    };
    let charged = fixture("mandatory charges");
    assert!(matches!(charge_after_store(&charged, 8_275, false), Ok((0, Status::Inactive, 1))));
    let bankrupt = fixture("bankruptcy");
    assert!(matches!(charge_after_store(&bankrupt, 8_274, true), Ok((0, Status::Bankrupt, 0))));

    let mut wrong_build = charged.clone();
    wrong_build[1]["payload"]["amountMgc"] = decimal(211_000);
    assert_eq!(charge_after_store(&wrong_build, 8_275, false).err(), Some("RETAIL_CONSTRUCTION_COST"));
    let mut wrong_due = charged;
    wrong_due[4]["payload"]["amountMgc"] = decimal(6_475);
    wrong_due[5]["payload"]["storeUpkeepMgc"] = decimal(0);
    assert_eq!(charge_after_store(&wrong_due, 8_275, false).err(), Some("RETAIL_UPKEEP_COST"));
    assert_eq!(charge_after_store(&bankrupt, 8_275, true).err(), Some("RETAIL_BANKRUPTCY_MISMATCH"));
    let mut extra_destruction = bankrupt;
    extra_destruction[7]["payload"]["qty"] = decimal(5);
    assert_eq!(charge_after_store(&extra_destruction, 8_274, true).err(), Some("RETAIL_BANKRUPTCY_MISMATCH"));
}

pub(super) struct CompleteMatch {
    pub(super) manifest: Value,
    pub(super) events: Vec<Value>,
    pub(super) inputs: Vec<Value>,
    pub(super) observations: Vec<Value>,
    pub(super) frames: Vec<Value>,
    pub(super) end: Value,
}

impl CompleteMatch {
    pub(super) fn with_zero_target_ask(ask: &str) -> Self {
        Self::with_edits(ask, |_| {}, |_| {})
    }

    pub(super) fn with_edits(ask: &str, edit_genesis: impl FnOnce(&mut Value), edit_turns: impl FnOnce(&mut [Value])) -> Self {
        Self::with_state_edit(ask, edit_genesis, edit_turns, |_, _| {})
    }

    // `edit_state(turn, state)` runs on the producer state just before that Turn's digest is computed, so a
    // semantic tamper of the committed state carries a correctly recomputed digest.
    pub(super) fn with_state_edit(ask: &str, edit_genesis: impl FnOnce(&mut Value), edit_turns: impl FnOnce(&mut [Value]),
        mut edit_state: impl FnMut(usize, &mut Value)) -> Self {
        let mut state: Value = serde_json::from_str(include_str!("../schema/fixtures/retail/valid/game-state--genesis.json")).unwrap();
        edit_genesis(&mut state);
        let visibility: Value = serde_json::from_str(include_str!("../../fixtures/golden/retail/observation-visibility.json")).unwrap();
        let snapshot = &visibility["cases"][0]["frame"]["observation"];
        let mut turns: Vec<Value> = serde_json::from_str(include_str!("../../fixtures/verifier/retail-dev-seed-1-turns.json")).unwrap();
        edit_turns(&mut turns);
        let end = serde_json::from_str(include_str!("../schema/fixtures/retail/valid/match-trace--end.json")).unwrap();
        let mut fixture = Self { manifest: manifest(), events: Vec::new(), inputs: Vec::new(),
            observations: Vec::new(), frames: Vec::new(), end };
        fixture.manifest["genesisStateSha256"] = decimal(hex::encode(retail_digest(&state, "STATE", "game-state").unwrap()));
        fixture.push(1, "MATCH_START", json!({"genesisStateSha256": fixture.manifest["genesisStateSha256"]}));
        let homes = state["customers"].as_array().unwrap().iter().map(|customer| {
            json!({"customerId": customer["customerId"], "homeId": customer["homeId"]})
        }).collect::<Vec<_>>();
        fixture.push(1, "TOWN_GENERATED", json!({"town": state["town"], "customerHomes": homes}));
        let no_sales = json!({"filledQty": "0", "lowestAcceptedAskMgc": null, "highestAcceptedAskMgc": null});
        let mut raw = n(&state["pools"]["RAW"]["reserveQty"]).unwrap();
        for (offset, draws) in turns.iter().enumerate() {
            let turn = offset + 1;
            state["turn"] = decimal(turn);
            state["phase"] = json!("RECORD");
            state["shockNotices"] = json!([]);
            if !draws[2].is_null() {
                let direction = draws[2][0].as_str().unwrap();
                let requested = raw * u128::from(draws[2][1].as_u64().unwrap()) / 100;
                let initial = raw;
                raw = if direction == "DRAIN" { raw - requested.min(raw.saturating_sub(2000)) }
                    else { raw + requested.min(16000u128.saturating_sub(raw)) };
                let realized = initial.abs_diff(raw);
                fixture.push(turn, "SHOCK_APPLIED", json!({"direction": direction, "requestedQty": decimal(requested),
                    "realizedQty": decimal(realized), "previousReserveQty": decimal(initial), "newReserveQty": decimal(raw)}));
                state["pools"]["RAW"]["reserveQty"] = decimal(raw);
                state["shockNotices"] = json!([{"direction": direction.to_ascii_lowercase(), "realizedQty": decimal(realized)}]);
            }
            state["regime"] = draws[0].clone();
            fixture.push(turn, "REGIME_UPDATED", json!({"regime": draws[0]}));
            let mut assigned = [0u32; 96];
            for id in draws[1].as_array().unwrap() {
                assigned[id.as_u64().unwrap() as usize] += 1;
            }
            let qty = decimal(draws[1].as_array().unwrap().len());
            state["retailDemandQty"] = qty.clone();
            let delta = match draws[0].as_str().unwrap() { "LOW" => -15_000, "HIGH" => 14_000, _ => 0 };
            for (id, customer) in state["customers"].as_array_mut().unwrap().iter_mut().enumerate() {
                let wtp = customer["baseWtpMgc"].as_str().unwrap().parse::<i32>().unwrap() + delta;
                customer["turnDemand"] = json!({"assignedQty": decimal(assigned[id]), "remainingQty": decimal(assigned[id]),
                    "wtpMgc": decimal(wtp)});
            }
            fixture.push(turn, "NPC_DEMAND_DRAWN", json!({"qty": qty, "allocations": assigned.iter().enumerate()
                .map(|(id, qty)| json!({"customerId": decimal(id), "assignedQty": decimal(qty)})).collect::<Vec<_>>() }));

            for seat in 0..6 {
                let mut observation = snapshot.clone();
                observation["remainingAttempts"] = decimal(50);
                observation["cashMgc"] = state["seats"][seat]["cashMgc"].clone();
                observation["pools"] = state["pools"].clone();
                observation["shockNotices"] = state["shockNotices"].clone();
                observation["previousChannelSales"] = state["previousChannelSales"].clone();
                if seat == 0 && turn > 1 {
                    observation["remainingAttempts"] = decimal(49);
                    observation["ownOutlets"] = json!([{"outlet":{"channel":"ONLINE"},"status":"SUSPENDED","askMgc":ask,
                        "stockQty":"0","stockTargetQty":"0","unmetTargetQty":"0","location":null}]);
                }
                fixture.observations.push(json!({"turn": decimal(turn), "seatId": decimal(seat), "observation": observation}));
                fixture.push(turn, "OBSERVATION_ISSUED", json!({"seat": decimal(seat), "observationSha256":
                    hex::encode(retail_digest(&observation, "OBSERVATION", "observation").unwrap())}));
            }
            for seat in 0..6 {
                let agent = &mut state["seats"][seat];
                for field in ["agentBytes", "agentMessages"] {
                    agent["turnCounters"][field] = decimal(0);
                }
                agent["turnCounters"]["economicIntents"] = decimal(0);
                if seat == 0 && turn == 1 {
                    let intent = json!({"type": "configure_sales", "outlet": {"channel": "ONLINE"}, "askMgc": ask, "stockTargetQty": "0"});
                    fixture.frame(turn, seat, agent, "INTENT", Some(intent.clone()));
                    fixture.push(turn, "INTENT_COLLECTED", json!({"seat":"0","intentIndex":"0","intent":intent,
                        "attemptsUsed":"1","attemptsRemaining":"49"}));
                    agent["attemptsUsed"] = decimal(1);
                    agent["turnCounters"]["economicIntents"] = decimal(1);
                }
                fixture.frame(turn, seat, agent, "WAIT", None);
                fixture.push(turn, "WAIT_RECEIVED", json!({"seat": decimal(seat)}));
                agent["waitReceived"] = json!(true);
            }
            if turn == 1 {
                let actions: Vec<Value> = serde_json::from_str(include_str!("../../fixtures/verifier/retail-first-online-setup.json")).unwrap();
                for mut event in actions {
                    if event["type"] == "SALES_CONFIGURED" {
                        event["payload"]["askMgc"] = json!(ask);
                    }
                    fixture.push(turn, event["type"].as_str().unwrap(), event["payload"].clone());
                }
                state["seats"][0]["outlets"] = json!([{"outlet":{"channel":"ONLINE"},"activationTurn":"1","askMgc":ask,
                    "stockTargetQty":"0","stockQty":"0"}]);
                state["seats"][0]["cashMgc"] = decimal(9_919_000);
                state["sinks"]["FEE"] = decimal(1000);
                state["sinks"]["FACILITY"] = decimal(80_000);
            }
            state["previousChannelSales"] = json!({"STORE": no_sales, "ONLINE": no_sales});
            edit_state(turn, &mut state);
            fixture.push(turn, "TURN_STATE_DIGEST", json!({"stateSha256": hex::encode(retail_digest(&state, "STATE", "game-state").unwrap())}));
        }
        fixture.push(60, "MATCH_END", json!({"finalMarks": (0..6).map(|seat| {
            let cash = &state["seats"][seat]["cashMgc"];
            json!({"seat": decimal(seat), "cashMgc": cash, "salvageMgc": "0", "finalMarkMgc": cash,
                "profitMgc": if seat == 0 { "-81000" } else { "0" }})
        }).collect::<Vec<_>>()}));
        fixture.end["terminalBalances"]["rawPoolMgc"] = state["pools"]["RAW"]["reserveMgc"].clone();
        fixture.end["terminalBalances"]["agents"][0] = decimal(9_919_000);
        fixture.end["terminalBalances"]["FEE"] = decimal(1000);
        fixture.end["terminalBalances"]["FACILITY"] = decimal(80_000);
        fixture.end["terminalBalances"]["GENESIS_PART"] = state["sinks"]["GENESIS_PART"].clone();
        fixture.end["terminalBalances"]["partPoolMgc"] = state["pools"]["PART"]["reserveMgc"].clone();
        fixture.end["terminalBalances"]["npcWallets"] = json!(state["customers"].as_array().unwrap().iter().map(|customer| {
            json!({"customerId": customer["customerId"], "walletMgc": customer["walletMgc"]})
        }).collect::<Vec<_>>());
        fixture
    }

    fn push(&mut self, turn: usize, kind: &str, payload: Value) {
        self.events.push(json!({"schemaVersion":"0.9","turn":decimal(turn),"type":kind,"payload":payload}));
    }

    fn frame(&mut self, turn: usize, seat: usize, agent: &mut Value, kind: &str, intent: Option<Value>) {
        let mut message = json!({"schemaVersion":"0.9","turn":decimal(turn),"id":if intent.is_some() { "1" } else { "2" },"type":kind});
        if let Some(intent) = intent {
            message["intent"] = intent;
        }
        let bytes = serde_json::to_vec(&message).unwrap();
        let stats = |agent: &Value| json!({"turnMessages":agent["turnCounters"]["agentMessages"],
            "turnBytes":agent["turnCounters"]["agentBytes"],"matchBytes":agent["matchAgentBytes"]});
        let before = stats(agent);
        for (field, inc) in [("agentMessages", 1), ("agentBytes", bytes.len())] {
            let old: usize = number(&agent["turnCounters"][field]).unwrap();
            agent["turnCounters"][field] = decimal(old + inc);
        }
        let old: usize = number(&agent["matchAgentBytes"]).unwrap();
        agent["matchAgentBytes"] = decimal(old + bytes.len());
        self.frames.push(json!({"turn": decimal(turn), "seatId": decimal(seat), "beforeInput": decimal(self.inputs.len()),
            "rawPayloadHex":hex::encode(bytes), "failure":null,"countersBefore":before,"countersAfter":stats(agent)}));
        self.inputs.push(json!({"seatId":decimal(seat),"message":message}));
    }

    pub(super) fn verify(&self) -> Result<[Score; SEATS]> {
        let trace = Trace::read(&framed_trace(&self.manifest, &self.events, self.end.clone()), &self.manifest)?;
        let sidecar = |schema, key: &str, rows: &[Value]| retail_document(schema,
            &serde_json::to_vec(&json!({"schemaVersion":"0.9", key: rows})).unwrap());
        run(&rules(), &self.manifest, trace, &sidecar("agent-inputs", "inputs", &self.inputs)?,
            &sidecar("observation-sidecar", "observations", &self.observations)?,
            &sidecar("byte-counter-sidecar", "frames", &self.frames)?)
    }
}

#[test]
fn retail_t35_coherently_substituted_recorded_action_replays_offline() {
    for ask in ["120000", "119000"] {
        let fixture = CompleteMatch::with_zero_target_ask(ask);
        let scores = fixture.verify().unwrap();
        assert_eq!((scores[0].profit, scores[0].attempts), (-81_000, 1));
        assert!(scores[1..].iter().all(|score| score.profit == 0 && score.attempts == 0));
    }
    let report = verify_versioned(&EvidenceFiles::new(), &json!({}), true);
    assert_eq!(report["execution"], "EXECUTION_NOT_VERIFIED");
    assert!(report["trustedFacts"].as_array().unwrap().iter().any(|fact| {
        fact.as_str().unwrap().contains("substitution of a recorded Agent action")
    }));
}

#[test]
fn retail_t30_rebased_observation_tamper_rejects_wrong_cash() {
    let mut fixture = CompleteMatch::with_zero_target_ask("120000");
    let row = &mut fixture.observations[0]["observation"];
    row["cashMgc"] = decimal(10_000_001);
    let changed = fixture.events.iter_mut().find(|event| event["type"] == "OBSERVATION_ISSUED").unwrap();
    changed["payload"]["observationSha256"] = decimal(hex::encode(retail_digest(row, "OBSERVATION", "observation").unwrap()));
    assert_eq!(fixture.verify().err(), Some("OBSERVATION_MISMATCH"));
}

#[test]
fn retail_rebased_genesis_tamper_distinguishes_town_and_homes_from_traits() {
    let check = |edit: fn(&mut Value), diagnostic| {
        let fixture = CompleteMatch::with_edits("120000", edit, |_| {});
        assert_eq!(fixture.verify().err(), Some(diagnostic));
    };
    check(|state| state["town"]["onlineHub"]["x"] = decimal(8), "TOWN_MISMATCH");
    check(|state| state["customers"][0]["homeId"] = decimal(13), "NPC_HOME_MISMATCH");
    check(|state| state["customers"][0]["baseWtpMgc"] = decimal(125_921), "NPC_GENESIS_TRAITS");
    check(|state| {
        state["customers"][0]["walletMgc"] = decimal(746_270);
        state["customers"][1]["walletMgc"] = decimal(932_835);
    }, "NPC_GENESIS_TRAITS");
    check(|state| {
        state["customers"][0]["walletMgc"] = decimal(746_270);
        state["expectedSupplyMgc"] = decimal(229_000_001);
    }, "NPC_GENESIS_TRAITS");
}

#[test]
fn retail_rebased_customer_set_rejects_missing_id() {
    let frozen: Value = serde_json::from_str(include_str!("../schema/fixtures/retail/valid/game-state--genesis.json")).unwrap();
    let mut claims = frozen["customers"].as_array().unwrap().iter().map(|row| {
        json!({"customerId":row["customerId"], "homeId":row["homeId"]})
    }).collect::<Vec<_>>();
    claims.pop();
    let manifest = manifest();
    let events = [
        json!({"schemaVersion":"0.9","turn":"1","type":"MATCH_START","payload":{"genesisStateSha256":manifest["genesisStateSha256"]}}),
        json!({"schemaVersion":"0.9","turn":"1","type":"TOWN_GENERATED","payload":{"town":frozen["town"],"customerHomes":claims}}),
    ];
    let rules = rules();
    let trace = Trace::read(&rebased_trace(&manifest, &events), &manifest).unwrap();
    let mut replay = Match::new(&rules, &manifest, trace).unwrap();
    let digest = replay.state_digest().unwrap();
    replay.turn = 1;
    assert_eq!(replay.retail_genesis(&digest, &manifest), Err("NPC_CUSTOMER_SET"));
}

#[test]
fn retail_rebased_scenario_regime_quantity_and_shock_tamper() {
    let check = |edit: fn(&mut [Value]), diagnostic| {
        let fixture = CompleteMatch::with_edits("120000", |_| {}, edit);
        assert_eq!(fixture.verify().err(), Some(diagnostic));
    };
    check(|turns| turns[0][0] = json!("NORMAL"), "NPC_REGIME_MISMATCH");
    check(|turns| { turns[0][1].as_array_mut().unwrap().push(json!(0)); }, "NPC_DEMAND_MISMATCH");
    check(|turns| { turns[0][1][0] = json!(0); }, "NPC_DEMAND_MISMATCH");
    check(|turns| {
        let shock = turns.iter_mut().find(|turn| !turn[2].is_null()).unwrap();
        let original = shock[2][1].as_u64().unwrap();
        shock[2][1] = json!(if original == 10 { 9 } else { original + 1 });
    }, "SHOCK_MISMATCH");
}

#[test]
fn retail_rebased_final_marks_event_order_and_terminal_sink_tamper() {
    let mut fixture = CompleteMatch::with_zero_target_ask("120000");
    let last = fixture.events.last_mut().unwrap();
    last["payload"]["finalMarks"][0]["finalMarkMgc"] = decimal(9_920_000);
    last["payload"]["finalMarks"][0]["profitMgc"] = decimal(-80_000);
    assert_eq!(fixture.verify().err(), Some("FINAL_MARK_MISMATCH"));
    fixture.events.last_mut().unwrap()["payload"]["finalMarks"][0]["finalMarkMgc"] = decimal(9_919_000);
    fixture.events.last_mut().unwrap()["payload"]["finalMarks"][0]["profitMgc"] = decimal(-81_000);
    fixture.end["terminalBalances"]["GENESIS_PART"] = decimal(10_800_001);
    assert_eq!(fixture.verify().err(), Some("GENESIS_SINK_MISMATCH"));
    fixture.end["terminalBalances"]["GENESIS_PART"] = decimal(10_800_000);
    let first_wait = fixture.events.iter().position(|event| event["type"] == "WAIT_RECEIVED").unwrap();
    fixture.events.swap(first_wait, first_wait + 1);
    assert_eq!(fixture.verify().err(), Some("EVENT_ORDER"));
}

#[test]
fn retail_rebased_unrecorded_listing_change_is_rejected() {
    let mut fixture = CompleteMatch::with_zero_target_ask("120000");
    let index = fixture.events.iter().position(|event| event["type"] == "TURN_STATE_DIGEST").unwrap();
    let change = fixture.events.iter().find(|event| event["type"] == "SALES_CONFIGURED").unwrap().clone();
    fixture.events.insert(index, change);
    assert_eq!(fixture.verify().err(), Some("RETAIL_LISTING_UNAUTHORISED"));
}

fn setup_events() -> Vec<Value> {
    serde_json::from_str(include_str!("../../fixtures/verifier/retail-first-online-setup.json")).unwrap()
}

// T39/T40: the frozen event schema ties each transfer reason to its destination, so a setup fee sent
// to another sink and a transfer into the inert GENESIS_PART sink cannot be framed even with a rebuilt
// hash chain. These are structural rejections, kept distinct from the semantic setup-cost checks above.
#[test]
fn retail_rebased_misdirected_setup_and_genesis_sink_endpoint_fail_event_schema() {
    for (index, to) in [(1, json!({"kind": "FEE"})), (0, json!({"kind": "GENESIS_PART"}))] {
        let mut event = setup_events().remove(index);
        event["payload"]["to"] = to;
        event["sequence"] = decimal(1);
        let genesis = codec::sha256_event_genesis(&[0; 32]);
        let framed = codec::sha256_event::retail(&genesis, &serde_json::to_vec(&event).unwrap(), "0.9");
        assert_eq!(framed.map(|_| ()).map_err(|error| error.code), Err("SCHEMA"));
    }
}

// T13: evidence regenerated under a Ruleset whose typed digest is not the anchored one.
#[test]
fn retail_rebased_ruleset_substitution_fails_anchor_binding() {
    let manifest = manifest();
    let mut other = rules();
    other["forecastEnabled"] = json!(true);
    let trace = Trace::read(&rebased_trace(&manifest, &[]), &manifest).unwrap();
    assert_eq!(Match::new(&other, &manifest, trace).err(), Some("WRONG_COMMITMENT"));
}
