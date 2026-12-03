use economy_engine::step;
use serde_json::{Value, json};

fn fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/schema/fixtures/retail/valid")
        .join(name);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn input() -> Value {
    let context = fixture("retail-scenario-context--dev-seed-1.json");
    let state = fixture("game-state--genesis.json");
    let entries: Vec<_> = (0..6).map(|seat| json!({
        "seatId": seat.to_string(),
        "message": {"schemaVersion":"0.9","type":"WAIT","id":"0","turn":context["turn"]},
    })).collect();
    let sizes: Vec<_> = entries.iter().map(|entry| entry["message"].to_string().len().to_string()).collect();
    json!({
        "prevState": state, "ruleset": fixture("ruleset--p20.json"),
        "scenarioContext": context, "lastEventSequence": "1",
        "agentInputs": entries, "agentInputPayloadBytes": sizes, "runtimeFailureObservations": [],
    })
}

fn set_turn(request: &mut Value, turn: u16) {
    request["scenarioContext"]["turn"] = json!(turn.to_string());
    let state = &mut request["prevState"];
    state["turn"] = json!((turn - 1).to_string());
    if turn > 1 {
        state["phase"] = json!("RECORD");
        state["regime"] = json!("HIGH");
        state["retailDemandQty"] = json!("20");
        let none = json!({"filledQty":"0","lowestAcceptedAskMgc":null,"highestAcceptedAskMgc":null});
        state["previousChannelSales"] = json!({"STORE":none,"ONLINE":none});
        for customer in state["customers"].as_array_mut().unwrap() {
            customer["turnDemand"] = json!({"assignedQty":"0","remainingQty":"0","wtpMgc":"150000"});
        }
    }
    set_messages(request, &[]);
}

fn set_messages(request: &mut Value, intents: &[(usize, Value)]) {
    let turn = &request["scenarioContext"]["turn"];
    let mut entries: Vec<_> = intents.iter().enumerate().map(|(index, (seat, intent))| json!({
        "seatId": seat.to_string(),
        "message": {"schemaVersion":"0.9","type":"INTENT","id":(index + 1).to_string(),"turn":turn,"intent":intent},
    })).collect();
    for (seat, state) in request["prevState"]["seats"].as_array().unwrap().iter().enumerate() {
        if state["status"] == "ACTIVE" {
            entries.push(json!({"seatId":seat.to_string(),
                "message":{"schemaVersion":"0.9","type":"WAIT","id":"0","turn":turn}}));
        }
    }
    let sizes: Vec<_> = entries.iter().map(|entry| entry["message"].to_string().len().to_string()).collect();
    request["agentInputs"] = json!(entries);
    request["agentInputPayloadBytes"] = json!(sizes);
}

fn golden(name: &str) -> Vec<Value> {
    let vectors: Value = serde_json::from_str(include_str!("../../../fixtures/golden/retail/event-order.json")).unwrap();
    vectors["cases"].as_array().unwrap().iter().find(|case| case["name"] == name)
        .unwrap()["events"].as_array().unwrap().clone()
}

fn assert_window(result: &Value, name: &str) {
    let expected = golden(name);
    let events = result["events"].as_array().unwrap();
    let start = events.iter().position(|row| row["type"] == expected[0]["type"]
        && row["payload"]["reason"] == expected[0]["payload"]["reason"]).unwrap_or_else(|| panic!("{name}"));
    let expected_base = expected[0]["sequence"].as_str().unwrap().parse::<u64>().unwrap();
    let actual_base = events[start]["sequence"].as_str().unwrap().parse::<u64>().unwrap();
    for (offset, mut row) in expected.into_iter().enumerate() {
        row["sequence"] = json!((actual_base + offset as u64).to_string());
        for path in ["/payload/grossTransferSequence", "/payload/fulfilment/feeTransferSequence"] {
            if let Some(reference) = row.pointer_mut(path).filter(|reference| !reference.is_null()) {
                let sequence = reference.as_str().unwrap().parse::<u64>().unwrap();
                *reference = json!((actual_base + (sequence - expected_base)).to_string());
            }
        }
        assert_eq!(events[start + offset], row, "{name} at offset {offset}");
    }
}

fn configure(channel: Value, ask: &str, target: &str) -> Value {
    json!({"type":"configure_sales","outlet":channel,"askMgc":ask,"stockTargetQty":target})
}

fn open_store(site: &str, ask: &str) -> Value {
    json!({"type":"open_retail_store","siteId":site,"askMgc":ask,"stockTargetQty":"12"})
}

fn store(site: &str, activation: &str, ask: &str, target: &str, stock: &str) -> Value {
    json!({"outlet":{"channel":"STORE","siteId":site},"activationTurn":activation,
        "askMgc":ask,"stockTargetQty":target,"stockQty":stock})
}

fn online(ask: &str, target: &str, stock: &str) -> Value {
    json!({"outlet":{"channel":"ONLINE"},"activationTurn":"2","askMgc":ask,"stockTargetQty":target,"stockQty":stock})
}

fn hand_cases() -> Value {
    serde_json::from_str(include_str!("../../../fixtures/engine/retail-cases.json")).unwrap()
}

fn assigned(request: &mut Value, ids: &[(usize, u32)]) {
    let context = &mut request["scenarioContext"];
    context["regime"] = json!("LOW");
    context["retailDemandQty"] = json!(ids.iter().map(|(_, qty)| qty).sum::<u32>().to_string());
    for (id, allocation) in context["allocations"].as_array_mut().unwrap().iter_mut().enumerate() {
        let qty = ids.iter().find(|(customer, _)| *customer == id).map_or(0, |(_, qty)| *qty);
        allocation["assignedQty"] = json!(qty.to_string());
    }
}

fn storefront_customer(request: &mut Value, id: usize) {
    let customer = &mut request["prevState"]["customers"][id];
    customer["homeId"] = json!("0");
    customer["baseWtpMgc"] = json!("155000");
    customer["priceSensitivity"] = json!("2");
    customer["convenienceSensitivity"] = json!("1600");
    customer["channelPreference"] = json!("NEUTRAL");
}

fn goods(request: &mut Value, seat: usize, warehouse: u32, total: u32, outlets: Vec<Value>) {
    let row = &mut request["prevState"]["seats"][seat];
    row["warehouseGoodsQty"] = json!(warehouse.to_string());
    row["inventory"]["GOODS"] = json!(total.to_string());
    row["outlets"] = json!(outlets);
}

fn payloads<'a>(result: &'a Value, kind: &str) -> Vec<&'a Value> {
    result["events"].as_array().unwrap().iter()
        .filter(|event| event["type"] == kind).map(|event| &event["payload"]).collect()
}

#[test]
fn retail_return_replenish_reserve_before_customer_tie_resolution() {
    let mut request = input();
    set_turn(&mut request, 3);
    assigned(&mut request, &[(0, 5)]);
    storefront_customer(&mut request, 0);
    goods(&mut request, 0, 0, 3, vec![
        store("0","2","119000","3","3"), store("1","2","119000","1","0"), online("120000","1","0"),
    ]);
    goods(&mut request, 1, 0, 1, vec![store("11","2","119000","1","1")]);
    goods(&mut request, 4, 0, 1, vec![store("1","2","119000","1","1")]);
    request["prevState"]["seats"][4]["attemptsUsed"] = json!("50");
    set_messages(&mut request, &[(0, configure(json!({"channel":"STORE","siteId":"0"}), "119000","0"))]);
    let result = step(&request).unwrap();
    let cases = hand_cases();
    let expected = &cases["return-replenish-tie"];
    assert_window(&result, "zero-target suspension");
    assert_eq!(json!(payloads(&result, "OUTLET_STOCK_MOVED")), expected["movement"]);
    assert_eq!(json!(payloads(&result, "OUTLET_STOCK_RESERVED")), expected["reserved"]);
    let purchases = payloads(&result, "NPC_PURCHASED");
    let order: Vec<_> = purchases.iter().map(|row| json!({"seat":row["seat"],"outlet":row["outlet"]})).collect();
    assert_eq!(json!(order), expected["purchaseOrder"]);
    assert_eq!(json!(payloads(&result, "OUTLET_RESERVATION_RELEASED")), expected["released"]);
    assert_eq!(result["state"]["outletReservations"], json!([]));
    assert_eq!(result["state"]["seats"][0]["warehouseGoodsQty"], expected["warehouseGoodsQty"]);
    assert_eq!(result["state"]["seats"][0]["inventory"]["GOODS"], "1");
    assert_eq!(result["state"]["customers"][0]["walletMgc"], expected["customerWalletMgc"]);
    assert_eq!(result["state"]["customers"][0]["turnDemand"]["remainingQty"], expected["customerUnfilledQty"]);
    assert_eq!(result["state"]["previousChannelSales"], expected["sales"]);
    let events = result["events"].as_array().unwrap();
    let last_reserve = events.iter().rposition(|event| event["type"] == "OUTLET_STOCK_RESERVED").unwrap();
    let first_purchase = events.iter().position(|event| event["payload"]["reason"] == "NPC_PURCHASE").unwrap();
    let last_purchase = events.iter().rposition(|event| event["type"] == "NPC_PURCHASED").unwrap();
    let first_release = events.iter().position(|event| event["type"] == "OUTLET_RESERVATION_RELEASED").unwrap();
    assert!(last_reserve < first_purchase && last_purchase < first_release);
}

fn cash(request: &mut Value, amount: u128) {
    request["prevState"]["seats"][0]["cashMgc"] = json!(amount.to_string());
    request["prevState"]["sinks"]["FEE"] = json!((10_000_000 - amount).to_string());
}

fn checked_step(request: &Value) -> Value {
    let result = step(request).unwrap();
    let check = |name: &str, value: &Value| {
        canonical_codec::validate_json::retail_anchored(name, value.to_string().as_bytes(), "0.9").unwrap();
    };
    check("game-state", &result["state"]);
    let mut sequence = request["lastEventSequence"].as_str().unwrap().parse::<u64>().unwrap();
    for event in result["events"].as_array().unwrap() {
        check("event", event);
        sequence += 1;
        assert_eq!(event["sequence"], sequence.to_string());
        assert_eq!(event["turn"], request["scenarioContext"]["turn"]);
        if event["type"] == "LEDGER_TRANSFER" {
            assert_ne!(event["payload"]["from"]["kind"], "GENESIS_PART");
            assert_ne!(event["payload"]["to"]["kind"], "GENESIS_PART");
        }
    }
    let state = &result["state"];
    assert_eq!(state["outletReservations"], json!([]));
    assert_eq!(state["sinks"]["GENESIS_PART"], "10800000");
    let parse = |value: &Value| value.as_str().unwrap().parse::<u128>().unwrap();
    let supply: u128 = state["seats"].as_array().unwrap().iter().map(|row| &row["cashMgc"])
        .chain(state["customers"].as_array().unwrap().iter().map(|row| &row["walletMgc"]))
        .chain(state["pools"].as_object().unwrap().values().map(|row| &row["reserveMgc"]))
        .chain(state["sinks"].as_object().unwrap().values()).map(parse).sum();
    assert_eq!(supply, 229_000_000);
    assert_eq!(supply - parse(&state["sinks"]["GENESIS_PART"]), 218_200_000);
    for row in state["seats"].as_array().unwrap() {
        let allocated: u128 = row["outlets"].as_array().unwrap().iter().map(|outlet| parse(&outlet["stockQty"])).sum();
        assert_eq!(allocated + parse(&row["warehouseGoodsQty"]), parse(&row["inventory"]["GOODS"]));
    }
    result
}

#[test]
fn retail_purchase_references_and_b05_windows() {
    for (outlet, name, wallet, net) in [
        (store("0","2","119000","1","1"), "physical sale", "627269", "10117200"),
        (online("120000","1","1"), "online sale", "626269", "10116000"),
    ] {
        let mut request = input();
        set_turn(&mut request, 3);
        assigned(&mut request, &[(0, 5)]);
        storefront_customer(&mut request, 0);
        goods(&mut request, 0, 0, 1, vec![outlet]);
        let result = checked_step(&request);
        assert_window(&result, name);
        assert_eq!(result["state"]["customers"][0]["walletMgc"], wallet);
        assert_eq!(result["state"]["seats"][0]["cashMgc"], net);
        let events = result["events"].as_array().unwrap();
        let purchase = events.iter().find(|row| row["type"] == "NPC_PURCHASED").unwrap();
        assert_eq!(result["state"]["customers"][0]["purchaseSequences"], json!([purchase["sequence"]]));
        assert_eq!(result["state"]["seats"][0]["inventory"]["GOODS"], "0");
    }
}

#[test]
fn retail_utility_price_and_canonical_outlet_ties() {
    for (outlets, home, preference, winner) in [
        (vec![store("0","2","124000","1","1"), store("1","2","119000","1","1")], "0", "NEUTRAL", json!({"channel":"STORE","siteId":"0"})),
        (vec![store("0","2","125000","1","1"), store("1","2","119000","1","1")], "0", "NEUTRAL", json!({"channel":"STORE","siteId":"1"})),
        (vec![store("2","2","119000","1","1"), store("4","2","119000","1","1")], "0", "NEUTRAL", json!({"channel":"STORE","siteId":"2"})),
        (vec![store("4","2","119000","1","1"), online("119000","1","1")], "1", "NEUTRAL", json!({"channel":"STORE","siteId":"4"})),
        (vec![store("4","2","119000","1","1"), online("119000","1","1")], "1", "ONLINE", json!({"channel":"ONLINE"})),
    ] {
        let mut request = input();
        set_turn(&mut request, 3);
        assigned(&mut request, &[(0, 5)]);
        storefront_customer(&mut request, 0);
        let customer = &mut request["prevState"]["customers"][0];
        customer["homeId"] = json!(home);
        customer["priceSensitivity"] = json!("1");
        customer["convenienceSensitivity"] = json!("2000");
        customer["channelPreference"] = json!(preference);
        goods(&mut request, 0, 0, 2, outlets);
        let result = checked_step(&request);
        let purchases = payloads(&result, "NPC_PURCHASED");
        assert_eq!(purchases.len(), 2);
        assert_eq!(purchases[0]["outlet"], winner);
    }
}

#[test]
fn retail_customer_rotation_wallet_exhaustion_and_utility_cutoff() {
    let mut request = input();
    set_turn(&mut request, 3);
    assigned(&mut request, &[(0, 4), (2, 1)]);
    for id in [0, 2] {
        storefront_customer(&mut request, id);
    }
    goods(&mut request, 0, 0, 1, vec![store("0","2","119000","1","1")]);
    let result = checked_step(&request);
    assert_eq!(payloads(&result, "NPC_PURCHASED")[0]["customerId"], "2");

    assigned(&mut request, &[(0, 5)]);
    request["prevState"]["customers"][0]["walletMgc"] = json!("119000");
    request["prevState"]["sinks"]["FEE"] = json!("627269");
    goods(&mut request, 0, 0, 2, vec![store("0","2","119000","2","2")]);
    let result = checked_step(&request);
    assert_eq!(payloads(&result, "NPC_PURCHASED").len(), 1);
    assert_eq!(payloads(&result, "OUTLET_RESERVATION_RELEASED")[0]["qty"], "1");
    assert_eq!(result["state"]["customers"][0]["walletMgc"], "0");
    assert_eq!(result["state"]["customers"][0]["turnDemand"]["remainingQty"], "4");
    let mut next = request.clone();
    set_turn(&mut next, 4);
    next["prevState"] = result["state"].clone();
    next["lastEventSequence"] = result["events"].as_array().unwrap().last().unwrap()["sequence"].clone();
    let result = checked_step(&next);
    assert!(payloads(&result, "NPC_PURCHASED").is_empty());
    assert_eq!(result["state"]["customers"][0]["walletMgc"], "0");

    request["prevState"]["customers"][0]["walletMgc"] = json!("746269");
    request["prevState"]["sinks"]["FEE"] = json!("0");
    request["prevState"]["customers"][0]["priceSensitivity"] = json!("1");
    request["prevState"]["customers"][0]["convenienceSensitivity"] = json!("2000");
    goods(&mut request, 0, 0, 1, vec![store("0","2","138000","1","1")]);
    let result = checked_step(&request);
    assert!(payloads(&result, "NPC_PURCHASED").is_empty());
    assert_eq!(payloads(&result, "OUTLET_RESERVATION_RELEASED")[0]["qty"], "1");

    request["prevState"]["customers"][0]["channelPreference"] = json!("STORE");
    goods(&mut request, 0, 0, 1, vec![store("0","2","141000","1","1")]);
    let result = checked_step(&request);
    assert!(payloads(&result, "NPC_PURCHASED").is_empty());
}

#[test]
fn retail_completed_goods_enter_warehouse_before_stock_allocation() {
    let mut request = input();
    set_turn(&mut request, 3);
    assigned(&mut request, &[(0, 5)]);
    storefront_customer(&mut request, 0);
    goods(&mut request, 0, 0, 0, vec![store("0","3","119000","1","0")]);
    request["prevState"]["seats"][0]["jobs"] = json!([trader_job("1", "3")]);
    request["prevState"]["seats"][0]["activeFacilities"]["Trader"] = json!("1");
    request["prevState"]["nextJobId"] = json!("2");
    let result = checked_step(&request);
    let events = result["events"].as_array().unwrap();
    assert_eq!(events[0]["type"], "RETAIL_STORE_ACTIVATED");
    assert_eq!(events[1]["type"], "JOB_COMPLETED");
    assert_eq!(payloads(&result, "OUTLET_STOCK_MOVED")[0]["qty"], "1");
    assert_eq!(payloads(&result, "NPC_PURCHASED").len(), 1);
    assert_eq!(result["state"]["seats"][0]["warehouseGoodsQty"], "1");
    assert_eq!(result["state"]["seats"][0]["inventory"]["GOODS"], "1");
}

#[test]
fn retail_b05_online_update_and_suspended_return_windows() {
    for (target, existing, name) in [
        ("10", false, "first online setup"),
        ("12", true, "subsequent online configuration"),
    ] {
        let mut request = input();
        set_turn(&mut request, 3);
        if existing {
            goods(&mut request, 0, 0, 0, vec![online("120000","0","0")]);
        }
        let ask = if existing { "119000" } else { "120000" };
        set_messages(&mut request, &[(0, configure(json!({"channel":"ONLINE"}), ask, target))]);
        assert_window(&checked_step(&request), name);
    }
    let mut request = input();
    set_turn(&mut request, 3);
    goods(&mut request, 0, 0, 4, vec![store("0","2","119000","4","4")]);
    set_messages(&mut request, &[
        (0, configure(json!({"channel":"STORE","siteId":"0"}), "119000", "0")),
    ]);
    let suspended = checked_step(&request);
    assert_window(&suspended, "zero-target suspension");
    assert_window(&suspended, "suspended stock return");
    assert_eq!(suspended["state"]["seats"][0]["warehouseGoodsQty"], "4");
}

#[test]
fn retail_observation_commits_prior_record_visibility_and_equal_access() {
    let cases = hand_cases();
    let expected = &cases["observation"];
    for turn in [1, 4] {
        let mut request = input();
        if turn == 4 {
            set_turn(&mut request, turn);
            goods(&mut request, 0, 0, 0, vec![store("0","4","119000","12","0"), online("120000","0","0")]);
            goods(&mut request, 1, 0, 0, vec![
                store("0","2","119000","0","0"), store("2","2","119000","12","0"), online("120000","10","0"),
            ]);
            goods(&mut request, 2, 0, 0, vec![store("1","2","119000","12","0")]);
            goods(&mut request, 3, 0, 0, vec![store("3","4","119000","12","0")]);
            goods(&mut request, 4, 0, 0, vec![store("0","2","119000","12","0")]);
            request["prevState"]["seats"][4]["status"] = json!("INACTIVE");
            request["prevState"]["seats"][5]["status"] = json!("BANKRUPT");
            request["prevState"]["seats"][5]["cashMgc"] = json!("0");
            request["prevState"]["sinks"]["SEIZURE"] = json!("10000000");
            set_messages(&mut request, &[(1, configure(json!({"channel":"ONLINE"}), "121000", "0"))]);
        }
        let prior = &request["prevState"];
        let sites: Vec<_> = prior["town"]["retailSites"].as_array().unwrap().iter().enumerate().map(|(id, site)| {
            json!({"siteId":site["siteId"], "x":site["x"], "y":site["y"], "householdCatchmentCount":expected["siteCatchments"][id]})
        }).collect();
        let residents: Vec<_> = expected["residentCounts"].as_array().unwrap().iter().enumerate().map(|(id, count)| {
            json!({"neighbourhoodId":id.to_string(),"residentCount":count})
        }).collect();
        let statuses: Vec<_> = prior["seats"].as_array().unwrap().iter().map(|seat| seat["status"].clone()).collect();
        let mut observation = json!({
            "schemaVersion":"0.9", "cashMgc":"10000000", "inventory":{"RAW":"0","PART":"0","GOODS":"0"},
            "activeFacilities":{"Producer":"0","Manufacturer":"0","Trader":"0"},
            "pendingFacilities":{"Producer":"0","Manufacturer":"0","Trader":"0"},
            "remainingCapacity":{"Producer":"0","Manufacturer":"0","Trader":"0"},
            "remainingAttempts":"50", "turnCaps":request["ruleset"]["turnCaps"], "pools":prior["pools"],
            "jobs":[], "seatStatuses":statuses, "shockNotices":[], "warehouseGoodsQty":"0",
            "eligibleSites":sites, "neighbourhoodResidents":residents, "previousChannelSales":prior["previousChannelSales"],
        });
        for field in ["ownOutlets", "previousCompetitorOutlets", "previousCompetitorChannels"] {
            observation[field] = if turn == 1 { json!([]) } else { expected["turn4"][field].clone() };
        }
        let digest = hex::encode(canonical_codec::sha256_json::retail(
            "OBSERVATION", "observation", observation.to_string().as_bytes(), "0.9",
        ).unwrap());
        let result = checked_step(&request);
        let commitments = payloads(&result, "OBSERVATION_ISSUED");
        assert_eq!(commitments[0], &json!({"seat":"0","observationSha256":digest}));
        if turn == 1 {
            assert_eq!(commitments.len(), 6);
            assert!(commitments.iter().all(|row| row["observationSha256"] == digest));
        } else {
            assert_eq!(commitments.len(), 4);
            assert_eq!(result["state"]["seats"][1]["outlets"][2]["askMgc"], "121000");
        }
    }
}

#[test]
fn retail_rejects_invalid_history_and_empty_record_anchor() {
    let mut request = input();
    set_turn(&mut request, 3);
    request["lastEventSequence"] = json!("20");
    for sequences in [json!(["4","3"]), json!(["21"])] {
        request["prevState"]["customers"][0]["purchaseSequences"] = sequences;
        assert_eq!(step(&request).unwrap_err().code, "RULESET_RANGE");
    }
    request["prevState"]["customers"][0]["purchaseSequences"] = json!([]);
    request["prevState"]["turn"] = json!("0");
    request["scenarioContext"]["turn"] = json!("1");
    set_messages(&mut request, &[]);
    assert_eq!(step(&request).unwrap_err().code, "RULESET_RANGE");
}

#[test]
fn retail_preserves_action_caps_and_numeric_store_order() {
    let mut request = input();
    set_turn(&mut request, 3);
    set_messages(&mut request, &[
        (0, open_store("10", "119000")),
        (0, open_store("2", "119000")),
        (0, open_store("1", "119000")),
    ]);
    let result = checked_step(&request);
    assert_eq!(result["state"]["seats"][0]["outlets"], json!([
        store("2","4","119000","12","0"), store("10","4","119000","12","0"),
    ]));
    assert_eq!(result["state"]["sinks"]["FACILITY"], "420000");
    assert_eq!(result["state"]["sinks"]["FEE"], "3000");
    assert_eq!(result["toolAccounting"][0]["usedAfter"], "3");
    assert_eq!(payloads(&result, "ACTION_REJECTED"), vec![&json!({
        "seat":"0","intentIndex":"2","code":"LIMIT_REACHED",
    })]);
}

#[test]
fn retail_part_swap_uses_the_p20_post_swap_reserve_bound() {
    let mut request = input();
    set_turn(&mut request, 3);
    request["prevState"]["pools"]["PART"]["reserveMgc"] = json!("13000000");
    request["prevState"]["sinks"]["FEE"] = json!("30200000");
    request["prevState"]["seats"][0]["inventory"]["PART"] = json!("1");
    set_messages(&mut request, &[(0, json!({
        "type":"swap","pool":"PART","direction":"sell","amountIn":"1","minOut":"1",
    }))]);
    let result = checked_step(&request);
    let swap = payloads(&result, "SWAP_EXECUTED");
    assert_eq!(swap.len(), 1);
    assert_eq!(swap[0]["amountOut"], "8634");
    assert_eq!(result["state"]["pools"]["PART"]["reserveMgc"], "12991366");
}

#[test]
fn retail_accepted_error_and_disabled_forecast_count_as_phase_violations() {
    let mut request = input();
    let mut error = fixture("runtime-message--error.json");
    let mut info = fixture("runtime-message--info-request.json");
    error["turn"] = json!("1");
    info["turn"] = json!("1");
    let entries = request["agentInputs"].as_array_mut().unwrap();
    entries.insert(0, json!({"seatId":"0","message":info}));
    entries.insert(0, json!({"seatId":"0","message":error}));
    request["agentInputPayloadBytes"] = json!(entries.iter().map(|entry| {
        entry["message"].to_string().len().to_string()
    }).collect::<Vec<_>>());
    let result = checked_step(&request);
    assert_eq!(payloads(&result, "PROTOCOL_VIOLATION"), vec![
        &json!({"seat":"0","reason":"PHASE","violations":"1"}),
        &json!({"seat":"0","reason":"PHASE","violations":"2"}),
    ]);
    assert_eq!(result["state"]["seats"][0]["attemptsUsed"], "0");
    assert_eq!(result["state"]["seats"][0]["turnCounters"]["agentMessages"], "3");
    assert!(payloads(&result, "INFO_RESPONDED").is_empty());
}

fn trader_job(start: &str, completion: &str) -> Value {
    json!({"id":"1","owner":"0","role":"Trader","quantity":"2","inputsConsumed":{"RAW":"0","PART":"4"},
        "gcSpentMgc":"13000","startTurn":start,"completionTurn":completion})
}

#[test]
fn retail_bankruptcy_destroys_outlet_goods_once_in_order() {
    for (funds, expected) in [
        (8_274, "bankruptcy"),
        (0, "bankruptcy with zero cash"),
        (8_275, "mandatory charges"),
    ] {
        let mut request = input();
        set_turn(&mut request, 3);
        cash(&mut request, funds);
        goods(&mut request, 0, 3, 4, vec![store("0","2","119000","0","1")]);
        let seat = &mut request["prevState"]["seats"][0];
        seat["status"] = json!("INACTIVE");
        seat["inventory"]["RAW"] = json!("2");
        seat["inventory"]["PART"] = json!("3");
        seat["activeFacilities"]["Trader"] = json!("1");
        seat["jobs"] = json!([trader_job("2", "4")]);
        request["prevState"]["nextJobId"] = json!("2");
        set_messages(&mut request, &[]);
        let result = step(&request).unwrap();
        assert_window(&result, expected);
        let row = &result["state"]["seats"][0];
        assert_eq!(row["cashMgc"], "0");
        assert_eq!(result["state"]["sinks"]["GENESIS_PART"], "10800000");
        assert!(payloads(&result, "OUTLET_STOCK_MOVED").is_empty());
        assert!(payloads(&result, "OUTLET_STOCK_RESERVED").is_empty());
        if funds < 8_275 {
            assert_eq!(row["status"], "BANKRUPT");
            assert_eq!(row["outlets"], json!([]));
            assert_eq!(row["warehouseGoodsQty"], "0");
            assert_eq!(row["inventory"], json!({"RAW":"0","PART":"0","GOODS":"0"}));
            assert_eq!(row["jobs"], json!([]));
            assert!(payloads(&result, "CHARGES_APPLIED").is_empty());
        } else {
            assert_eq!(row["status"], "INACTIVE");
            assert_eq!(row["warehouseGoodsQty"], "3");
            assert_eq!(row["outlets"][0]["stockQty"], "1");
            assert_eq!(row["inventory"]["GOODS"], "4");
            assert!(payloads(&result, "BANKRUPTCY").is_empty());
        }
    }
}

#[test]
fn retail_fatal_inactivity_final_charges_and_goods_mark() {
    let mut request = input();
    set_turn(&mut request, 60);
    assigned(&mut request, &[(0, 5)]);
    storefront_customer(&mut request, 0);
    goods(&mut request, 0, 1, 2, vec![store("0","59","119000","2","1")]);
    request["prevState"]["seats"][0]["activeFacilities"]["Trader"] = json!("1");
    request["prevState"]["seats"][0]["jobs"] = json!([trader_job("59", "61")]);
    request["prevState"]["nextJobId"] = json!("2");
    set_messages(&mut request, &[
        (0, configure(json!({"channel":"STORE","siteId":"0"}), "119000", "0")),
    ]);
    request["agentInputs"].as_array_mut().unwrap().remove(1);
    request["agentInputPayloadBytes"].as_array_mut().unwrap().remove(1);
    request["runtimeFailureObservations"] = json!([{"seatId":"0","beforeInput":"1","reason":"TIMEOUT"}]);
    let result = step(&request).unwrap();
    let row = &result["state"]["seats"][0];
    assert_eq!(row["status"], "INACTIVE");
    assert_eq!(row["jobs"], json!([]));
    assert_eq!(row["warehouseGoodsQty"], "1");
    assert_eq!(row["outlets"][0]["stockQty"], "1");
    assert_eq!(row["outlets"][0]["stockTargetQty"], "2");
    assert_eq!(row["attemptsUsed"], "1");
    assert!(payloads(&result, "NPC_PURCHASED").is_empty());
    assert_eq!(payloads(&result, "INTENT_DISCARDED"), vec![&json!({"seat":"0","intentIndex":"0","reason":"TIMEOUT"})]);
    assert_eq!(payloads(&result, "RESOURCE_DESTROYED"), vec![&json!({
        "seat":"0","resource":"GOODS","qty":"2","reason":"MATCH_END_WORK_IN_PROGRESS",
    })]);
    assert_eq!(payloads(&result, "MATCH_END")[0]["finalMarks"][0], json!({
        "seat":"0","cashMgc":"9992750","salvageMgc":"40000","finalMarkMgc":"10032750","profitMgc":"32750",
    }));
    let events = result["events"].as_array().unwrap();
    assert_eq!(events[events.len()-3]["type"], "RESOURCE_DESTROYED");
    assert_eq!(events[events.len()-2]["type"], "TURN_STATE_DIGEST");
    assert_eq!(events[events.len()-1]["type"], "MATCH_END");
    assert_eq!(result["state"]["sinks"]["GENESIS_PART"], "10800000");
}

#[test]
fn retail_store_delay_equal_access_and_rejection_precedence() {
    let mut first = input();
    set_turn(&mut first, 3);
    set_messages(&mut first, &[(0, open_store("0", "119000"))]);
    let built = step(&first).unwrap();
    assert_window(&built, "store construction");
    assert_eq!(built["state"]["seats"][0]["outlets"], json!([store("0", "4", "119000", "12", "0")]));
    assert_eq!(built["state"]["seats"][0]["cashMgc"], "9789000");
    assert!(!built["events"].as_array().unwrap().iter().any(|event| event["type"] == "RETAIL_STORE_ACTIVATED"));

    let mut next = input();
    set_turn(&mut next, 4);
    next["prevState"] = built["state"].clone();
    next["prevState"]["seats"][0]["pendingFacilities"]["Manufacturer"] = json!("1");
    set_messages(&mut next, &[(1, open_store("0", "119000"))]);
    let activated = step(&next).unwrap();
    assert_window(&activated, "store activation");
    assert_eq!(activated["state"]["seats"][1]["outlets"], json!([store("0", "5", "119000", "12", "0")]));

    for (name, funds, occupied, intent) in [
        ("rejected construction LIMIT_REACHED", 10_000_000, true, open_store("0","119000")),
        ("rejected construction PARAMS", 10_000, true, open_store("0","119001")),
        ("rejected construction PARAMS", 10_000_000, false, open_store("12","119000")),
        ("rejected construction INSUFFICIENT_CASH", 210_999, false, open_store("0","119000")),
        ("rejected construction NO_FEE_CASH", 999, false, open_store("0","119000")),
        ("failed configuration", 10_000_000, false, configure(json!({"channel":"STORE","siteId":"0"}), "119000", "12")),
        ("failed first online setup at zero target", 80_999, false, configure(json!({"channel":"ONLINE"}), "120000", "0")),
    ] {
        let mut request = input();
        set_turn(&mut request, 3);
        cash(&mut request, funds);
        if occupied {
            request["prevState"]["seats"][0]["outlets"] = json!([store("0", "2", "119000", "12", "0")]);
        }
        set_messages(&mut request, &[(0, intent)]);
        let result = step(&request).unwrap();
        assert_window(&result, name);
        assert_eq!(result["state"]["sinks"]["FACILITY"], "0", "{name}");
        assert_eq!(result["state"]["seats"][0]["outlets"], request["prevState"]["seats"][0]["outlets"], "{name}");
    }
}

#[test]
fn retail_first_zero_target_online_setup_charges_once() {
    let mut first = input();
    set_turn(&mut first, 3);
    let online = json!({"channel":"ONLINE"});
    set_messages(&mut first, &[(0, configure(online.clone(), "120000", "0"))]);

    let built = step(&first).unwrap();
    assert_window(&built, "first online setup at zero target");
    assert_eq!(built["state"]["seats"][0]["outlets"], json!([{
        "outlet":online,"activationTurn":"3","askMgc":"120000","stockTargetQty":"0","stockQty":"0",
    }]));
    assert_eq!(built["state"]["seats"][0]["cashMgc"], "9919000");
    assert_eq!(built["state"]["sinks"]["FACILITY"], "80000");

    let mut update = first;
    set_turn(&mut update, 4);
    update["prevState"] = built["state"].clone();
    set_messages(&mut update, &[(0, configure(online, "119000", "12"))]);
    let updated = step(&update).unwrap();
    assert_eq!(updated["state"]["seats"][0]["cashMgc"], "9918000");
    assert_eq!(updated["state"]["sinks"]["FACILITY"], "80000");
    assert_eq!(updated["state"]["seats"][0]["outlets"][0]["activationTurn"], "3");
    assert_eq!(updated["state"]["seats"][0]["outlets"][0]["stockTargetQty"], "12");
    assert!(!updated["events"].as_array().unwrap().iter().any(|event| event["payload"]["reason"] == "ONLINE_SETUP"));
}
#[test]
fn retail_step_rejects_valid_shape_with_wrong_scenario_binding() {
    let mut request = input();
    request["scenarioContext"]["rulesetSha256"] = json!("0".repeat(64));
    let error = step(&request).unwrap_err();
    assert_eq!(error.code, "SCENARIO_BINDING_MISMATCH", "{error:?}");
}

#[test]
fn retail_genesis_validates_resolved_state_and_follows_context() {
    let request = input();
    for (pointer, value, code) in [
        ("/prevState/customers/0/walletMgc", json!("746268"), "RULESET_RANGE"),
        ("/prevState/town/retailSites/0/x", json!("0"), "RULESET_RANGE"),
        ("/prevState/sinks/GENESIS_PART", json!("10799999"), "RULESET_RANGE"),
        ("/scenarioContext/priorityBaseSeat", json!("3"), "PRIORITY_BASE_MISMATCH"),
        ("/scenarioContext/turn", json!("2"), "SCENARIO_BINDING_MISMATCH"),
        ("/scenarioContext/allocations/0/assignedQty", json!("23"), "RULESET_RANGE"),
        ("/agentInputs/0/message/schemaVersion", json!("0.8"), "ECONOMY_VERSION_MISMATCH"),
    ] {
        let mut tampered = request.clone();
        *tampered.pointer_mut(pointer).unwrap() = value;
        assert_eq!(step(&tampered).unwrap_err().code, code, "{pointer}");
    }

    let mut supplied = request;
    supplied["scenarioContext"]["regime"] = json!("LOW");
    supplied["scenarioContext"]["retailDemandQty"] = json!("5");
    supplied["scenarioContext"]["rawShock"] = json!({"direction":"drain","magnitudePercent":"5"});
    for (id, row) in supplied["scenarioContext"]["allocations"].as_array_mut().unwrap().iter_mut().enumerate() {
        row["assignedQty"] = if id == 0 { json!("5") } else { json!("0") };
    }
    let result = step(&supplied).unwrap();
    assert_eq!(result["state"]["expectedSupplyMgc"], "229000000");
    assert_eq!(result["state"]["sinks"]["GENESIS_PART"], "10800000");
    assert_eq!(result["state"]["pools"]["RAW"]["reserveQty"], "3800");
    assert_eq!(result["state"]["customers"][0]["turnDemand"],
        json!({"assignedQty":"5","remainingQty":"5","wtpMgc":"110920"}));
    assert_eq!(result["state"]["regime"], "LOW");
    assert_eq!(result["state"]["retailDemandQty"], "5");
    assert_eq!(result["events"].as_array().unwrap().iter()
        .find(|event| event["type"] == "NPC_DEMAND_DRAWN").unwrap()["payload"]["allocations"],
        supplied["scenarioContext"]["allocations"]);
    assert_eq!(result["events"].as_array().unwrap().iter()
        .filter(|event| event["type"] == "OBSERVATION_ISSUED").count(), 6);
}

#[test]
fn retail_exact_tie_seat_priority_rung_rotates_with_base_and_turn() {
    // Seats 1 and 4 hold identical stores at one site; one customer wants one unit. The winner is the Seat
    // with the lowest (seat - priority) mod 6, where priority = (base + turn - 1) mod 6.
    for (base, turn, winner) in [(5u32, 3u16, "1"), (2, 3, "4"), (2, 4, "1"), (1, 3, "4")] {
        let mut request = input();
        set_turn(&mut request, turn);
        request["scenarioContext"]["priorityBaseSeat"] = json!(base.to_string());
        request["prevState"]["priorityBaseSeat"] = json!(base.to_string());
        assigned(&mut request, &[(0, 5)]);
        storefront_customer(&mut request, 0);
        goods(&mut request, 1, 0, 1, vec![store("0", "2", "119000", "1", "1")]);
        goods(&mut request, 4, 0, 1, vec![store("0", "2", "119000", "1", "1")]);
        let result = checked_step(&request);
        let purchases = payloads(&result, "NPC_PURCHASED");
        assert_eq!(purchases.len(), 2, "both single units sell: base {base} turn {turn}");
        assert_eq!(purchases[0]["seat"], winner, "base {base} turn {turn}");
    }
}

#[test]
fn retail_stock_exhaustion_moves_the_next_customer_to_the_remaining_outlet() {
    let mut request = input();
    set_turn(&mut request, 3);
    assigned(&mut request, &[(0, 5)]);
    storefront_customer(&mut request, 0);
    goods(&mut request, 0, 0, 2, vec![store("0", "2", "125000", "1", "1"), store("1", "2", "119000", "1", "1")]);
    let result = checked_step(&request);
    let sites: Vec<_> = payloads(&result, "NPC_PURCHASED").iter().map(|p| p["outlet"]["siteId"].clone()).collect();
    // The cheaper site 1 (see the price tie test) sells its single unit first; the next customer takes site 0.
    assert_eq!(json!(sites), json!(["1", "0"]));
    assert_eq!(result["state"]["customers"][0]["turnDemand"]["remainingQty"], "3");
    assert_eq!(result["state"]["seats"][0]["outlets"][0]["stockQty"], "0");
    assert_eq!(result["state"]["seats"][0]["outlets"][1]["stockQty"], "0");
}
