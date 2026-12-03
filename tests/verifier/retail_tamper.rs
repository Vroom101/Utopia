// Integration closure tamper cases T10, T11, T15, T18, T26 and the terminal-mark half of T31.
//
// Every expectation is hand-authored from the frozen B0 contract (docs/RULESET_0_9.md, the golden vectors and
// REV4 section 4), not read back from the verifier. Semantic cases rebuild the hash-linked trace with the
// tampered events (so version, schema and chain-link checks accept them) and, for committed state, recompute
// the digests, so the intended semantic check is the first one that can fail.
use super::collection::Protocol;
use super::retail_tests::{CompleteMatch, clearing_events, framed_trace, manifest, rebased_trace, rules};
use super::*;

fn opening_events() -> Vec<Value> {
    clearing_events()[..2].to_vec()
}

fn ledger(from: Value, to: Value, amount: &str, reason: &str) -> Value {
    json!({"schemaVersion":"0.9","turn":"1","type":"LEDGER_TRANSFER","payload":{"from":from,"to":to,
        "amountMgc":amount,"reason":reason}})
}

fn event(kind: &str, payload: Value) -> Value {
    json!({"schemaVersion":"0.9","turn":"1","type":kind,"payload":payload})
}

fn agent(seat: usize) -> Value {
    json!({"kind":"AGENT","seat":seat.to_string()})
}

// ---------------------------------------------------------------- T10: Forecast and sealed signal

fn forecast_context() -> (Value, Value) {
    let mut ruleset = rules();
    ruleset["forecastEnabled"] = json!(true);
    // The anchored digest is regenerated so the Ruleset binding accepts the forecast-enabled document.
    let mut manifest = manifest();
    manifest["rulesetSha256"] = decimal(hex::encode(retail_digest(&ruleset, "RULESET", "ruleset").unwrap()));
    (ruleset, manifest)
}

struct Wire {
    inputs: Vec<Value>,
    frames: Vec<Value>,
    messages: [usize; SEATS],
    bytes: [usize; SEATS],
}

impl Wire {
    fn send(&mut self, seat: usize, message: Value) {
        let raw = serde_json::to_vec(&message).unwrap();
        let counters = |wire: &Self| json!({"turnMessages": decimal(wire.messages[seat]),
            "turnBytes": decimal(wire.bytes[seat]), "matchBytes": decimal(wire.bytes[seat])});
        let before = counters(self);
        self.messages[seat] += 1;
        self.bytes[seat] += raw.len();
        self.frames.push(json!({"turn":"1","seatId":decimal(seat),"beforeInput":decimal(self.inputs.len()),
            "rawPayloadHex":hex::encode(&raw),"failure":null,"countersBefore":before,"countersAfter":counters(self)}));
        self.inputs.push(json!({"seatId":decimal(seat),"message":message}));
    }
}

fn forecast_request() -> Value {
    json!({"id":"3","schemaVersion":"0.9","tool":"forecast","turn":"1","type":"INFO_REQUEST"})
}

fn wait() -> Value {
    json!({"schemaVersion":"0.9","turn":"1","id":"2","type":"WAIT"})
}

// Seat 0 requests the forecast before waiting; every Seat then waits.
fn collect_forecast_turn(ruleset: &Value, manifest: &Value, after_demand: Vec<Value>) -> Result<(u128, u128)> {
    let mut events = opening_events();
    events.extend(after_demand);
    events.extend((0..SEATS).map(|seat| event("WAIT_RECEIVED", json!({"seat": decimal(seat)}))));
    let trace = Trace::read(&rebased_trace(manifest, &events), manifest)?;
    let mut replay = Match::new(ruleset, manifest, trace)?;
    let mut wire = Wire { inputs: Vec::new(), frames: Vec::new(), messages: [0; SEATS], bytes: [0; SEATS] };
    wire.send(0, forecast_request());
    for seat in 0..SEATS {
        wire.send(seat, wait());
    }
    let sidecar = |key: &str, rows: &[Value]| json!({"schemaVersion":"0.9", key: rows});
    let (inputs, observations, frames) = (sidecar("inputs", &wire.inputs), sidecar("observations", &[]),
        sidecar("frames", &wire.frames));
    let mut protocol = Protocol::new(&inputs, &observations, &frames, true)?;
    replay.turn = 1;
    replay.start()?;
    replay.collect(&mut protocol)?;
    Ok((replay.seats[0].cash, replay.seats[0].attempts))
}

// Hand-computed Markov projections from the P20 transition matrix (LOW row 70/25/5, HIGH row 5/25/70,
// denominators 100, 10 000 and 1 000 000). Each row lists LOW, NORMAL, HIGH.
const HIGH_SIGNAL: [[u64; 3]; 3] = [[5, 25, 70], [1075, 3625, 5300], [156_125, 413_125, 430_750]];
const LOW_SIGNAL: [[u64; 3]; 3] = [[70, 25, 5], [5300, 3625, 1075], [430_750, 413_125, 156_125]];

fn forecast_tail(signal: &str, projections: [[u64; 3]; 3], fee: &str, used: &str) -> Vec<Value> {
    let rows = projections.iter().zip([100u64, 10_000, 1_000_000]).map(|(row, denominator)| {
        json!({"LOW": decimal(row[0]), "NORMAL": decimal(row[1]), "HIGH": decimal(row[2]),
            "denominator": decimal(denominator)})
    }).collect::<Vec<_>>();
    vec![
        event("INFO_REQUESTED", json!({"seat":"0","tool":"forecast"})),
        ledger(agent(0), json!({"kind":"FEE"}), fee, "FORECAST_FEE"),
        event("INFO_RESPONDED", json!({"seat":"0","tool":"forecast","result":{"status":"ACCEPTED","signal":signal,
            "projections":rows},"attemptsUsed":used,"attemptsRemaining":decimal(50 - used.parse::<u32>().unwrap())})),
    ]
}

#[test]
fn retail_t10_forecast_matches_the_sealed_stream_7_signal_and_fee() {
    let (ruleset, manifest) = forecast_context();
    assert!(shared_schema::execute_retail(json!({"schemaVersion":"0.9","op":"validateRulesetSemantics",
        "input":{"ruleset":ruleset}})).is_ok(), "the forecast-enabled Ruleset used by the control must be valid");
    // Scenario 1 Turn 1: regime HIGH and sealed signal HIGH (frozen golden vector), fee 8 000 mGC.
    let control = collect_forecast_turn(&ruleset, &manifest, forecast_tail("HIGH", HIGH_SIGNAL, "8000", "1"));
    assert_eq!(control, Ok((10_000_000 - 8_000, 1)));
}

#[test]
fn retail_t10_forged_signal_fee_and_attempt_accounting_are_rejected() {
    let (ruleset, manifest) = forecast_context();
    // Forged signal with internally coherent projections for LOW instead of the regenerated HIGH.
    let forged = forecast_tail("LOW", LOW_SIGNAL, "8000", "1");
    assert_eq!(collect_forecast_turn(&ruleset, &manifest, forged), Err("WRONG_FORECAST"));
    // Correct signal with a rebuilt but wrong fee leg.
    let cheap = forecast_tail("HIGH", HIGH_SIGNAL, "7000", "1");
    assert_eq!(collect_forecast_turn(&ruleset, &manifest, cheap), Err("WRONG_FORECAST"));
    // Correct signal and fee, wrong Tool-attempt accounting.
    let recount = forecast_tail("HIGH", HIGH_SIGNAL, "8000", "2");
    assert_eq!(collect_forecast_turn(&ruleset, &manifest, recount), Err("WRONG_FORECAST"));
    // Correct signal with a tampered projection row.
    let mut projection = HIGH_SIGNAL;
    projection[1][0] += 1;
    projection[1][2] -= 1;
    assert_eq!(collect_forecast_turn(&ruleset, &manifest, forecast_tail("HIGH", projection, "8000", "1")),
        Err("WRONG_FORECAST"));
}

#[test]
fn retail_t10_disabled_forecast_cannot_reveal_the_sealed_signal() {
    // Shipped P20 has forecastEnabled false: the request is a recorded phase violation and reveals nothing.
    let (ruleset, manifest) = (rules(), manifest());
    assert_eq!(ruleset["forecastEnabled"], false);
    let violation = event("PROTOCOL_VIOLATION", json!({"seat":"0","reason":"PHASE","violations":"1"}));
    assert_eq!(collect_forecast_turn(&ruleset, &manifest, vec![violation]), Ok((10_000_000, 0)));
    // A trace that nevertheless answers with the signal, fee leg included, is a forecast fault.
    let leaked = forecast_tail("HIGH", HIGH_SIGNAL, "8000", "1");
    assert_eq!(collect_forecast_turn(&ruleset, &manifest, leaked), Err("WRONG_FORECAST"));
}

#[test]
fn retail_t10_observation_cannot_carry_the_sealed_signal() {
    // The Observation sidecar is a closed schema: a signal injected into a Seat payload cannot be framed even
    // though its digest is recomputed, so this is a structural (not semantic) rejection.
    let mut fixture = CompleteMatch::with_zero_target_ask("120000");
    let row = &mut fixture.observations[0]["observation"];
    row["forecastSignal"] = json!("HIGH");
    let changed = fixture.events.iter_mut().find(|event| event["type"] == "OBSERVATION_ISSUED").unwrap();
    changed["payload"]["observationSha256"] = decimal(hex::encode(retail_digest(row, "OBSERVATION", "observation").unwrap_or([0; 32])));
    assert_eq!(fixture.verify().err(), Some("SCHEMA"));
}

// ---------------------------------------------------------------- T11: explicit adapter-context forgery

fn context() -> Value {
    serde_json::from_str(include_str!("../schema/fixtures/retail/valid/retail-scenario-context--dev-seed-1.json")).unwrap()
}

fn units(context: &Value) -> Value {
    let mut ids = Vec::new();
    for row in context["allocations"].as_array().unwrap() {
        let quantity: usize = row["assignedQty"].as_str().unwrap().parse().unwrap();
        ids.extend(std::iter::repeat(row["customerId"].as_str().unwrap().parse::<usize>().unwrap()).take(quantity));
    }
    json!(ids)
}

#[test]
fn retail_t11_genuine_adapter_context_is_only_a_claim_that_matches_regeneration() {
    let context = context();
    let mut expected: Vec<usize> = units(&context).as_array().unwrap().iter().map(|id| id.as_u64().unwrap() as usize).collect();
    let mut recorded: Vec<usize> = serde_json::from_str::<Vec<Value>>(include_str!("../../fixtures/verifier/retail-dev-seed-1-turns.json"))
        .unwrap()[0][1].as_array().unwrap().iter().map(|id| id.as_u64().unwrap() as usize).collect();
    expected.sort_unstable();
    recorded.sort_unstable();
    assert_eq!(expected, recorded, "the frozen context equals the independently regenerated Turn 1 demand");
    assert!(CompleteMatch::with_zero_target_ask("120000").verify().is_ok());
}

#[test]
fn retail_t11_forged_consistent_adapter_demand_is_rejected_from_the_seed() {
    let mut forged = context();
    assert!(codec::validate_json::retail_anchored("retail-scenario-context", &serde_json::to_vec(&forged).unwrap(), "0.9").is_ok());
    let allocations = forged["allocations"].as_array_mut().unwrap();
    let source = allocations.iter().position(|row| row["assignedQty"] == "1").unwrap();
    let target = allocations.iter().position(|row| row["assignedQty"] == "0").unwrap();
    allocations[source]["assignedQty"] = decimal(0);
    allocations[target]["assignedQty"] = decimal(1);
    // Total demand, the quantity field and the schema all stay valid.
    assert_eq!(forged["retailDemandQty"], "20");
    assert!(codec::validate_json::retail_anchored("retail-scenario-context", &serde_json::to_vec(&forged).unwrap(), "0.9").is_ok());
    let draws = units(&forged);
    let fixture = CompleteMatch::with_edits("120000", |_| {}, |turns| turns[0][1] = draws);
    assert_eq!(fixture.verify().err(), Some("NPC_DEMAND_MISMATCH"));
}

#[test]
fn retail_t11_forged_consistent_adapter_genesis_wallets_and_traits_are_rejected() {
    // Wallets redistributed with the sum, treasury and supply untouched, and a trait changed, all rebuilt into
    // the Engine genesis, its digest and the Match manifest. The first divergence is the genesis regeneration.
    let fixture = CompleteMatch::with_edits("120000", |state| {
        let moved = 100_000u128;
        let first = n(&state["customers"][2]["walletMgc"]).unwrap();
        let second = n(&state["customers"][3]["walletMgc"]).unwrap();
        state["customers"][2]["walletMgc"] = decimal(first - moved);
        state["customers"][3]["walletMgc"] = decimal(second + moved);
        state["customers"][4]["channelPreference"] = json!("ONLINE");
    }, |_| {});
    assert_eq!(fixture.verify().err(), Some("NPC_GENESIS_TRAITS"));
}

// ---------------------------------------------------------------- T15: exact-tie outlet selection

// Seats `a` and `b` both list ONLINE at the same ask with one unit each, so customers 17 and 18 (the first two
// buyers in Turn 1 order; customer 17 is the first customer with demand) see identical utility and price at both
// outlets. Priority base 2 and Turn 1 give Seat 2 the first cyclic position: priority(seat) = (seat + 6 - 2) % 6.
// Hand-computed: Seat 0 has priority 4 and Seat 1 has priority 5, so Seat 0 wins the exact tie for customer 17
// and customer 18 takes Seat 1's unit. Seat 2 has priority 0, so it beats Seat 1 although Seat 1 has the lower
// number. `first` is the Seat credited with customer 17's purchase and `second` the one credited with customer 18's.
fn tie_events(sellers: [usize; 2], first: usize, second: usize) -> Vec<Value> {
    let mut events = opening_events();
    // Resolution order is cyclic from Seat 2.
    let mut ordered = sellers;
    ordered.sort_by_key(|seat| (seat + 6 - 2) % 6);
    for seat in ordered {
        events.push(ledger(agent(seat), json!({"kind":"FEE"}), "1000", "ACTION_FEE"));
        events.push(ledger(agent(seat), json!({"kind":"FACILITY"}), "80000", "ONLINE_SETUP"));
        events.push(event("SALES_CONFIGURED", json!({"seat":seat.to_string(),"intentIndex":"0","outlet":{"channel":"ONLINE"},
            "askMgc":"20000","stockTargetQty":"1"})));
        events.push(event("ACTION_ACCEPTED", json!({"seat":seat.to_string(),"intentIndex":"0"})));
    }
    for seat in sellers {
        events.push(event("OUTLET_STOCK_MOVED", json!({"seat":seat.to_string(),"outlet":{"channel":"ONLINE"},
            "direction":"TO_OUTLET","qty":"1"})));
        events.push(event("OUTLET_STOCK_RESERVED", json!({"seat":seat.to_string(),"outlet":{"channel":"ONLINE"},
            "qty":"1","askMgc":"20000"})));
    }
    for (customer, seat, destination) in [("17", first, ("4", "8")), ("18", second, ("3", "0"))] {
        let gross = events.len() + 1;
        events.push(ledger(json!({"kind":"NPC_WALLET","customerId":customer}), agent(seat), "20000", "NPC_PURCHASE"));
        events.push(ledger(agent(seat), json!({"kind":"FEE"}), "4000", "ONLINE_FULFILMENT"));
        events.push(event("NPC_PURCHASED", json!({"customerId":customer,"seat":seat.to_string(),"outlet":{"channel":"ONLINE"},
            "qty":"1","askMgc":"20000","grossTransferSequence":decimal(gross),"fulfilment":{"origin":{"x":"11","y":"9"},
            "destination":{"x":destination.0,"y":destination.1},"feeMgc":"4000","feeTransferSequence":decimal(gross + 1)}})));
    }
    events
}

fn replay_tie(sellers: [usize; 2], events: &[Value]) -> Result<[u128; 2]> {
    let (ruleset, manifest) = (rules(), manifest());
    let trace = Trace::read(&rebased_trace(&manifest, events), &manifest)?;
    let mut replay = Match::new(&ruleset, &manifest, trace)?;
    replay.turn = 1;
    replay.start()?;
    for seat in sellers {
        replay.seats[seat].inventory[2] = 1;
        replay.seats[seat].intents.push(json!({"type":"configure_sales","outlet":{"channel":"ONLINE"},
            "askMgc":"20000","stockTargetQty":"1"}));
    }
    replay.resolve()?;
    replay.clear()?;
    replay.retail_record()?;
    Ok(sellers.map(|seat| replay.seats[seat].cash))
}

#[test]
fn retail_t15_exact_tie_goes_to_the_earlier_cyclic_priority_seat() {
    // Each Seat makes exactly one sale: 10 000 000 - 1 000 - 80 000 + 20 000 - 4 000.
    let each = 10_000_000 - 81_000 + 16_000;
    assert_eq!(replay_tie([0, 1], &tie_events([0, 1], 0, 1)), Ok([each, each]));
    assert_eq!(replay_tie([1, 2], &tie_events([1, 2], 2, 1)), Ok([each, each]));
}

#[test]
fn retail_t15_rebased_tie_awarded_to_the_wrong_outlet_is_rejected() {
    assert_eq!(replay_tie([0, 1], &tie_events([0, 1], 1, 0)), Err("NPC_OUTLET_SELECTION"));
    // A numeric (lowest Seat number) tie rule is wrong under the cyclic priority.
    assert_eq!(replay_tie([1, 2], &tie_events([1, 2], 1, 2)), Err("NPC_OUTLET_SELECTION"));
}

// ---------------------------------------------------------------- T18: unauthorized wallet top-up

#[test]
fn retail_t18_wallet_credit_ledger_leg_cannot_be_framed_even_with_a_rebuilt_chain() {
    // The frozen event schema permits an NPC wallet only as the source of an NPC_PURCHASE transfer. A top-up leg
    // into a wallet is therefore a structural rejection, kept distinct from the semantic checks below.
    let mut event = ledger(agent(0), json!({"kind":"NPC_WALLET","customerId":"17"}), "1000", "NPC_PURCHASE");
    event["sequence"] = decimal(1);
    let genesis = codec::sha256_event_genesis(&[0; 32]);
    let framed = codec::sha256_event::retail(&genesis, &serde_json::to_vec(&event).unwrap(), "0.9");
    assert_eq!(framed.map(|_| ()).map_err(|error| error.code), Err("SCHEMA"));
}

#[test]
fn retail_t18_forged_wallet_credit_without_a_ledger_entry_fails_the_state_digest() {
    // Control first: the untampered Match passes. Then one wallet is credited in the committed state after
    // Turn 1 with no ledger entry, and every later state digest, being recomputed from that state, differs from
    // the verifier's own ledger-tracked wallets.
    assert!(CompleteMatch::with_zero_target_ask("120000").verify().is_ok());
    let fixture = CompleteMatch::with_state_edit("120000", |_| {}, |_| {}, |turn, state| {
        if turn >= 2 {
            let wallet = n(&state["customers"][5]["walletMgc"]).unwrap();
            state["customers"][5]["walletMgc"] = decimal(wallet + 1_000);
        }
    });
    assert_eq!(fixture.verify().err(), Some("WRONG_STATE_DIGEST"));
}

#[test]
fn retail_t18_forged_terminal_wallet_balance_is_a_wallet_funding_fault() {
    let mut fixture = CompleteMatch::with_zero_target_ask("120000");
    let wallets = fixture.end["terminalBalances"]["npcWallets"].as_array_mut().unwrap();
    let credited = n(&wallets[7]["walletMgc"]).unwrap() + 1_000;
    wallets[7]["walletMgc"] = decimal(credited);
    assert_eq!(fixture.verify().err(), Some("NPC_WALLET_FUNDING"));
}

// ---------------------------------------------------------------- T26: incorrect store activation Turn

fn store_events(activation_turn: &str, sale: bool) -> Vec<Value> {
    let mut events = opening_events();
    events.push(ledger(agent(0), json!({"kind":"FEE"}), "1000", "ACTION_FEE"));
    events.push(ledger(agent(0), json!({"kind":"FACILITY"}), "210000", "RETAIL_CONSTRUCTION"));
    events.push(event("RETAIL_STORE_BUILT", json!({"seat":"0","intentIndex":"0","siteId":"9","activationTurn":activation_turn,
        "askMgc":"60000","stockTargetQty":"1"})));
    events.push(event("ACTION_ACCEPTED", json!({"seat":"0","intentIndex":"0"})));
    if sale {
        // Customer 17 (home 16 at (4, 8)) is within travel distance 3 of site 9 at (3, 10).
        events.push(ledger(json!({"kind":"NPC_WALLET","customerId":"17"}), agent(0), "60000", "NPC_PURCHASE"));
        events.push(event("NPC_PURCHASED", json!({"customerId":"17","seat":"0","outlet":{"channel":"STORE","siteId":"9"},
            "qty":"1","askMgc":"60000","grossTransferSequence":"7","fulfilment":null})));
    }
    events
}

fn open_store_then_clear(events: &[Value]) -> Result<u128> {
    let (ruleset, manifest) = (rules(), manifest());
    let trace = Trace::read(&rebased_trace(&manifest, events), &manifest)?;
    let mut replay = Match::new(&ruleset, &manifest, trace)?;
    replay.turn = 1;
    replay.start()?;
    replay.seats[0].inventory[2] = 1;
    replay.seats[0].intents.push(json!({"type":"open_retail_store","siteId":"9","askMgc":"60000","stockTargetQty":"1"}));
    replay.resolve()?;
    replay.clear()?;
    replay.retail_record()?;
    Ok(replay.seats[0].cash)
}

#[test]
fn retail_t26_store_built_on_turn_one_activates_on_turn_two() {
    // Hand-computed: 10 000 000 less the 1 000 action fee and the 210 000 construction cost.
    assert_eq!(open_store_then_clear(&store_events("2", false)), Ok(10_000_000 - 211_000));
}

#[test]
fn retail_t26_rebased_incorrect_activation_turn_is_rejected() {
    assert_eq!(open_store_then_clear(&store_events("1", false)), Err("RETAIL_ACTIVATION_MISMATCH"));
    assert_eq!(open_store_then_clear(&store_events("3", false)), Err("RETAIL_ACTIVATION_MISMATCH"));
}

#[test]
fn retail_t26_rebased_sale_before_the_activation_turn_is_rejected() {
    assert_eq!(open_store_then_clear(&store_events("2", true)), Err("RETAIL_ACTIVATION_MISMATCH"));
}

fn activate_at(turn: u16, events: &[Value]) -> Result<()> {
    let (ruleset, manifest) = (rules(), manifest());
    let trace = Trace::read(&rebased_trace(&manifest, events), &manifest)?;
    let mut replay = Match::new(&ruleset, &manifest, trace)?;
    replay.seats[0].outlets.insert(retail::OutletKey::Store(9), retail::Outlet::pending(4, 60_000, 1));
    replay.turn = turn;
    replay.retail_activate()
}

#[test]
fn retail_t26_activation_event_must_occur_on_the_activation_turn() {
    let on_time = |turn: &str| json!({"schemaVersion":"0.9","turn":turn,"type":"RETAIL_STORE_ACTIVATED",
        "payload":{"seat":"0","siteId":"9"}});
    assert_eq!(activate_at(4, &[on_time("4")]), Ok(()));
    // Activated one Turn early, one Turn late, or never.
    assert_eq!(activate_at(3, &[]), Ok(()));
    assert_eq!(activate_at(4, &[on_time("3")]), Err("RETAIL_ACTIVATION_MISMATCH"));
    assert_eq!(activate_at(4, &[]), Err("RETAIL_ACTIVATION_MISMATCH"));
}

// ---------------------------------------------------------------- T31: terminal marks

// Seat 1 ends with 10 RAW, 5 PART and 2 GOODS: salvage 10x4 000 + 5x10 000 + 2x20 000 = 130 000 mGC.
fn replay_marks(edit: impl FnOnce(&mut Value)) -> Result<[Score; SEATS]> {
    let (ruleset, manifest) = (rules(), manifest());
    let mut marks: Vec<Value> = (0..SEATS).map(|seat| json!({"seat":decimal(seat),"cashMgc":"10000000","salvageMgc":"0",
        "finalMarkMgc":"10000000","profitMgc":"0"})).collect();
    marks[1] = json!({"seat":"1","cashMgc":"10000000","salvageMgc":"130000","finalMarkMgc":"10130000","profitMgc":"130000"});
    let mut payload = json!({"finalMarks": marks});
    edit(&mut payload);
    let end = event("MATCH_END", payload);
    let mut end = end;
    end["turn"] = decimal(60);
    let mut terminal: Value = serde_json::from_str(include_str!("../schema/fixtures/retail/valid/match-trace--end.json")).unwrap();
    terminal["terminalBalances"]["npcWallets"] = rules_wallets();
    let trace = Trace::read(&framed_trace(&manifest, &[end], terminal), &manifest)?;
    let mut replay = Match::new(&ruleset, &manifest, trace)?;
    replay.seats[1].inventory = [10, 5, 2];
    replay.turn = 60;
    replay.finish()
}

fn rules_wallets() -> Value {
    let scenario = crate::retail_scenario::Scenario::new(&rules(), manifest()["scenarioSeed"].as_str().unwrap().parse().unwrap()).unwrap();
    json!(scenario.customers.iter().enumerate().map(|(id, customer)| json!({"customerId": decimal(id),
        "walletMgc": decimal(customer.wallet)})).collect::<Vec<_>>())
}

#[test]
fn retail_t31_terminal_marks_apply_salvage_weights_and_signed_profit() {
    let scores = replay_marks(|_| {}).unwrap();
    assert_eq!(scores[1].profit, 130_000);
    assert!(scores.iter().enumerate().all(|(seat, score)| seat == 1 || score.profit == 0));
}

#[test]
fn retail_t31_rebased_terminal_mark_tampers_are_rejected() {
    let edits: [(&str, fn(&mut Value)); 5] = [
        ("salvage inflated and mark recomputed", |p| {
            p["finalMarks"][1]["salvageMgc"] = json!("130001");
            p["finalMarks"][1]["finalMarkMgc"] = json!("10130001");
            p["finalMarks"][1]["profitMgc"] = json!("130001");
        }),
        ("salvage ignored", |p| {
            p["finalMarks"][1]["salvageMgc"] = json!("0");
            p["finalMarks"][1]["finalMarkMgc"] = json!("10000000");
            p["finalMarks"][1]["profitMgc"] = json!("0");
        }),
        ("profit sign flipped", |p| p["finalMarks"][1]["profitMgc"] = json!("-130000")),
        ("marks of two Seats exchanged", |p| p["finalMarks"].as_array_mut().unwrap().swap(1, 2)),
        ("starting cash not subtracted", |p| p["finalMarks"][0]["profitMgc"] = json!("10000000")),
    ];
    for (name, edit) in edits {
        assert_eq!(replay_marks(edit).err(), Some("FINAL_MARK_MISMATCH"), "{name}");
    }
}
