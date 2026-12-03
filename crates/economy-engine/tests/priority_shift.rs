use std::collections::BTreeMap;

use economy_engine::step;
use serde_json::{Value, json};

const SEATS: usize = 6;
const ROLES: [&str; 3] = ["Producer", "Manufacturer", "Trader"];

fn fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/schema/fixtures/retail/valid")
        .join(name);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn rows(value: &Value) -> &[Value] {
    value.as_array().unwrap()
}

fn number(value: &Value) -> usize {
    value.as_str().unwrap().parse().unwrap()
}

fn decimal(value: usize) -> Value {
    json!(value.to_string())
}

fn plus(row: &mut Value, amount: usize) {
    *row = decimal(number(row) + amount);
}

fn distance(a: &Value, b: &Value) -> usize {
    number(&a["x"]).abs_diff(number(&b["x"])) + number(&a["y"]).abs_diff(number(&b["y"]))
}

fn initial_state() -> Value {
    let mut state = fixture("game-state--genesis.json");
    state["turn"] = json!("57");
    state["phase"] = json!("RECORD");
    state["regime"] = json!("LOW");
    state["retailDemandQty"] = json!("5");
    let no_sales = json!({"filledQty":"0","lowestAcceptedAskMgc":null,"highestAcceptedAskMgc":null});
    state["previousChannelSales"] = json!({"STORE":no_sales,"ONLINE":no_sales});
    let site = &state["town"]["retailSites"][0];
    let remote_home = rows(&state["town"]["homes"]).iter().max_by_key(|home| distance(home, site)).unwrap();
    assert!(distance(remote_home, site) > 7);
    let home_id = remote_home["homeId"].clone();
    for customer in state["customers"].as_array_mut().unwrap() {
        customer["turnDemand"] = json!({"assignedQty":"0","remainingQty":"0","wtpMgc":"140000"});
    }
    state["customers"][0]["homeId"] = json!("0");
    state["customers"][1]["homeId"] = home_id;
    for (customer, wallet) in [(0, 119_000), (1, 122_000)] {
        let row = &mut state["customers"][customer];
        let difference = number(&row["walletMgc"]) - wallet;
        row["walletMgc"] = decimal(wallet);
        row["baseWtpMgc"] = json!("155000");
        row["priceSensitivity"] = json!("2");
        row["convenienceSensitivity"] = json!("1600");
        row["channelPreference"] = json!("NEUTRAL");
        plus(&mut state["sinks"]["FEE"], difference);
    }
    for (job, occupant) in [(1, 1), (2, 4)] {
        let seat = &mut state["seats"][occupant];
        seat["inventory"]["GOODS"] = json!("1");
        seat["outlets"] = json!([{
            "outlet":{"channel":"STORE","siteId":"0"}, "activationTurn":"56",
            "askMgc":"119000","stockTargetQty":"1","stockQty":"1",
        }]);
        seat["activeFacilities"]["Producer"] = json!("1");
        seat["jobs"] = json!([{
            "id":decimal(job),"owner":decimal(occupant),"role":"Producer","quantity":decimal(job),
            "inputsConsumed":{"RAW":"0","PART":"0"},"gcSpentMgc":decimal(job * 5500),
            "startTurn":"57","completionTurn":"58",
        }]);
        let payment = 5500 * job;
        seat["cashMgc"] = decimal(number(&seat["cashMgc"]) - payment);
        plus(&mut state["sinks"]["RECIPE"], payment);
    }
    state["nextJobId"] = json!("3");
    state["seats"][2]["inventory"]["GOODS"] = json!("1");
    state["seats"][2]["warehouseGoodsQty"] = json!("1");
    state["seats"][3]["pendingFacilities"]["Producer"] = json!("1");
    state["seats"][5]["status"] = json!("INACTIVE");
    state
}

fn shift_label(label: &mut Value, shift: usize) {
    *label = decimal((number(label) + shift) % SEATS);
}

fn shift_state(state: &mut Value, shift: usize) {
    shift_label(&mut state["priorityBaseSeat"], shift);
    let seats = state["seats"].as_array_mut().unwrap();
    seats.rotate_right(shift);
    for seat in seats {
        for job in seat["jobs"].as_array_mut().unwrap() {
            shift_label(&mut job["owner"], shift);
        }
    }
}

// Inputs follow the deterministic occupant's script. The wire Seat is assigned separately.
fn intents(turn: usize, occupant: usize) -> Vec<Value> {
    let produce = |qty| json!({"type":"produce","role":"Producer","qty":decimal(qty)});
    match (turn, occupant) {
        (58, 1 | 4) => vec![
            json!({"type":"swap","pool":"RAW","direction":"buy","amountIn":"300000","minOut":"1"}),
            produce(occupant),
        ],
        (59, 2) => vec![json!({"type":"configure_sales","outlet":{"channel":"ONLINE"},
            "askMgc":"122000","stockTargetQty":"1"})],
        (60, 3) => vec![produce(1)],
        _ => vec![],
    }
}

fn request(state: &Value, rules: &Value, turn: usize, shift: usize, sequence: &Value) -> Value {
    let mut context = fixture("retail-scenario-context--dev-seed-1.json");
    context["turn"] = decimal(turn);
    context["priorityBaseSeat"] = state["priorityBaseSeat"].clone();
    context["regime"] = json!("LOW");
    context["retailDemandQty"] = json!("5");
    context["rawShock"] = Value::Null;
    let customer = usize::from(turn == 59);
    for (id, allocation) in context["allocations"].as_array_mut().unwrap().iter_mut().enumerate() {
        allocation["assignedQty"] = decimal(if id == customer { 5 } else { 0 });
    }
    let mut inputs = Vec::new();
    for (seat, row) in rows(&state["seats"]).iter().enumerate() {
        if row["status"] != "ACTIVE" {
            continue;
        }
        let occupant = (seat + SEATS - shift) % SEATS;
        for (index, intent) in intents(turn, occupant).into_iter().enumerate() {
            inputs.push(json!({"seatId":decimal(seat),"message":{
                "schemaVersion":"0.9","type":"INTENT","id":decimal(index + 1),"turn":decimal(turn),"intent":intent,
            }}));
        }
        inputs.push(json!({"seatId":decimal(seat),"message":{
            "schemaVersion":"0.9","type":"WAIT","id":"0","turn":decimal(turn),
        }}));
    }
    let sizes: Vec<_> = inputs.iter().map(|entry| decimal(entry["message"].to_string().len())).collect();
    json!({"prevState":state,"ruleset":rules,"scenarioContext":context,"lastEventSequence":sequence,
        "agentInputs":inputs,"agentInputPayloadBytes":sizes,"runtimeFailureObservations":[]})
}

fn digest(domain: &str, schema: &str, value: &Value) -> String {
    hex::encode(canonical_codec::sha256_json::retail(domain, schema, value.to_string().as_bytes(), "0.9").unwrap())
}

fn snapshot(input: &Value, events: &[Value], seat: usize) -> Value {
    let prior = &input["prevState"];
    let seats = rows(&prior["seats"]);
    let own = &seats[seat];
    let rules = &input["ruleset"];
    let turn = number(&input["scenarioContext"]["turn"]);
    let town = &prior["town"];
    let sites = rows(&town["retailSites"]);
    let homes = rows(&town["homes"]);
    let customers = rows(&prior["customers"]);
    let zero = json!({"Producer":"0","Manufacturer":"0","Trader":"0"});
    let mut inventory = own["inventory"].clone();
    let mut warehouse = own["warehouseGoodsQty"].clone();
    let mut active = own["activeFacilities"].clone();
    let mut capacity = zero.clone();
    for event in events.iter().take_while(|event| event["type"] != "REGIME_UPDATED") {
        let payload = &event["payload"];
        if event["type"] == "FACILITY_ACTIVATED" && payload["seat"] == decimal(seat) {
            plus(&mut active[payload["role"].as_str().unwrap()], 1);
        }
        let job = &payload["job"];
        if event["type"] == "JOB_COMPLETED" && job["owner"] == decimal(seat) {
            let resource = match job["role"].as_str().unwrap() {
                "Producer" => "RAW",
                "Manufacturer" => "PART",
                "Trader" => "GOODS",
                role => panic!("unknown production role {role}"),
            };
            plus(&mut inventory[resource], number(&job["quantity"]));
            if resource == "GOODS" {
                plus(&mut warehouse, number(&job["quantity"]));
            }
        }
    }
    for role in ROLES {
        capacity[role] = decimal(number(&active[role]) * number(&rules["production"][role]["capacityPerTurn"]));
    }
    let location = |key: &Value| {
        if key["channel"] == "ONLINE" {
            Value::Null
        } else {
            let site = &sites[number(&key["siteId"])];
            json!({"x":site["x"],"y":site["y"]})
        }
    };
    let own_outlets: Vec<_> = rows(&own["outlets"]).iter().map(|outlet| {
        let target = number(&outlet["stockTargetQty"]);
        let stock = number(&outlet["stockQty"]);
        let status = if number(&outlet["activationTurn"]) > turn { "PENDING" }
            else if target == 0 { "SUSPENDED" } else { "ACTIVE" };
        json!({"outlet":outlet["outlet"],"status":status,"askMgc":outlet["askMgc"],"stockQty":outlet["stockQty"],
            "stockTargetQty":outlet["stockTargetQty"],"unmetTargetQty":decimal(target.saturating_sub(stock)),
            "location":location(&outlet["outlet"])})
    }).collect();
    let mut competitor_outlets = Vec::new();
    let mut competitor_channels = Vec::new();
    for (owner, row) in seats.iter().enumerate().filter(|(owner, row)| *owner != seat && row["status"] == "ACTIVE") {
        let mut channels = Vec::new();
        for outlet in rows(&row["outlets"]).iter().filter(|outlet|
            number(&outlet["activationTurn"]) < turn && outlet["stockTargetQty"] != "0")
        {
            let key = &outlet["outlet"];
            competitor_outlets.push(json!({"seat":decimal(owner),"outlet":key,"askMgc":outlet["askMgc"],"location":location(key)}));
            if channels.last() != Some(&key["channel"]) {
                channels.push(key["channel"].clone());
            }
        }
        if !channels.is_empty() {
            competitor_channels.push(json!({"seat":decimal(owner),"channels":channels}));
        }
    }
    let eligible: Vec<_> = sites.iter().map(|site| {
        let limit = number(&rules["npc"]["retail"]["physicalTravelLimit"]);
        let catchment = homes.iter().filter(|home| distance(home, site) <= limit
            && customers.iter().any(|customer| customer["homeId"] == home["homeId"])).count();
        json!({"siteId":site["siteId"],"x":site["x"],"y":site["y"],"householdCatchmentCount":decimal(catchment)})
    }).collect();
    let residents: Vec<_> = rows(&town["neighbourhoods"]).iter().map(|area| {
        let count = customers.iter().filter(|customer|
            homes[number(&customer["homeId"])]["neighbourhoodId"] == area["neighbourhoodId"]).count();
        json!({"neighbourhoodId":area["neighbourhoodId"],"residentCount":decimal(count)})
    }).collect();
    json!({
        "schemaVersion":"0.9","cashMgc":own["cashMgc"],"inventory":inventory,
        "activeFacilities":active,"pendingFacilities":zero,"remainingCapacity":capacity,
        "remainingAttempts":decimal(number(&rules["attemptBudgets"]["Constrained"]) - number(&own["attemptsUsed"])),
        "turnCaps":rules["turnCaps"],"pools":prior["pools"],
        "jobs":rows(&own["jobs"]).iter().filter(|job| number(&job["completionTurn"]) != turn).collect::<Vec<_>>(),
        "seatStatuses":seats.iter().map(|row| &row["status"]).collect::<Vec<_>>(),"shockNotices":[],
        "warehouseGoodsQty":warehouse,"ownOutlets":own_outlets,"eligibleSites":eligible,
        "neighbourhoodResidents":residents,"previousCompetitorOutlets":competitor_outlets,
        "previousCompetitorChannels":competitor_channels,"previousChannelSales":prior["previousChannelSales"],
    })
}

fn normalize_observations(input: &Value, events: &[Value], to_occupant: usize) -> BTreeMap<usize, Value> {
    let mut normalized = BTreeMap::new();
    for event in events.iter().filter(|event| event["type"] == "OBSERVATION_ISSUED") {
        let payload = &event["payload"];
        let seat = number(&payload["seat"]);
        let mut value = snapshot(input, events, seat);
        assert_eq!(payload["observationSha256"], digest("OBSERVATION", "observation", &value));
        value["seatStatuses"].as_array_mut().unwrap().rotate_right(to_occupant);
        for job in value["jobs"].as_array_mut().unwrap() {
            shift_label(&mut job["owner"], to_occupant);
        }
        for field in ["previousCompetitorOutlets", "previousCompetitorChannels"] {
            let entries = value[field].as_array_mut().unwrap();
            for entry in &mut *entries {
                shift_label(&mut entry["seat"], to_occupant);
            }
            entries.sort_by_key(|entry| number(&entry["seat"]));
        }
        assert!(normalized.insert((seat + to_occupant) % SEATS, value).is_none());
    }
    assert_eq!(normalized.keys().copied().collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
    normalized
}

fn seat_local_pass(event: &Value) -> Option<u8> {
    match event["type"].as_str().unwrap() {
        "FACILITY_ACTIVATED" => Some(0),
        "RETAIL_STORE_ACTIVATED" => Some(1),
        "JOB_COMPLETED" => Some(2),
        "OBSERVATION_ISSUED" => Some(3),
        "INTENT_COLLECTED" | "WAIT_RECEIVED" => Some(4),
        "OUTLET_STOCK_MOVED" | "OUTLET_STOCK_RESERVED" => Some(5),
        "OUTLET_RESERVATION_RELEASED" => Some(6),
        "CHARGES_APPLIED" => Some(7),
        "LEDGER_TRANSFER" if event["payload"]["reason"] == "MANDATORY_CHARGES" => Some(7),
        _ => None,
    }
}

fn event_seat(event: &Value) -> usize {
    let payload = &event["payload"];
    match event["type"].as_str().unwrap() {
        "JOB_COMPLETED" => number(&payload["job"]["owner"]),
        "LEDGER_TRANSFER" => number(&payload["from"]["seat"]),
        _ => number(&payload["seat"]),
    }
}

fn normalize_outcome(result: &Value, to_occupant: usize, sequences: &mut BTreeMap<usize, usize>) -> Value {
    let mut state = result["state"].clone();
    shift_state(&mut state, to_occupant);
    let mut events = rows(&result["events"]).to_vec();
    for event in &mut events {
        let payload = event["payload"].as_object_mut().unwrap();
        if let Some(seat) = payload.get_mut("seat") {
            shift_label(seat, to_occupant);
        }
        if let Some(job) = payload.get_mut("job") {
            shift_label(&mut job["owner"], to_occupant);
        }
        for account in ["from", "to"] {
            if let Some(seat) = payload.get_mut(account).and_then(|row| row.get_mut("seat")) {
                shift_label(seat, to_occupant);
            }
        }
        if let Some(marks) = payload.get_mut("finalMarks") {
            let marks = marks.as_array_mut().unwrap();
            marks.rotate_right(to_occupant);
            for mark in marks {
                shift_label(&mut mark["seat"], to_occupant);
            }
        }
        // The raw commitments were checked in their own wire labelling before projection.
        payload.remove("observationSha256");
        payload.remove("stateSha256");
    }
    // Commute only different Seats within the same known seat-local pass. Keep per-Seat,
    // inter-pass, shared AMM and customer clearing order, along with every economic payload.
    let original_first = number(&events[0]["sequence"]);
    for pass in events.chunk_by_mut(|a, b| seat_local_pass(a) == seat_local_pass(b)) {
        if seat_local_pass(&pass[0]).is_some() {
            pass.sort_by_key(event_seat);
        }
    }
    for (offset, event) in events.iter_mut().enumerate() {
        let normalized = original_first + offset;
        assert!(sequences.insert(number(&event["sequence"]), normalized).is_none());
        event["sequence"] = decimal(normalized);
    }
    for event in &mut events {
        for pointer in ["/payload/grossTransferSequence", "/payload/fulfilment/feeTransferSequence"] {
            if let Some(reference) = event.pointer_mut(pointer).filter(|value| !value.is_null()) {
                *reference = decimal(sequences[&number(reference)]);
            }
        }
    }
    for customer in state["customers"].as_array_mut().unwrap() {
        for reference in customer["purchaseSequences"].as_array_mut().unwrap() {
            *reference = decimal(sequences[&number(reference)]);
        }
    }
    let mut accounting = rows(&result["toolAccounting"]).to_vec();
    accounting.rotate_right(to_occupant);
    for row in &mut accounting {
        shift_label(&mut row["seatId"], to_occupant);
    }
    json!({"state":state,"events":events,"toolAccounting":accounting})
}

fn run_turn(input: &Value, to_occupant: usize, sequence_map: &mut BTreeMap<usize, usize>) -> (Value, BTreeMap<usize, Value>, Value) {
    let result = step(input).expect("P20 Engine accepts the relabelled deterministic input");
    let events = rows(&result["events"]);
    for (offset, event) in events.iter().enumerate() {
        assert_eq!(event["sequence"], decimal(number(&input["lastEventSequence"]) + 1 + offset));
        assert_eq!(event["turn"], input["scenarioContext"]["turn"]);
        canonical_codec::validate_json::retail_anchored("event", event.to_string().as_bytes(), "0.9").unwrap();
    }
    let raw_digest = digest("STATE", "game-state", &result["state"]);
    assert_eq!(result["stateDigest"], raw_digest);
    assert_eq!(events.iter().find(|event| event["type"] == "TURN_STATE_DIGEST").unwrap()["payload"]["stateSha256"], raw_digest);
    let observations = normalize_observations(input, events, to_occupant);
    let normalized = normalize_outcome(&result, to_occupant, sequence_map);
    (result, observations, normalized)
}

#[test]
fn p20_priority_shift_preserves_normalized_economic_transitions_and_terminal_marks() {
    let rules = fixture("ruleset--p20.json");
    let initial = initial_state();
    let mut saw_numeric_order_change = false;
    for rotation in 0..SEATS {
        let shifted_base = (SEATS - rotation) % SEATS;
        let mut rotated = initial.clone();
        rotated["priorityBaseSeat"] = decimal(shifted_base);
        shift_state(&mut rotated, rotation);
        assert_eq!(rotated["priorityBaseSeat"], "0");
        let mut fixed = initial.clone();
        fixed["priorityBaseSeat"] = decimal(shifted_base);
        let mut sequence = json!("1000");
        let (mut rotated_sequences, mut fixed_sequences) = (BTreeMap::new(), BTreeMap::new());
        for turn in 58..=60 {
            let a = request(&rotated, &rules, turn, rotation, &sequence);
            let b = request(&fixed, &rules, turn, 0, &sequence);
            let (left, left_observations, left_effect) = run_turn(&a, shifted_base, &mut rotated_sequences);
            let (right, right_observations, right_effect) = run_turn(&b, 0, &mut fixed_sequences);
            assert_eq!(left_observations, right_observations, "observations at rotation {rotation}, Turn {turn}");
            assert_eq!(left_effect, right_effect, "economic transitions at rotation {rotation}, Turn {turn}");
            let events = rows(&left_effect["events"]);
            if turn == 58 {
                let completion_order = |result: &Value, shift| {
                    rows(&result["events"]).iter()
                        .filter(|event| event["type"] == "JOB_COMPLETED")
                        .map(|event| (number(&event["payload"]["job"]["owner"]) + shift) % SEATS)
                        .collect::<Vec<_>>()
                };
                saw_numeric_order_change |= completion_order(&left, shifted_base) != completion_order(&right, 0);
                let priority = (shifted_base + turn - 1) % SEATS;
                let mut expected = [1, 4];
                expected.sort_by_key(|seat| (seat + SEATS - priority) % SEATS);
                let swaps: Vec<_> = events.iter().filter(|event| event["type"] == "SWAP_EXECUTED")
                    .map(|event| number(&event["payload"]["seat"])).collect();
                assert_eq!(swaps, expected);
                assert!(events.iter().any(|event| event["type"] == "JOB_STARTED"));
                assert!(events.iter().any(|event| event["type"] == "JOB_COMPLETED"));
                let purchase = events.iter().find(|event| event["type"] == "NPC_PURCHASED").unwrap();
                assert_eq!(purchase["payload"]["outlet"]["channel"], "STORE");
                assert_eq!(purchase["payload"]["seat"], decimal(expected[0]));
                println!("rotation {rotation}, fixed base {shifted_base}, Turn 58 swaps {swaps:?}, store winner {}", expected[0]);
            } else if turn == 59 {
                let purchase = events.iter().find(|event| event["type"] == "NPC_PURCHASED").unwrap();
                assert_eq!(purchase["payload"]["outlet"]["channel"], "ONLINE");
                assert_eq!(purchase["payload"]["seat"], "2");
                assert!(purchase["payload"]["fulfilment"]["feeTransferSequence"].is_string());
            } else {
                assert!(events.iter().any(|event| event["type"] == "RESOURCE_DESTROYED"
                    && event["payload"]["reason"] == "MATCH_END_WORK_IN_PROGRESS"));
                let end = events.last().unwrap();
                assert_eq!(end["type"], "MATCH_END");
                let marks = rows(&end["payload"]["finalMarks"]);
                assert_eq!(marks.len(), SEATS);
                let profits: Vec<_> = marks.iter().map(|mark| mark["profitMgc"].as_str().unwrap()).collect();
                println!("rotation {rotation}, normalized terminal profits mGC {profits:?}");
            }
            sequence = events.last().unwrap()["sequence"].clone();
            rotated = left["state"].clone();
            fixed = right["state"].clone();
        }
    }
    assert!(saw_numeric_order_change, "the case must exercise a different numeric Seat order");
}
