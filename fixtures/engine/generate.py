"""Materialize worked step vectors with Python arithmetic and PyCryptodome Keccak."""

import argparse
import copy
import hashlib
import json
from fractions import Fraction
from itertools import count
from pathlib import Path

from Crypto.Hash import keccak

ROOT = Path(__file__).resolve().parents[2]

def dec(data):
    if type(data) is int:
        return str(data)
    if isinstance(data, list):
        return [dec(item) for item in data]
    if isinstance(data, dict):
        return {key: dec(value) for key, value in data.items()}
    return data


def candidate_ruleset():
    source = ROOT / "tests/schema/fixtures/valid/ruleset--candidate.json"
    return json.loads(source.read_text(encoding="utf-8"))


# Schema-valid candidate encoding of RULESET.md §§3–8, 12.
RULESET = candidate_ruleset()
START_CASH = int(RULESET["match"]["startingCashMgc"])
DEFAULT_TREASURY = int(RULESET["genesis"]["npcTreasuryMgc"])
CAL_TREASURY = 25_000_000  # RULESET.md §3, calibration example
POOL_CASH = {key: int(pool["reserveMgc"]) for key, pool in RULESET["genesis"]["pools"].items()}
POOL_UNITS = {key: int(pool["reserveQty"]) for key, pool in RULESET["genesis"]["pools"].items()}
ACTION_FEE = int(RULESET["actionFeeMgc"])
UPKEEP = int(RULESET["production"]["Producer"]["upkeepMgc"])
HOLDING = {key: int(value) for key, value in RULESET["holdingMgc"].items()}
SALVAGE = {key: int(value) for key, value in RULESET["salvageMgc"].items()}
FACILITY_COST = int(RULESET["production"]["Producer"]["facilityCostMgc"])
AMM_MULTIPLIER = int(RULESET["amm"]["feeMultiplier"])
AMM_DENOMINATOR = int(RULESET["amm"]["feeDenominator"])
DEMAND_QTY = int(RULESET["npc"]["demand"]["LOW"]["minQty"])
DEMAND_CAP = int(RULESET["npc"]["demand"]["LOW"]["minCapMgc"])
SEAT_COUNT = int(RULESET["match"]["seats"])
LAST_TURN = int(RULESET["match"]["turns"])
VERSION = RULESET["schemaVersion"]
STATE_DOMAIN = b"AGENTCAPITAL_STATE_V1"  # interfaces/HASH_PREIMAGES.md
RNG_DOMAIN = b"AGENTCAPITAL_RNG_V1"
UINT64_MAX = (1 << 64) - 1
PRODUCER = RULESET["production"]["Producer"]


def game_state(snapshot, *, tier=0, priority=0):
    """Encode the worked snapshot as the shared GameState."""
    roles = ("Producer", "Manufacturer", "Trader")
    accounts = snapshot["accounts"]
    seats = []
    for i, agent in enumerate(snapshot["seats"]):
        active = dict.fromkeys(roles, 0)
        pending = active.copy()
        for item in agent["facilities"]:
            (active if item["activeTurn"] <= snapshot["turn"] else pending)[item["role"]] += 1
        jobs = [dict(id=item["jobId"], owner=i, role=item["role"], quantity=item["qty"],
                     inputsConsumed={key: item["inputsConsumed"].get(key, 0) for key in ("RAW", "PART")},
                     gcSpentMgc=item["recipeFeeMgc"], startTurn=item["startTurn"],
                     completionTurn=item["completionTurn"]) for item in agent["jobs"]]
        seats.append(dict(status=agent["status"], cashMgc=accounts[f"SEAT:{i}"], inventory=agent["inventory"],
                          activeFacilities=active, pendingFacilities=pending, jobs=jobs,
                          attemptsUsed=agent["attemptsUsed"], protocolViolations=0,
                          turnCounters=dict(capacityUsed=dict.fromkeys(roles, 0), economicIntents=0,
                                            infoRequests=0, agentMessages=0, agentBytes=0),
                          matchAgentBytes=agent.get("matchAgentBytes", 0), pendingIntents=[], waitReceived=False))
    turn = snapshot["turn"]
    return dict(schemaVersion=VERSION, turn=turn, phase="RECORD" if turn else "GENESIS", tierId=tier,
                priorityBaseSeat=priority, expectedSupplyMgc=snapshot["expectedSupplyMgc"],
                nextJobId=snapshot["nextJobId"],
                seats=seats, npcTreasuryMgc=accounts["NPC"],
                pools={role: dict(reserveQty=qty, reserveMgc=accounts[f"{role}_POOL"])
                       for role, qty in snapshot["poolUnits"].items()},
                sinks={name: accounts[name] for name in ("FEE", "FACILITY", "RECIPE", "SEIZURE")},
                regime=snapshot["regime"], demand=dict(qty=DEMAND_QTY, capMgc=DEMAND_CAP) if turn else None,
                reservations=[], shockNotices=[], previousNpcResult=snapshot["previousGoodsResults"] if turn else None)


def state(turn, *, treasury=DEFAULT_TREASURY, starting_cash=START_CASH):
    accounts = {f"SEAT:{seat}": starting_cash for seat in range(SEAT_COUNT)}
    accounts.update(NPC=treasury, RAW_POOL=POOL_CASH["RAW"], PART_POOL=POOL_CASH["PART"],
                    FEE=0, FACILITY=0, RECIPE=0, SEIZURE=0)
    return dict(schemaVersion=VERSION, turn=turn, nextJobId=1,
                expectedSupplyMgc=sum(accounts.values()), accounts=accounts,
                poolUnits=POOL_UNITS.copy(), regime="LOW" if turn else None,
                previousGoodsResults=dict(filledQty=0, lowestAskMgc=None, highestAskMgc=None),
                seats=[dict(status="ACTIVE", inventory=dict(RAW=0, PART=0, GOODS=0),
                            facilities=[], jobs=[], attemptsUsed=0) for _ in range(SEAT_COUNT)])


def facility(role, built):
    return dict(role=role, builtTurn=built, activeTurn=built + 1)


def job(role, qty, start, completion, inputs, cost):
    return dict(jobId=1, role=role, qty=qty, startTurn=start, completionTurn=completion,
                inputsConsumed=inputs, recipeFeeMgc=cost)


def shift_cash(snapshot, source, target, amount):
    snapshot["accounts"][source] -= amount
    snapshot["accounts"][target] += amount


def event(type_, **fields):
    return dict(type=type_, **fields)


def transfer(source, target, amount, *, reason=None):
    fields = {"from": source, "to": target, "amountMgc": amount}
    if reason:
        fields["reason"] = reason
    return event("LEDGER_TRANSFER", **fields)


def accepted(seat, index):
    # Verifier order inside a Turn: state-transition event, then ACTION_ACCEPTED.
    return event("ACTION_ACCEPTED", seat=seat, intentIndex=index)


def vector(snapshot, intents=None, *, tier=0, demand=DEMAND_QTY, priority=0):
    intents = intents or {}
    inputs = []
    for seat, agent in enumerate(snapshot["seats"]):
        if agent["status"] != "ACTIVE":
            continue
        for payload in [*intents.get(seat, []), None]:
            message = dict(schemaVersion=VERSION, turn=snapshot["turn"] + 1, id=len(inputs) + 1,
                           type="WAIT" if payload is None else "INTENT")
            if payload is not None:
                message["intent"] = payload
            inputs.append(dict(seatId=seat, message=message))
    return dict(schemaVersion=VERSION, rulesetVersion=VERSION,
                lastEventSequence=1 if snapshot["turn"] == 0 else 1000,
                prevState=game_state(snapshot, tier=tier, priority=priority),
                scenarioContext=dict(tierId=tier, priorityBaseSeat=priority,
                regime="LOW", demandQty=demand, demandCapMgc=DEMAND_CAP, rawShock=None,
                forecastSignal=None), agentInputs=inputs, runtimeFailureObservations=[],
                expected=dict(values=[], orderedEvents=[], absentEvents=[]))


def expect(case, path, value):
    case["expected"]["values"].append(dict(path=path, value=dec(value)))


def cash_path(account):
    if account.startswith("SEAT:"):
        return ["state", "seats", int(account.split(":")[1]), "cashMgc"]
    if account.endswith("_POOL"):
        return ["state", "pools", account.split("_")[0], "reserveMgc"]
    if account == "NPC":
        return ["state", "npcTreasuryMgc"]
    return ["state", "sinks", account]


def actions(case, *events):
    case["expected"]["orderedEvents"].extend(events)


def conservation():
    before = state(0, treasury=CAL_TREASURY)
    case = vector(before, {0: [dict(type="build", role="Producer")]})
    after = copy.deepcopy(before)
    shift_cash(after, "SEAT:0", "FEE", ACTION_FEE)
    shift_cash(after, "SEAT:0", "FACILITY", FACILITY_COST)
    case["expected"]["ledger"] = dict(before=before["accounts"], after=after["accounts"],
                                     supply=179_000_000)
    expect(case, ["state", "expectedSupplyMgc"], 179_000_000)
    for account, amount in after["accounts"].items():
        expect(case, cash_path(account), amount)
    expect(case, ["state", "seats", 0, "pendingFacilities", "Producer"], 1)
    actions(case, transfer("SEAT:0", "FEE", ACTION_FEE), transfer("SEAT:0", "FACILITY", FACILITY_COST),
            event("FACILITY_BUILT", seat=0, intentIndex=0, role="Producer"), accepted(0, 0))
    return case


def amm():
    amount = 100_400
    effective = Fraction(AMM_MULTIPLIER, AMM_DENOMINATOR) * amount
    output = int(POOL_UNITS["RAW"] * effective / (POOL_CASH["RAW"] + effective))
    assert output == 9
    assert POOL_UNITS["RAW"] * amount // (POOL_CASH["RAW"] + amount) == 10
    before = state(0)
    case = vector(before, {0: [dict(type="swap", pool="RAW", direction="buy", amountIn=amount, minOut=output)]})
    expect(case, ["state", "seats", 0, "inventory", "RAW"], output)
    expect(case, ["state", "pools", "RAW", "reserveQty"], POOL_UNITS["RAW"] - output)
    expect(case, cash_path("RAW_POOL"), POOL_CASH["RAW"] + amount)
    expect(case, cash_path("SEAT:0"), START_CASH - amount - ACTION_FEE - HOLDING["RAW"] * output)
    expect(case, cash_path("FEE"), ACTION_FEE + HOLDING["RAW"] * output)
    actions(case, transfer("SEAT:0", "FEE", ACTION_FEE), transfer("SEAT:0", "RAW_POOL", amount),
            event("SWAP_EXECUTED", seat=0, pool="RAW", amountIn=amount, amountOut=output), accepted(0, 0),
            transfer("SEAT:0", "FEE", HOLDING["RAW"] * output))
    return case


def production():
    before = state(LAST_TURN - 1)
    before["nextJobId"] = 2
    agent = before["seats"][0]
    producer = RULESET["production"]["Producer"]
    started = LAST_TURN - int(producer["durationTurns"])
    agent["facilities"] = [facility("Producer", started - 1)]
    recipe = 2 * int(producer["feePerUnitMgc"])
    agent["jobs"] = [job("Producer", 2, started, LAST_TURN, {}, recipe)]
    shift_cash(before, "SEAT:0", "FACILITY", FACILITY_COST)
    shift_cash(before, "SEAT:0", "RECIPE", recipe)
    shift_cash(before, "SEAT:0", "FEE", UPKEEP + 2 * ACTION_FEE)
    agent["attemptsUsed"] = 2
    effective = Fraction(AMM_MULTIPLIER, AMM_DENOMINATOR) * 2
    amount_out = int(POOL_CASH["RAW"] * effective / (POOL_UNITS["RAW"] + effective))
    case = vector(before, {0: [dict(type="swap", pool="RAW", direction="sell", amountIn=2, minOut=amount_out)]})
    expect(case, ["state", "seats", 0, "jobs"], [])
    expect(case, ["state", "seats", 0, "inventory", "RAW"], 0)
    expect(case, cash_path("SEAT:0"), before["accounts"]["SEAT:0"] + amount_out - ACTION_FEE - UPKEEP)
    expect(case, cash_path("RAW_POOL"), POOL_CASH["RAW"] - amount_out)
    expect(case, ["state", "pools", "RAW", "reserveQty"], POOL_UNITS["RAW"] + 2)
    expect(case, cash_path("FEE"), before["accounts"]["FEE"] + ACTION_FEE + UPKEEP)
    actions(case, event("JOB_COMPLETED", job=dict(id=1, owner=0, role="Producer", quantity=2,
                                                 completionTurn=LAST_TURN)),
            event("OBSERVATION_ISSUED", seat=0),
            event("SWAP_EXECUTED", seat=0, amountOut=amount_out))
    return case


def charges(bankrupt):
    before = state(8)
    agent = before["seats"][0]
    agent.update(status="INACTIVE", facilities=[facility("Producer", 5)],
                 inventory=dict(RAW=2, PART=3, GOODS=1))
    due = UPKEEP + sum(HOLDING[role] * qty for role, qty in agent["inventory"].items())
    assert due == 7_300
    cash = due - int(bankrupt)
    shift_cash(before, "SEAT:0", "FACILITY", FACILITY_COST)
    shift_cash(before, "SEAT:0", "FEE", START_CASH - cash - FACILITY_COST)
    case = vector(before)
    expect(case, cash_path("SEAT:0"), 0)
    if bankrupt:
        expect(case, ["state", "seats", 0, "status"], "BANKRUPT")
        expect(case, ["state", "seats", 0, "inventory"], dict(RAW=0, PART=0, GOODS=0))
        expect(case, ["state", "seats", 0, "activeFacilities"], dict(Producer=0, Manufacturer=0, Trader=0))
        expect(case, cash_path("SEIZURE"), cash)
        expect(case, cash_path("FEE"), before["accounts"]["FEE"])
        actions(case, transfer("SEAT:0", "SEIZURE", cash), event("BANKRUPTCY", seat=0, seizedMgc=cash))
        # The three resource sink events are required independently of their order.
        case["expected"]["requiredEvents"] = [
            event("RESOURCE_DESTROYED", seat=0, resource=resource, qty=qty, reason="BANKRUPTCY_INVENTORY")
            for resource, qty in before["seats"][0]["inventory"].items()
        ]
        case["expected"]["absentEvents"].append(event("LEDGER_TRANSFER", **{"from": "SEAT:0", "to": "FEE"}))
    else:
        expect(case, ["state", "seats", 0, "status"], "INACTIVE")
        expect(case, cash_path("FEE"), before["accounts"]["FEE"] + due)
        actions(case, transfer("SEAT:0", "FEE", due),
                event("CHARGES_APPLIED", seat=0, upkeepMgc=UPKEEP, holdingMgc=due - UPKEEP))
    case["expected"]["absentEvents"].append(event("OBSERVATION_ISSUED", seat=0))
    return case


def budget():
    before = state(17)
    limit = int(RULESET["attemptBudgets"]["Constrained"])
    before["seats"][0]["attemptsUsed"] = limit - 1
    shift_cash(before, "SEAT:0", "FEE", (limit - 1) * ACTION_FEE)
    intent = dict(type="produce", role="Producer", qty=1)
    case = vector(before, {0: [intent, intent]})
    case["expectedRejectionCodes"] = ["BUDGET_EXHAUSTED", "NO_FACILITY"]
    expect(case, ["toolAccounting", 0], dict(seatId=0, usedBefore=limit - 1, usedAfter=limit,
                                            collectionRejections=[dict(inputIndex=1, code="BUDGET_EXHAUSTED")]))
    expect(case, ["state", "seats", 0, "attemptsUsed"], limit)
    expect(case, cash_path("SEAT:0"), START_CASH - limit * ACTION_FEE)
    expect(case, cash_path("FEE"), limit * ACTION_FEE)
    actions(case, event("INTENT_COLLECTED", seat=0, intentIndex=0, attemptsUsed=limit, attemptsRemaining=0),
            event("WAIT_RECEIVED", seat=0), transfer("SEAT:0", "FEE", ACTION_FEE),
            event("ACTION_REJECTED", seat=0, intentIndex=0, code="NO_FACILITY"))
    case["expected"]["absentEvents"].append(event("INTENT_COLLECTED", seat=0, intentIndex=1))
    return case


def priority():
    before = state(5)
    ask = DEMAND_CAP
    for seat in (0, 5):
        before["seats"][seat]["inventory"]["GOODS"] = 2
    offer = dict(type="offer_goods", qty=2, askMgc=ask)
    case = vector(before, {0: [offer], 5: [offer]})
    expect(case, cash_path("NPC"), DEFAULT_TREASURY - DEMAND_QTY * ask)
    for seat, filled in [(5, 2), (0, 1)]:
        expect(case, cash_path(f"SEAT:{seat}"),
               START_CASH + filled * ask - ACTION_FEE - (2 - filled) * HOLDING["GOODS"])
        expect(case, ["state", "seats", seat, "inventory", "GOODS"], 2 - filled)
    expect(case, ["state", "reservations"], [])
    expect(case, cash_path("FEE"), 2 * ACTION_FEE + HOLDING["GOODS"])
    expect(case, ["state", "previousNpcResult"], npc_result((2, ask), (1, ask)))
    actions(case, event("OFFER_RESERVED", seat=5), accepted(5, 0),
            event("OFFER_RESERVED", seat=0), accepted(0, 0),
            event("GOODS_FILLED", seat=5, qty=2, askMgc=ask),
            event("GOODS_FILLED", seat=0, qty=1, askMgc=ask),
            event("RESERVATION_RELEASED", seat=0, qty=1),
            transfer("SEAT:0", "FEE", HOLDING["GOODS"]))
    return case


def salvage():
    before = state(LAST_TURN - 1)
    before["nextJobId"] = 2
    agent = before["seats"][0]
    inventory = dict(RAW=2, PART=3, GOODS=1)
    recipe = RULESET["production"]["Manufacturer"]
    cost = 2 * int(recipe["feePerUnitMgc"])
    started = LAST_TURN - 1
    completes = started + int(recipe["durationTurns"])
    assert completes == LAST_TURN + 1
    agent.update(inventory=inventory, facilities=[facility("Manufacturer", LAST_TURN - 2)], attemptsUsed=2,
                 jobs=[job("Manufacturer", 2, started, completes,
                           dict(RAW=2 * int(recipe["inputsPerUnit"]["RAW"])), cost)])
    shift_cash(before, "SEAT:0", "FACILITY", int(recipe["facilityCostMgc"]))
    shift_cash(before, "SEAT:0", "RECIPE", cost)
    upkeep = int(recipe["upkeepMgc"])
    shift_cash(before, "SEAT:0", "FEE", upkeep + 2 * ACTION_FEE)
    due = upkeep + sum(HOLDING[role] * qty for role, qty in inventory.items())
    cash = before["accounts"]["SEAT:0"] - due
    mark = cash + sum(SALVAGE[role] * qty for role, qty in inventory.items())
    case = vector(before)
    expect(case, cash_path("SEAT:0"), cash)
    expect(case, cash_path("RECIPE"), cost)
    expect(case, cash_path("FEE"), before["accounts"]["FEE"] + due)
    expect(case, ["state", "seats", 0, "inventory"], inventory)
    expect(case, ["state", "seats", 0, "jobs"], [])
    case["expected"]["absentEvents"].append(event("JOB_COMPLETED", job=dict(owner=0)))
    actions(case, event("RESOURCE_DESTROYED", seat=0, qty=2, resource="PART",
                        reason="MATCH_END_WORK_IN_PROGRESS"),
            event("TURN_STATE_DIGEST", turn=LAST_TURN), event("MATCH_END", turn=LAST_TURN))
    expect(case, ["events", -1, "payload", "finalMarks", 0, "finalMarkMgc"], mark)
    expect(case, ["events", -1, "payload", "finalMarks", 0, "profitMgc"], mark - START_CASH)
    return case


def multi_seat_charges():
    before = state(5)
    settings = {1: ("ACTIVE", "RAW", 2), 3: ("ACTIVE", "GOODS", 1), 5: ("INACTIVE", "PART", 3)}
    holding = {seat: qty * HOLDING[resource] for seat, (_, resource, qty) in settings.items()}
    for seat, (status, resource, qty) in settings.items():
        before["seats"][seat].update(status=status, facilities=[facility("Producer", 3)])
        before["seats"][seat]["inventory"][resource] = qty
        shift_cash(before, f"SEAT:{seat}", "FACILITY", FACILITY_COST)
    short = UPKEEP + holding[3] - 1
    shift_cash(before, "SEAT:3", "FEE", before["accounts"]["SEAT:3"] - short)
    case = vector(before, priority=5)
    for seat in (1, 5):
        due = UPKEEP + holding[seat]
        expect(case, cash_path(f"SEAT:{seat}"), before["accounts"][f"SEAT:{seat}"] - due)
    expect(case, cash_path("FEE"), before["accounts"]["FEE"] + 2 * UPKEEP + holding[1] + holding[5])
    expect(case, cash_path("SEIZURE"), short)
    expect(case, cash_path("SEAT:3"), 0)
    expect(case, ["state", "seats", 3, "status"], "BANKRUPT")
    expect(case, ["state", "seats", 3, "inventory", "GOODS"], 0)
    expect(case, ["state", "seats", 3, "activeFacilities", "Producer"], 0)
    actions(case, transfer("SEAT:1", "FEE", UPKEEP + holding[1], reason="MANDATORY_CHARGES"),
            event("CHARGES_APPLIED", seat=1, upkeepMgc=UPKEEP, holdingMgc=holding[1]),
            transfer("SEAT:3", "SEIZURE", short, reason="BANKRUPTCY_SEIZURE"),
            event("BANKRUPTCY", seat=3, seizedMgc=short),
            transfer("SEAT:5", "FEE", UPKEEP + holding[5], reason="MANDATORY_CHARGES"),
            event("CHARGES_APPLIED", seat=5, upkeepMgc=UPKEEP, holdingMgc=holding[5]))
    case["expected"]["requiredEvents"] = [
        event("RESOURCE_DESTROYED", seat=3, resource="GOODS", qty=1, reason="BANKRUPTCY_INVENTORY")
    ]
    case["expected"]["absentEvents"].append(event("OBSERVATION_ISSUED", seat=5))
    return case


def with_one_active_seat(turn):
    before = state(turn)
    for agent in before["seats"][1:]:
        agent["status"] = "INACTIVE"
    return before


def failure_at(cursor, reason):
    before = with_one_active_seat(5)
    if cursor < 4:
        before["seats"][1]["status"] = "ACTIVE"
    before["seats"][0].update(facilities=[facility("Producer", 3)], attemptsUsed=1)
    before["seats"][0]["inventory"]["RAW"] = 2
    shift_cash(before, "SEAT:0", "FACILITY", FACILITY_COST)
    shift_cash(before, "SEAT:0", "FEE", ACTION_FEE)
    case = vector(before, {0: [dict(type="build", role="Manufacturer"), dict(type="build", role="Trader")]})
    case["agentInputs"].insert(0, dict(seatId=0, message=dict(
        schemaVersion=VERSION, turn=6, id=0, type="INFO_REQUEST", tool="forecast")))
    case["agentInputs"] = case["agentInputs"][:cursor] + [
        entry for entry in case["agentInputs"] if entry["seatId"] == 1
    ]
    case["rulesetOverride"] = dict(RULESET, forecastEnabled=True)
    case["scenarioContext"]["forecastSignal"] = "LOW"
    case["runtimeFailureObservations"] = [dict(seatId=0, beforeInput=cursor, reason=reason)]
    case["expectedRejectionCodes"] = [reason]

    forecast_paid = int(RULESET["forecast"]["feeMgc"]) if cursor else 0
    due = UPKEEP + 2 * HOLDING["RAW"]
    expect(case, cash_path("SEAT:0"), before["accounts"]["SEAT:0"] - forecast_paid - due)
    expect(case, cash_path("FEE"), ACTION_FEE + forecast_paid + due)
    expect(case, ["state", "seats", 0, "status"], "INACTIVE")
    actions(case, event("OBSERVATION_ISSUED", seat=0))
    # The forecast is committed before collection. Only economic intents are discarded.
    if cursor:
        actions(case, event("INFO_RESPONDED", seat=0, result=dict(status="ACCEPTED"), attemptsUsed=2))
    else:
        case["expected"]["absentEvents"].append(event("INFO_RESPONDED", seat=0))
    for index in range(max(0, min(cursor - 1, 2))):
        actions(case, event("INTENT_COLLECTED", seat=0, intentIndex=index, attemptsUsed=3 + index))
    if cursor == 4:
        actions(case, event("WAIT_RECEIVED", seat=0))
    actions(case, event("RUNTIME_FAILURE", seat=0, reason=reason))
    if cursor < 4:
        actions(case, event("WAIT_RECEIVED", seat=1))
    actions(case, transfer("SEAT:0", "FEE", due, reason="MANDATORY_CHARGES"),
            event("CHARGES_APPLIED", seat=0, upkeepMgc=UPKEEP, holdingMgc=2 * HOLDING["RAW"]))
    case["expected"]["discardedIntents"] = [
        dict(seat=0, intentIndex=index, reason=reason) for index in range(max(0, min(cursor - 1, 2)))
    ]
    case["expected"]["absentEvents"].extend([
        event("LEDGER_TRANSFER", **{"from": "SEAT:0"}, reason="ACTION_FEE"),
        event("ACTION_ACCEPTED", seat=0), event("FACILITY_BUILT", seat=0),
    ])
    return case


def match_bytes_boundary(over):
    before = with_one_active_seat(5)
    limit = int(RULESET["runtime"]["byteLimits"]["maxMatchBytes"])
    case = vector(before)
    message = case["agentInputs"][0]["message"]
    # Synthetic pre-state. The candidate Match limit exceeds 60 times its Turn limit.
    prior = limit - len(canonical(dec(message))) + int(over)
    case["prevState"]["seats"][0]["matchAgentBytes"] = prior
    runtime_boundary(case, "maxMatchBytes", "BYTE_LIMIT" if over else None,
                     detail="MATCH_BYTES" if over else None)
    return case


def runtime_boundary(case, limit, code, *, padding=0, detail=None):
    candidate = case["agentInputs"][-1]
    assert candidate["seatId"] == 0
    case["runtimeBoundary"] = dict(seatId=0, message=candidate["message"],
                                   padding=padding, limit=limit, expectedCode=code)
    if detail is not None:
        case["runtimeBoundary"]["detail"] = detail
    if padding:
        case.setdefault("inputPadding", [0] * len(case["agentInputs"]))[-1] = padding
    if code is None:
        actions(case, event("WAIT_RECEIVED", seat=0))
        return

    case["agentInputs"].pop()
    if "inputPadding" in case:
        case["inputPadding"].pop()
    case.setdefault("expectedRejectionCodes", []).append(code)
    case["runtimeFailureObservations"] = [
        dict(seatId=0, beforeInput=len(case["agentInputs"]), reason=code)
    ]
    case["expected"]["discardedIntents"] = []
    expect(case, ["state", "seats", 0, "status"], "INACTIVE")
    actions(case, event("RUNTIME_FAILURE", seat=0, reason=code))
    case["expected"]["absentEvents"].append(event("WAIT_RECEIVED", seat=0))


def exhausted_turn(rejections):
    before = with_one_active_seat(17)
    budget = int(RULESET["attemptBudgets"]["Constrained"])
    before["seats"][0]["attemptsUsed"] = budget
    shift_cash(before, "SEAT:0", "FEE", budget * ACTION_FEE)
    case = vector(before, {0: [dict(type="build", role="Producer")] * rejections})
    case["expectedRejectionCodes"] = ["BUDGET_EXHAUSTED"] * rejections
    expect(case, ["toolAccounting", 0], dict(
        seatId=0, usedBefore=budget, usedAfter=budget,
        collectionRejections=[dict(inputIndex=i, code="BUDGET_EXHAUSTED") for i in range(rejections)]))
    case["expected"]["absentEvents"].append(event("INTENT_COLLECTED", seat=0))
    return case


def message_count_boundary(over):
    count = int(RULESET["turnCaps"]["agentMessages"])
    case = exhausted_turn(count - 1 + int(over))
    runtime_boundary(case, "agentMessages", "MESSAGE_LIMIT" if over else None)
    return case


def message_bytes_boundary(over):
    case = vector(with_one_active_seat(5))
    size = int(RULESET["runtime"]["byteLimits"]["maxMessageBytes"]) + int(over)
    padding = size - len(canonical(dec(case["agentInputs"][-1]["message"])))
    runtime_boundary(case, "maxMessageBytes", "MALFORMED" if over else None,
                     padding=padding, detail="MESSAGE_BYTES" if over else None)
    return case


def turn_bytes_boundary(over):
    limits = RULESET["runtime"]["byteLimits"]
    turn_bytes = int(limits["maxTurnBytes"])
    frame_bytes = int(limits["maxMessageBytes"])
    # End the Turn with a within-limit frame even when the cumulative limit is exceeded.
    full_frames, remainder = divmod(turn_bytes - frame_bytes // 2, frame_bytes)
    sizes = [frame_bytes] * full_frames + [remainder, frame_bytes // 2 + int(over)]
    case = exhausted_turn(len(sizes) - 1)
    case["inputPadding"] = [
        size - len(canonical(dec(entry["message"])))
        for entry, size in zip(case["agentInputs"], sizes, strict=True)
    ]
    assert min(case["inputPadding"]) >= 0
    runtime_boundary(case, "maxTurnBytes", "BYTE_LIMIT" if over else None,
                     padding=case["inputPadding"][-1], detail="TURN_BYTES" if over else None)
    return case


def npc_result(*fills):
    asks = [ask for _, ask in fills]
    return dict(filledQty=sum(qty for qty, _ in fills), lowestAskMgc=min(asks, default=None),
                highestAskMgc=max(asks, default=None))


def offer(qty, ask):
    return dict(type="offer_goods", qty=qty, askMgc=ask)


def reservation_overlap():
    before = state(5)
    before["seats"][0]["inventory"]["GOODS"] = 3
    ask = DEMAND_CAP
    case = vector(before, {0: [offer(2, ask), offer(2, ask), offer(1, ask)]})
    case["expectedRejectionCodes"] = ["INSUFFICIENT_GOODS"]
    actions(case, event("OFFER_RESERVED", seat=0, intentIndex=0, qty=2), accepted(0, 0),
            event("ACTION_REJECTED", seat=0, intentIndex=1, code="INSUFFICIENT_GOODS"),
            event("OFFER_RESERVED", seat=0, intentIndex=2, qty=1), accepted(0, 2),
            event("GOODS_FILLED", seat=0, intentIndex=0, qty=2, paidMgc=2 * ask),
            event("GOODS_FILLED", seat=0, intentIndex=2, qty=1, paidMgc=ask))
    case["expected"]["absentEvents"].extend([
        event("OFFER_RESERVED", seat=0, intentIndex=1),
        event("GOODS_FILLED", seat=0, intentIndex=1),
        event("RESERVATION_RELEASED", seat=0),
    ])
    expect(case, ["state", "seats", 0, "inventory", "GOODS"], 0)
    expect(case, cash_path("SEAT:0"), START_CASH + 3 * ask - 3 * ACTION_FEE)
    expect(case, cash_path("NPC"), DEFAULT_TREASURY - 3 * ask)
    expect(case, cash_path("FEE"), 3 * ACTION_FEE)
    expect(case, ["state", "previousNpcResult"], npc_result((3, ask)))
    return case


def reservation_above_cap():
    before = state(5)
    before["seats"][0]["inventory"]["GOODS"] = 2
    ask = DEMAND_CAP + int(RULESET["npc"]["offers"]["askTickMgc"])
    case = vector(before, {0: [offer(2, ask)]})
    holding = 2 * HOLDING["GOODS"]
    actions(case, event("OFFER_RESERVED", seat=0, intentIndex=0, qty=2), accepted(0, 0),
            event("RESERVATION_RELEASED", seat=0, intentIndex=0, qty=2),
            transfer("SEAT:0", "FEE", holding, reason="MANDATORY_CHARGES"))
    case["expected"]["absentEvents"].append(event("GOODS_FILLED", seat=0))
    expect(case, cash_path("SEAT:0"), START_CASH - ACTION_FEE - holding)
    expect(case, cash_path("FEE"), ACTION_FEE + holding)
    return case


def reservation_treasury():
    before = state(58)
    ask = DEMAND_CAP
    shift_cash(before, "NPC", "SEAT:4", DEFAULT_TREASURY - (2 * ask - 1))
    before["seats"][0]["inventory"]["GOODS"] = 3
    case = vector(before, {0: [offer(3, ask)]})
    holding = 2 * HOLDING["GOODS"]
    actions(case, event("OFFER_RESERVED", seat=0, intentIndex=0, qty=3), accepted(0, 0),
            event("GOODS_FILLED", seat=0, intentIndex=0, qty=1, paidMgc=ask),
            event("RESERVATION_RELEASED", seat=0, intentIndex=0, qty=2),
            transfer("SEAT:0", "FEE", holding, reason="MANDATORY_CHARGES"))
    expect(case, ["state", "seats", 0, "inventory", "GOODS"], 2)
    expect(case, cash_path("SEAT:0"), START_CASH + ask - ACTION_FEE - holding)
    expect(case, cash_path("NPC"), ask - 1)
    expect(case, cash_path("FEE"), ACTION_FEE + holding)
    expect(case, ["state", "previousNpcResult"], npc_result((1, ask)))
    return case


def keccak256(data):
    return keccak.new(digest_bits=256, data=data).digest()


def rng_draw(seed, stream, turn, n):
    limit = (1 << 256) - (1 << 256) % n
    for index in count():
        abi = keccak256(RNG_DOMAIN) + seed + b"".join(
            value.to_bytes(32, "big") for value in (stream, turn, index)
        )
        digest = keccak256(abi)
        word = int.from_bytes(digest, "big")
        if word < limit:
            return dict(streamId=stream, drawIndex=index, bound=n, value=word % n,
                        abiHex=abi.hex(), digestHex=digest.hex())


def shock_cases():
    shared = json.loads((ROOT / "fixtures/golden/domains.json").read_text(encoding="utf-8"))
    published = next(vector for vector in shared["keccak"] if vector["name"] == "RNG")
    assert keccak256(RNG_DOMAIN).hex() == published["domainHex"]
    assert keccak256(bytes.fromhex(published["abiHex"])).hex() == published["digestHex"]
    shock = RULESET["shock"]
    minimum = int(shock["minDrainReserveQty"])
    maximum = int(RULESET["amm"]["pools"]["RAW"]["maxReserveQty"])
    min_pct = int(shock["minMagnitudePct"])
    max_pct = int(shock["maxMagnitudePct"])
    turn = 6
    seeds = {}
    for candidate in count():
        seed = candidate.to_bytes(32, "big")
        occurrence = rng_draw(seed, 4, turn, 100)
        if occurrence["value"] < int(shock["occurrencePct"]):
            direction = rng_draw(seed, 5, turn, 2)
            magnitude = rng_draw(seed, 6, turn, max_pct - min_pct + 1)
            seeds.setdefault(direction["value"], (seed, [occurrence, direction, magnitude]))
        if len(seeds) == 2:
            break
    cases = {}
    for name, bit, reserve in (
        ("drain-clamped", 0, minimum + 7),
        ("inject-clamped", 1, maximum - 7),
        ("drain-at-floor", 0, minimum),
        ("inject-at-ceiling", 1, maximum),
        ("drain-below-floor", 0, 1981),
        ("drain-at-amm-minimum", 0, int(RULESET["amm"]["pools"]["RAW"]["minReserveQty"])),
        ("inject-above-ceiling", 1, maximum + 1),
        ("drain-unclamped", 0, POOL_UNITS["RAW"] + 7),
        ("inject-unclamped", 1, POOL_UNITS["RAW"] + 7),
    ):
        seed, draws = seeds[bit]
        before = state(turn - 1)
        before["poolUnits"]["RAW"] = reserve
        case = vector(before)
        del case["scenarioContext"]["rawShock"]
        case["scenarioContext"]["scenarioSeed"] = seed.hex()
        case["shockDraws"] = draws
        percent = min_pct + draws[2]["value"]
        requested, remainder = divmod(reserve * percent, 100)
        available = max(0, maximum - reserve if bit else reserve - minimum)
        realized = min(requested, available)
        updated = reserve + realized if bit else reserve - realized
        direction = ("DRAIN", "INJECT")[bit]
        if name.endswith("-clamped"):
            assert remainder > 0 and requested > available == realized
        if name.endswith("-unclamped"):
            assert remainder > 0 and available > requested == realized
        case["expected"]["shock"] = dict(
            schemaVersion=VERSION, type="SHOCK_APPLIED", turn=turn,
            sequence=case["lastEventSequence"] + 1,
            payload=dict(direction=direction, requestedQty=requested, realizedQty=realized,
                         previousReserveQty=reserve, newReserveQty=updated),
        )
        actions(case, event("SHOCK_APPLIED"), event("REGIME_UPDATED"), event("DEMAND_DRAWN"),
                event("OBSERVATION_ISSUED", seat=0))
        expect(case, ["state", "pools", "RAW", "reserveQty"], updated)
        expect(case, ["state", "shockNotices"], [dict(direction=direction.lower(), realizedQty=realized)])
        cases[f"shock-{name}"] = case
    return cases


def produce(qty):
    return dict(type="produce", role="Producer", qty=qty)


def add_producer(snapshot, seat):
    snapshot["seats"][seat]["facilities"] = [facility("Producer", snapshot["turn"] - 1)]
    shift_cash(snapshot, f"SEAT:{seat}", "FACILITY", FACILITY_COST)


def follow_turn(prior, state_fixture, intents):
    """Use the preceding worked RECORD state as the next Turn's input."""
    after = prior["expected"]["state"]
    state_fixture["turn"] = int(after["turn"])
    for seed, seat in zip(state_fixture["seats"], after["seats"], strict=True):
        seed["status"] = seat["status"]
    next_case = vector(state_fixture, intents, priority=int(after["priorityBaseSeat"]))
    next_case["prevState"] = copy.deepcopy(after)
    message_offset = int(prior["agentInputs"][-1]["message"]["id"])
    for entry in next_case["agentInputs"]:
        entry["message"]["id"] += message_offset
    return next_case


def producer_expectations(case, seat, starts, completions=(), *, rejected=0):
    """Record worked production deltas for one Seat, with explicit job IDs and quantities."""
    prior = case["prevState"]["seats"][seat]
    turn = int(case["prevState"]["turn"]) + 1
    fee_per_unit = int(PRODUCER["feePerUnitMgc"])
    duration = int(PRODUCER["durationTurns"])
    started_qty = sum(qty for _, _, qty in starts)
    jobs = [
        dict(id=job_id, owner=seat, role="Producer", quantity=qty, inputsConsumed=dict(RAW=0, PART=0),
             gcSpentMgc=qty * fee_per_unit, startTurn=turn, completionTurn=turn + duration)
        for _, job_id, qty in starts
    ]
    completed = [job for job in prior["jobs"] if int(job["id"]) in completions]
    raw_inventory = int(prior["inventory"]["RAW"]) + sum(int(job["quantity"]) for job in completed)
    fees = ACTION_FEE * (len(starts) + rejected) + UPKEEP + HOLDING["RAW"] * raw_inventory
    recipe = started_qty * fee_per_unit
    expect(case, ["state", "seats", seat, "jobs"], jobs)
    expect(case, ["state", "seats", seat, "inventory", "RAW"], raw_inventory)
    expect(case, ["state", "seats", seat, "turnCounters", "capacityUsed", "Producer"], started_qty)
    expect(case, cash_path(f"SEAT:{seat}"), int(prior["cashMgc"]) - fees - recipe)
    return [event("JOB_STARTED", seat=seat, intentIndex=index, job=job)
            for (index, _, _), job in zip(starts, jobs, strict=True)], fees, recipe


def production_sinks(case, *worked):
    for account, index in (("FEE", 1), ("RECIPE", 2)):
        expect(case, cash_path(account), int(case["prevState"]["sinks"][account])
               + sum(result[index] for result in worked))


def job_cases():
    before = state(5)
    for seat in (0, 5):
        add_producer(before, seat)
    capacity = int(PRODUCER["capacityPerTurn"])
    allocation = vector(before, {0: [produce(3), produce(4)],
                                 5: [produce(1), produce(capacity), produce(2)]}, priority=5)
    seat5 = producer_expectations(allocation, 5, [(0, 1, 1), (2, 2, 2)], rejected=1)
    seat0 = producer_expectations(allocation, 0, [(0, 3, 3), (1, 4, 4)])
    production_sinks(allocation, seat5, seat0)
    expect(allocation, ["state", "nextJobId"], 5)
    allocation["expected"].update(jobEvents=seat5[0] + seat0[0], successor="job-id-completion")
    allocation["expectedRejectionCodes"] = ["CAPACITY"]
    actions(allocation, seat5[0][0], accepted(5, 0),
            event("ACTION_REJECTED", seat=5, intentIndex=1, code="CAPACITY"),
            seat5[0][1], accepted(5, 2), seat0[0][0], accepted(0, 0), seat0[0][1], accepted(0, 1))
    finish(allocation)

    completion = follow_turn(allocation, before, {0: [produce(1)]})
    completes = [
        event("JOB_COMPLETED", job=job)
        for seat in (0, 5) for job in completion["prevState"]["seats"][seat]["jobs"]
    ]
    seat0 = producer_expectations(completion, 0, [(0, 5, 1)], completions=(3, 4))
    seat5 = producer_expectations(completion, 5, [], completions=(1, 2))
    production_sinks(completion, seat0, seat5)
    expect(completion, ["state", "nextJobId"], 6)
    completion["expected"]["jobEvents"] = completes + seat0[0]
    actions(completion, *completes, event("REGIME_UPDATED"), event("OBSERVATION_ISSUED", seat=0), seat0[0][0], accepted(0, 0))

    before = state(5)
    add_producer(before, 1)
    recipe = RULESET["production"]["Manufacturer"]
    minimum_cash = int(recipe["upkeepMgc"]) - 1
    recipe_cost = int(recipe["feePerUnitMgc"])
    facility_cost = int(recipe["facilityCostMgc"])
    before["nextJobId"] = 2
    before["seats"][0].update(status="INACTIVE", facilities=[facility("Manufacturer", 3)], jobs=[
        job("Manufacturer", 1, 5, 5 + int(recipe["durationTurns"]),
            dict(RAW=int(recipe["inputsPerUnit"]["RAW"])), recipe_cost),
    ])
    shift_cash(before, "SEAT:0", "FACILITY", facility_cost)
    shift_cash(before, "SEAT:0", "RECIPE", recipe_cost)
    shift_cash(before, "SEAT:0", "FEE", START_CASH - minimum_cash - facility_cost - recipe_cost)
    bankruptcy = vector(before)
    seat1 = producer_expectations(bankruptcy, 1, [])
    production_sinks(bankruptcy, seat1)
    expect(bankruptcy, ["state", "seats", 0, "status"], "BANKRUPT")
    expect(bankruptcy, ["state", "seats", 0, "activeFacilities", "Manufacturer"], 0)
    expect(bankruptcy, ["state", "seats", 0, "jobs"], [])
    expect(bankruptcy, ["state", "nextJobId"], 2)
    expect(bankruptcy, cash_path("SEAT:0"), 0)
    expect(bankruptcy, cash_path("SEIZURE"), minimum_cash)
    bankruptcy["expected"].update(jobEvents=[], successor="job-id-after-bankruptcy")
    bankruptcy["expected"]["requiredEvents"] = [
        event("RESOURCE_DESTROYED", seat=0, resource="PART", qty=1, reason="BANKRUPTCY_WORK_IN_PROGRESS"),
    ]
    actions(bankruptcy, event("BANKRUPTCY", seat=0, seizedMgc=minimum_cash))
    finish(bankruptcy)

    after_bankruptcy = follow_turn(bankruptcy, before, {1: [produce(1)]})
    seat1 = producer_expectations(after_bankruptcy, 1, [(0, 2, 1)])
    production_sinks(after_bankruptcy, seat1)
    expect(after_bankruptcy, ["state", "nextJobId"], 3)
    after_bankruptcy["expected"]["jobEvents"] = seat1[0]

    before = with_one_active_seat(5)
    add_producer(before, 0)
    before["nextJobId"] = UINT64_MAX - 1
    at_max = vector(before, {0: [produce(1)]})
    seat0 = producer_expectations(at_max, 0, [(0, UINT64_MAX - 1, 1)])
    production_sinks(at_max, seat0)
    expect(at_max, ["state", "nextJobId"], UINT64_MAX)
    at_max["expected"].update(jobEvents=seat0[0], successor="job-id-overflow")
    finish(at_max)

    # SPEC-GAP: No Action code describes a counter overflow. Fail the step atomically.
    overflow = follow_turn(at_max, before, {0: [produce(1)]})
    overflow["expected"] = dict(errorCode="ARITHMETIC_OVERFLOW")
    return {
        "job-id-allocation": allocation, "job-id-completion": finish(completion),
        "job-id-bankruptcy": bankruptcy, "job-id-after-bankruptcy": finish(after_bankruptcy),
        "job-id-at-max": at_max, "job-id-overflow": finish(overflow),
    }


def canonical(value):
    # Fixture keys and values use ASCII and every wire integer is a string.
    return json.dumps(value, separators=(",", ":"), sort_keys=True)


def finish(case):
    """Assemble the full expected state from explicit worked deltas and transcript counts."""
    before = case["prevState"]
    context = case["scenarioContext"]
    inputs = case["agentInputs"]
    padding = case.get("inputPadding", [0] * len(inputs))
    payload_sizes = [len(canonical(dec(entry["message"]))) + extra
                     for entry, extra in zip(inputs, padding, strict=True)]
    case["agentInputPayloadBytes"] = payload_sizes
    if "errorCode" in case["expected"]:
        return case
    after = copy.deepcopy(before)
    after.update(turn=int(before["turn"]) + 1, phase="RECORD", regime=context["regime"],
                 demand=dict(qty=context["demandQty"], capMgc=context["demandCapMgc"]),
                 previousNpcResult=npc_result(), reservations=[], shockNotices=[])
    expected = case["expected"]
    rejected = {int(entry["inputIndex"]) for check in expected["values"]
                if check["path"][0] == "toolAccounting"
                for entry in check["value"]["collectionRejections"]}
    for seat_id, seat in enumerate(after["seats"]):
        indices = [i for i, entry in enumerate(inputs) if entry["seatId"] == seat_id]
        messages = [inputs[i]["message"] for i in indices]
        # SPEC-GAP: Count budget-rejected requests in transport counters only. Economic
        # and info counters represent successfully collected requests in these vectors.
        collected = [inputs[i]["message"] for i in indices if i not in rejected]
        economic = sum(msg["type"] == "INTENT" for msg in collected)
        info = sum(msg["type"] == "INFO_REQUEST" for msg in collected)
        size = sum(payload_sizes[i] for i in indices)
        for role, pending in seat["pendingFacilities"].items():
            seat["activeFacilities"][role] = int(seat["activeFacilities"][role]) + int(pending)
            seat["pendingFacilities"][role] = 0
        seat["turnCounters"].update(capacityUsed=dict.fromkeys(seat["activeFacilities"], 0),
                                    economicIntents=economic, infoRequests=info,
                                    agentMessages=len(messages), agentBytes=size)
        seat["matchAgentBytes"] = int(seat["matchAgentBytes"]) + size
        seat["attemptsUsed"] = int(seat["attemptsUsed"]) + economic + info
        seat.update(pendingIntents=[], waitReceived=any(msg["type"] == "WAIT" for msg in messages))

    for check in expected["values"]:
        section, *path = check["path"]
        if section != "state":
            continue
        node = after
        for key in path[:-1]:
            node = node[key]
        node[path[-1]] = check["value"]
    # Supply and all account balances are checked independently of event counts.
    cash = sum(int(seat["cashMgc"]) for seat in after["seats"])
    pool_cash = sum(int(pool["reserveMgc"]) for pool in after["pools"].values())
    sinks = sum(int(value) for value in after["sinks"].values())
    assert cash + pool_cash + sinks + int(after["npcTreasuryMgc"]) == int(after["expectedSupplyMgc"])

    ruleset = case.get("rulesetOverride", RULESET)
    if after["turn"] == int(ruleset["match"]["turns"]):
        starting_cash = int(ruleset["match"]["startingCashMgc"])
        marks = []
        for seat_id, seat in enumerate(after["seats"]):
            cash = int(seat["cashMgc"])
            salvage = sum(int(qty) * SALVAGE[role] for role, qty in seat["inventory"].items())
            marks.append(dict(seat=seat_id, cashMgc=cash, salvageMgc=salvage,
                              finalMarkMgc=cash + salvage, profitMgc=cash + salvage - starting_cash))
        expect(case, ["events", -1, "payload", "finalMarks"], marks)

    expected["state"] = json.loads(canonical(dec(after)))
    expected["canonicalState"] = canonical(expected["state"])
    expected["stateDigest"] = hashlib.sha256(
        STATE_DOMAIN + b"\x00" + expected["canonicalState"].encode("utf-8")
    ).hexdigest()
    return case


def quiet_turn(case):
    actions(case, event("REGIME_UPDATED", regime="LOW"), event("DEMAND_DRAWN", qty=DEMAND_QTY, capMgc=DEMAND_CAP),
            *(event("OBSERVATION_ISSUED", seat=seat) for seat in range(SEAT_COUNT)))
    case["expected"]["requiredEvents"] = [event("WAIT_RECEIVED", seat=seat) for seat in range(SEAT_COUNT)]
    actions(case, event("TURN_STATE_DIGEST", turn=case["prevState"]["turn"] + 1))
    return finish(case)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="verify cases.json without writing it")
    args = parser.parse_args()

    cases = {"gc-conservation": conservation(), "amm-swap": amm(), "production-completion": production(),
             "bankruptcy": charges(True), "mandatory-charges": charges(False), "tool-budget": budget(),
             "cyclic-priority": priority(), "final-salvage": salvage(), "multi-seat-charges": multi_seat_charges(),
             "reservation-overlap": reservation_overlap(), "reservation-above-cap": reservation_above_cap(),
             "reservation-treasury": reservation_treasury()}
    for name, boundary in (("message-count", message_count_boundary), ("message-bytes", message_bytes_boundary),
                           ("turn-bytes", turn_bytes_boundary), ("match-bytes", match_bytes_boundary)):
        cases[f"{name}-at-limit"] = boundary(False)
        cases[f"{name}-over-limit"] = boundary(True)
    # The end cursor follows WAIT, so use an asynchronous failure there.
    for cursor, reason in enumerate(("CRASH", "TIMEOUT", "MESSAGE_LIMIT", "MALFORMED", "CRASH")):
        cases[f"failure-at-cursor-{cursor}"] = failure_at(cursor, reason)
    for case in cases.values():
        finish(case)
    cases.update({name: finish(case) for name, case in shock_cases().items()})
    cases.update(job_cases())

    replay = quiet_turn(vector(state(0)))
    replay["expected"]["replay"] = True
    successor = vector(state(1))
    successor["prevState"] = copy.deepcopy(replay["expected"]["state"])
    # MATCH_START, then regime, demand, one observation and wait per Seat, and digest.
    successor["lastEventSequence"] = 1 + 2 + 2 * SEAT_COUNT + 1
    actions(successor, event("REGIME_UPDATED", sequence=successor["lastEventSequence"] + 1))
    # Use the contiguous sequence assertion for the successor's remaining events.
    for entry in successor["agentInputs"]:
        entry["message"]["id"] += SEAT_COUNT
    finish(successor)
    cases.update({"deterministic-replay": replay, "replay-successor": successor})

    calibration_ruleset = copy.deepcopy(RULESET)
    calibration_ruleset["genesis"]["npcTreasuryMgc"] = str(CAL_TREASURY)
    cases["gc-conservation"]["rulesetOverride"] = calibration_ruleset

    starting_cash = 12_500_000
    idle_ruleset = copy.deepcopy(RULESET)
    idle_ruleset["match"]["startingCashMgc"] = str(starting_cash)
    idle = vector(state(LAST_TURN - 1, starting_cash=starting_cash))
    idle["rulesetOverride"] = idle_ruleset
    cases["final-calibrated-idle"] = quiet_turn(idle)

    data = dict(schemaVersion=VERSION, rulesetVersion=VERSION, ruleset=RULESET, cases=cases)
    output = Path(__file__).with_name("cases.json")
    rendered = json.dumps(dec(data), indent=2) + "\n"
    if args.check:
        if not output.is_file() or output.read_text(encoding="utf-8") != rendered:
            raise SystemExit("cases.json differs from generated fixtures")
        print(f"Verified {len(cases)} engine fixtures")
    else:
        output.write_text(rendered, encoding="utf-8")


if __name__ == "__main__":
    main()
