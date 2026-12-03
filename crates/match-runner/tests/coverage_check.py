"""Assertions on the public Lane B1 Match export for the scripted DEVELOPMENT case."""

import argparse
import json
from pathlib import Path


def read_json(path):
    return json.loads(path.read_bytes())


def select(events, kind, seat=None):
    return [
        event for event in events
        if event["type"] == kind and (seat is None or event["payload"].get("seat") == str(seat))
    ]


def check_match(run, index, agreement, summary, rules):
    attempt = run / "bundle" / "matches" / f"0-{index}" / "attempt-1"
    rows = [json.loads(line) for line in (attempt / "trace.jsonl").read_bytes().splitlines()]
    events = [row["event"] for row in rows[1:-1]]
    by_sequence = {event["sequence"]: event for event in events}

    build = select(events, "RETAIL_STORE_BUILT", 0)
    assert len(build) == 1, f"Match {index}: expected Seat 0 physical construction, saw {len(build)}"
    built, = build
    activation, = select(events, "RETAIL_STORE_ACTIVATED", 0)
    seat_zero_observations = select(events, "OBSERVATION_ISSUED", 0)
    assert built["turn"] == "1" and built["payload"]["activationTurn"] == "2"
    assert activation["turn"] == "2" and activation["payload"]["siteId"] == built["payload"]["siteId"]
    assert int(activation["sequence"]) < int(seat_zero_observations[1]["sequence"])

    purchases = select(events, "NPC_PURCHASED")
    channels = {"STORE": (0, []), "ONLINE": (1, [])}
    reserves = {}
    produced = {0: 0, 1: 0}
    for event in events:
        payload = event["payload"]
        if event["type"] == "JOB_COMPLETED":
            job = payload["job"]
            owner = int(job["owner"])
            if owner in produced and job["role"] == "Trader":
                assert int(job["inputsConsumed"]["PART"]) == 2 * int(job["quantity"])
                produced[owner] += int(job["quantity"])
        elif event["type"] == "OUTLET_STOCK_RESERVED":
            key = (event["turn"], payload["seat"], payload["outlet"]["channel"])
            assert key not in reserves
            reserves[key] = int(payload["qty"])
        elif event["type"] in ("NPC_PURCHASED", "OUTLET_RESERVATION_RELEASED"):
            channel = payload["outlet"]["channel"]
            key = (event["turn"], payload["seat"], channel)
            reserves[key] -= int(payload["qty"])
            assert reserves[key] >= 0
            if event["type"] != "NPC_PURCHASED":
                continue
            seat, sales = channels[channel]
            assert payload["seat"] == str(seat)
            sales.append(event["sequence"])
            assert len(sales) <= produced[seat]
            gross = by_sequence[payload["grossTransferSequence"]]
            assert gross["type"] == "LEDGER_TRANSFER" and gross["turn"] == event["turn"]
            assert gross["payload"] == {
                "amountMgc": payload["askMgc"], "reason": "NPC_PURCHASE",
                "from": {"kind": "NPC_WALLET", "customerId": payload["customerId"]},
                "to": {"kind": "AGENT", "seat": str(seat)},
            }
            if channel == "STORE":
                assert payload["outlet"]["siteId"] == built["payload"]["siteId"]
                assert payload["fulfilment"] is None
            else:
                fulfilment = payload["fulfilment"]
                fee = by_sequence[fulfilment["feeTransferSequence"]]
                assert fulfilment["feeMgc"] == "4000"
                assert fee["type"] == "LEDGER_TRANSFER" and fee["turn"] == event["turn"]
                assert fee["payload"] == {
                    "amountMgc": "4000", "reason": "ONLINE_FULFILMENT",
                    "from": {"kind": "AGENT", "seat": str(seat)}, "to": {"kind": "FEE"},
                }
                assert int(gross["sequence"]) < int(fee["sequence"]) < int(event["sequence"])

    assert purchases and all(sales for _, sales in channels.values()), f"Match {index}: missing channel sale"
    assert all(quantity == 0 for quantity in reserves.values())

    bankrupt, = select(events, "BANKRUPTCY", 2)
    inactive, = select(events, "RUNTIME_FAILURE", 3)
    assert inactive["turn"] == "4" and inactive["payload"]["reason"] == "PROTOCOL_VIOLATION"
    assert len(select(events, "BANKRUPTCY")) == len(select(events, "RUNTIME_FAILURE")) == 1
    charges = [
        event for event in select(events, "LEDGER_TRANSFER")
        if event["payload"]["from"] == {"kind": "AGENT", "seat": "2"}
    ]
    prior_charge = [
        event for event in select(events, "CHARGES_APPLIED", 2)
        if int(event["turn"]) == int(bankrupt["turn"]) - 1
    ]
    paid, = prior_charge
    upkeep = rules["production"]["Producer"]["upkeepMgc"]
    store_upkeep = rules["npc"]["retail"]["storeUpkeepMgc"]
    assert paid["payload"]["storeUpkeepMgc"] == store_upkeep and paid["payload"]["upkeepMgc"] == upkeep
    action_fee = int(rules["actionFeeMgc"])
    cash = int(summary["startingCashMgc"])
    for transfer in select(events, "LEDGER_TRANSFER"):
        payload = transfer["payload"]
        amount = int(payload["amountMgc"])
        account = {"kind": "AGENT", "seat": "2"}
        if account in (payload["to"], payload["from"]):
            assert int(transfer["sequence"]) < int(bankrupt["sequence"])
        if transfer["turn"] == bankrupt["turn"]:
            break
        cash += amount * ((payload["to"] == account) - (payload["from"] == account))
    buy = min(cash - action_fee - 100, 500_000)
    fee, swap, seizure = [event for event in charges if event["turn"] == bankrupt["turn"]]
    assert fee["payload"]["reason"] == "ACTION_FEE" and int(fee["payload"]["amountMgc"]) == action_fee
    assert swap["payload"]["reason"] == "SWAP" and int(swap["payload"]["amountMgc"]) == buy
    seized_cash = cash - action_fee - buy
    assert int(bankrupt["payload"]["seizedMgc"]) == seized_cash
    assert seizure == charges[-1]
    assert seizure["payload"] == {
        "amountMgc": str(seized_cash), "reason": "BANKRUPTCY_SEIZURE",
        "from": {"kind": "AGENT", "seat": "2"}, "to": {"kind": "SEIZURE"},
    }
    assert all(
        event["payload"]["reason"] != "MANDATORY_CHARGES"
        for event in charges if event["turn"] == bankrupt["turn"]
    )
    destroyed, = select(events, "RESOURCE_DESTROYED", 2)
    assert destroyed["turn"] == bankrupt["turn"]
    assert destroyed["payload"]["reason"] == "BANKRUPTCY_INVENTORY"
    assert destroyed["payload"]["resource"] == "RAW" and int(destroyed["payload"]["qty"]) > 0
    due = int(upkeep) + int(store_upkeep) + int(rules["holdingMgc"]["RAW"]) * int(destroyed["payload"]["qty"])
    assert 0 < seized_cash < due
    failed_store, = select(events, "RETAIL_STORE_ACTIVATED", 2)
    failed_online, = select(events, "SALES_CONFIGURED", 2)
    assert failed_online["payload"]["outlet"]["channel"] == "ONLINE"
    assert int(failed_store["sequence"]) < int(bankrupt["sequence"])
    assert int(failed_online["sequence"]) < int(bankrupt["sequence"])

    assert rows[-1]["status"] == "COMPLETED"
    terminal = rows[-1]["terminalBalances"]
    assert len(terminal["agents"]) == 6 and len(terminal["npcWallets"]) == 96
    supply = sum(
        sum(map(int, value)) if key == "agents"
        else sum(int(wallet["walletMgc"]) for wallet in value) if key == "npcWallets"
        else int(value)
        for key, value in terminal.items()
    )
    assert supply == 229_000_000 and terminal["GENESIS_PART"] == "10800000"
    assert terminal["agents"][2] == "0" and terminal["SEIZURE"] == str(seized_cash)
    for transfer in select(events, "LEDGER_TRANSFER"):
        assert "GENESIS_PART" not in (transfer["payload"]["from"]["kind"], transfer["payload"]["to"]["kind"])
        if int(transfer["sequence"]) > int(bankrupt["sequence"]):
            assert {"kind": "AGENT", "seat": "2"} not in (transfer["payload"]["from"], transfer["payload"]["to"])
    final_marks = select(events, "MATCH_END")[0]["payload"]["finalMarks"]
    assert final_marks[2]["cashMgc"] == final_marks[2]["salvageMgc"] == "0"
    assert [int(event["turn"]) for event in select(events, "TURN_STATE_DIGEST")] == list(range(1, 61))
    assert [p.name for p in attempt.parent.iterdir()] == ["attempt-1"]
    assert not summary["evidenceGaps"]
    seats = summary["seats"]
    assert len({row["pid"] for row in seats if row["pid"]}) == 6
    assert seats[2]["finalStatus"] == "BANKRUPT", (
        f"Match {index}: BANKRUPTCY event {bankrupt['sequence']} but Seat 2 finalStatus is {seats[2]['finalStatus']}"
    )
    assert seats[3]["finalStatus"] == "INACTIVE"

    lifecycle = {2: int(bankrupt["turn"]), 3: int(inactive["turn"])}
    for seat in range(6):
        turns = list(range(1, lifecycle.get(seat, 60) + 1))
        assert [int(event["turn"]) for event in select(events, "OBSERVATION_ISSUED", seat)] == turns
        assert agreement["seats"][seat]["delivered"] == len(turns)
    assert agreement["fullyAgreeing"] + agreement["justifiedAbsences"] == 360
    assert agreement["justifiedAbsences"] == sum(60 - turn for turn in lifecycle.values())
    assert agreement["fullyAgreeing"] == agreement["expectedObservations"]
    return {
        "match": index, "tier": summary["tierId"], "scenarioSeed": summary["scenarioSeed"],
        "events": len(events), "acceptedFrames": sum(row["acceptedFrames"] for row in seats),
        "physicalSales": len(channels["STORE"][1]), "firstPhysicalSale": by_sequence[channels["STORE"][1][0]],
        "onlineSales": len(channels["ONLINE"][1]), "firstOnlineSale": by_sequence[channels["ONLINE"][1][0]],
        "construction": built, "activation": activation, "bankruptcy": bankrupt,
        "cashBeforeFinalBuyMgc": cash, "cashBeforeChargesMgc": seized_cash, "unpaidChargesMgc": due,
        "priorMandatoryCharge": paid, "inventoryDestroyed": destroyed,
        "physicalOutletBeforeBankruptcy": failed_store, "onlineOutletBeforeBankruptcy": failed_online,
        "inactivity": inactive, "observations": agreement["fullyAgreeing"],
        "justifiedAbsences": agreement["justifiedAbsences"], "terminalTotalMgc": supply,
        "record60": select(events, "TURN_STATE_DIGEST")[-1], "terminalBalances": terminal,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("--match", type=int, choices=range(3))
    args = parser.parse_args()
    agreements = read_json(args.run / "observation-agreement.json")
    assert agreements["agreement"] == "AGREE"
    rules = read_json(args.run / "bundle" / "ruleset.json")
    summaries = read_json(args.run / "run-summary.json")["matches"]
    indices = range(3) if args.match is None else [args.match]
    checks = [check_match(args.run, index, agreements["matches"][index], summaries[index], rules) for index in indices]
    print(json.dumps(checks, indent=2))


if __name__ == "__main__":
    main()
