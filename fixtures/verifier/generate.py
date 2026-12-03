"""Build the synthetic Exhibition evidence corpus for schema Revision 3."""

import argparse
import base64
import gzip
import hashlib
import json
import struct
from copy import deepcopy
from functools import lru_cache
from pathlib import Path


TIERS = ("Constrained", "Standard", "Expanded")
FIXTURE_SOURCE = Path(__file__).resolve().parents[2] / "tests/schema/fixtures/valid"


# The only Keccak inputs here are ASCII domains or Solidity ABI bytes (§§1–2, 14).
MASK64 = (1 << 64) - 1
ROUND = (
    0x0000000000000001, 0x0000000000008082, 0x800000000000808A, 0x8000000080008000,
    0x000000000000808B, 0x0000000080000001, 0x8000000080008081, 0x8000000000008009,
    0x000000000000008A, 0x0000000000000088, 0x0000000080008009, 0x000000008000000A,
    0x000000008000808B, 0x800000000000008B, 0x8000000000008089, 0x8000000000008003,
    0x8000000000008002, 0x8000000000000080, 0x000000000000800A, 0x800000008000000A,
    0x8000000080008081, 0x8000000000008080, 0x0000000080000001, 0x8000000080008008,
)
ROTATION = (0, 1, 62, 28, 27, 36, 44, 6, 55, 20, 3, 10, 43, 25, 39, 41, 45, 15, 21, 8, 18, 2, 61, 56, 14)


def rot(value, bits):
    return ((value << bits) | (value >> (64 - bits))) & MASK64


def keccak(data):
    rate = 136
    padded = bytearray(data)
    padded.append(1)
    padded.extend(bytes((-len(padded)) % rate))
    padded[-1] |= 128
    lanes = [0] * 25
    for offset in range(0, len(padded), rate):
        for i, word in enumerate(struct.unpack_from("<17Q", padded, offset)):
            lanes[i] ^= word
        for constant in ROUND:
            columns = [lanes[x] ^ lanes[x+5] ^ lanes[x+10] ^ lanes[x+15] ^ lanes[x+20] for x in range(5)]
            delta = [columns[(x-1) % 5] ^ rot(columns[(x+1) % 5], 1) for x in range(5)]
            rotated = [0] * 25
            for i, lane in enumerate(lanes):
                x, y = i % 5, i // 5
                rotated[y + 5 * ((2*x + 3*y) % 5)] = rot(lane ^ delta[x], ROTATION[i])
            for row in range(0, 25, 5):
                for x in range(5):
                    lanes[row+x] = rotated[row+x] ^ (~rotated[row+(x+1) % 5] & rotated[row+(x+2) % 5])
            lanes[0] ^= constant
    return struct.pack("<4Q", *lanes[:4])


def canonical(value):
    # Corpus keys and strings are ASCII and all authoritative integers are strings.
    return json.dumps(value, sort_keys=True, separators=(",", ":")).encode("ascii")


def tag(name):
    return f"AGENTCAPITAL_{name}_V1".encode("ascii")


def sha(domain, data):
    return hashlib.sha256(tag(domain) + b"\0" + data).hexdigest()


def word(value):
    return value.to_bytes(32, "big") if isinstance(value, int) else value


def abi_hash(name, *words):
    return keccak(keccak(tag(name)) + b"".join(map(word, words)))


def array_hash(name, rows):
    # ABI (bytes32 domain, uint64 seasonId, static-tuple[] entries).
    return abi_hash(name, 1, 96, len(rows), *(value for row in rows for value in row)).hex()


def version(**fields):
    return dict(schemaVersion="0.8", **fields)


def numbers(value):
    if type(value) is int:
        return str(value)
    if isinstance(value, dict):
        return {key: numbers(field) for key, field in value.items()}
    if isinstance(value, list):
        return [numbers(field) for field in value]
    return value


@lru_cache(maxsize=None)
def draw(seed, stream, turn, lo, hi):
    n = hi - lo + 1
    uniform_limit = (1 << 256) - (1 << 256) % n
    index = 0
    while True:
        value = int.from_bytes(abi_hash("RNG", seed, stream, turn, index), "big")
        if value < uniform_limit:
            return lo + value % n
        index += 1


def exogenous(seed, ruleset):
    # RULESET.md §§6, 14. Use the specified independent streams for every Turn.
    regime = None
    regimes = ("LOW", "NORMAL", "HIGH")
    npc = ruleset["npc"]
    shock_rules = {key: int(value) for key, value in ruleset["shock"].items()}
    assert shock_rules["drainPct"] == 50
    for turn in range(1, int(ruleset["match"]["turns"]) + 1):
        shock = None
        if draw(seed, 4, turn, 0, 99) < shock_rules["occurrencePct"]:
            injection = draw(seed, 5, turn, 0, 1)
            shock = (injection, draw(seed, 6, turn, shock_rules["minMagnitudePct"], shock_rules["maxMagnitudePct"]))
        weights = npc["initialRegimeWeights"] if regime is None else npc["transitionWeights"][regime]
        low, normal = int(weights["LOW"]), int(weights["NORMAL"])
        roll = draw(seed, 0 if regime is None else 1, turn, 0, 99)
        regime = regimes[int(roll >= low) + int(roll >= low + normal)]
        demand = npc["demand"][regime]
        qty = draw(seed, 2, turn, int(demand["minQty"]), int(demand["maxQty"]))
        cap_gc = draw(seed, 3, turn, int(demand["minCapMgc"]) // 1000, int(demand["maxCapMgc"]) // 1000)
        yield shock, regime, qty, 1000 * cap_gc


ROLE_OUTPUT = dict(Producer="RAW", Manufacturer="PART", Trader="GOODS")


def integrated_intents(turn, seat, fault):
    if seat > 1:
        return []
    if turn == 1:
        return [dict(type="build", role=role) for role in ROLE_OUTPUT]
    production = {2: ("Producer", 12), 3: ("Manufacturer", 6), 5: ("Trader", 3)}
    if turn in production:
        role, qty = production[turn]
        return [dict(type="produce", role=role, qty=qty)]
    if turn == 8:
        offer = dict(type="offer_goods", qty=3, askMgc=20_000)
        return [offer, dict(offer, qty=1)] if seat == 0 else [offer]
    if (turn, seat) == (9, 1) or ((turn, seat) == (60, 0) and fault == "tool-budget-violation"):
        return [dict(type="offer_goods", qty=1, askMgc=20_000)]
    return []


def build_trace(stage, tier, match_index, seats, seed, ruleset, ruleset_hash, runtime_hash,
                *, buy=False, produce=False, wrong_fee_payer=False, omit_pool_fee=False,
                extra_output=False, false_bankruptcy=False, rejection_then_jobs=False,
                consume_rejected_id=False, flip_first_shock=False, below_floor_buy=False,
                integrated=False, fault=None):
    starting_cash = int(ruleset["match"]["startingCashMgc"])
    raw_pool, part_pool = (ruleset["genesis"]["pools"][pool] for pool in ("RAW", "PART"))
    accounts = {f"SEAT:{seat}": starting_cash for seat in range(6)}
    accounts.update(NPC=int(ruleset["genesis"]["npcTreasuryMgc"]),
                    RAW_POOL=int(raw_pool["reserveMgc"]), PART_POOL=int(part_pool["reserveMgc"]),
                    FEE=0, FACILITY=0, RECIPE=0, SEIZURE=0)
    pool_units = dict(RAW=int(raw_pool["reserveQty"]), PART=int(part_pool["reserveQty"]))
    recipes = ruleset["production"]
    attempt_budget = int(ruleset["attemptBudgets"][TIERS[tier]])
    action_fee = int(ruleset["actionFeeMgc"])
    zero_roles = dict(Producer=0, Manufacturer=0, Trader=0)
    agents = [dict(status="ACTIVE", cashMgc=starting_cash, inventory=dict(RAW=0, PART=0, GOODS=0),
                   activeFacilities=zero_roles.copy(), pendingFacilities=zero_roles.copy(), jobs=[], attemptsUsed=0,
                   protocolViolations=0, matchAgentBytes=0, pendingIntents=[], waitReceived=False,
                   turnCounters=dict(capacityUsed=zero_roles.copy(), economicIntents=0, infoRequests=0,
                                     agentMessages=0, agentBytes=0)) for _ in range(6)]
    state = version(turn=0, phase="GENESIS", tierId=tier, priorityBaseSeat=0,
                    expectedSupplyMgc=sum(accounts.values()), regime=None, demand=None,
                    shockNotices=[], reservations=[], previousNpcResult=None, seats=agents, nextJobId=1)

    def reserves(role):
        return dict(reserveQty=pool_units[role], reserveMgc=accounts[f"{role}_POOL"])

    def state_digest():
        state.update(npcTreasuryMgc=accounts["NPC"], pools={role: reserves(role) for role in pool_units},
                     sinks={name: accounts[name] for name in ("FEE", "FACILITY", "RECIPE", "SEIZURE")})
        for i, agent in enumerate(agents):
            agent["cashMgc"] = accounts[f"SEAT:{i}"]
        return sha("STATE", canonical(numbers(state)))

    def account_ref(name):
        if name.startswith("SEAT:"):
            return dict(kind="AGENT", seat=name.split(":")[1])
        if name.endswith("_POOL"):
            return dict(kind="POOL", pool=name.split("_")[0])
        return dict(kind=name)

    scenario_seed = abi_hash("SCENARIO", seed, stage, 0)
    match_seed = abi_hash("MATCH", scenario_seed, tier, match_index)
    manifest_seats = []
    for seat_id, seat in enumerate(seats):
        agent_seed = abi_hash("AGENT_SEED", match_seed, seat_id)
        entrant = dict(kind=seat["kind"], artifactSha256=seat["artifactSha256"], seatId=seat_id,
                       agentSeed=agent_seed.hex())
        if seat["kind"] == 0:
            entrant.update(participantId=seat["participantId"], slot=seat["slot"], submissionSeq=seat["submissionSeq"])
        else:
            entrant.update(participantId=0, slot=0, baselineId=seat["baselineId"])
            entrant["baselineSeed"] = abi_hash("BASELINE_SEED", scenario_seed, tier, seat_id,
                                              bytes.fromhex(seat["artifactSha256"])).hex()
        manifest_seats.append(entrant)
    manifest = numbers(version(seasonId=1, stage=stage, scenarioIndex=0, tierId=tier, matchIndex=match_index,
                               attempt=1, priorityBaseSeat=0, seats=manifest_seats, scenarioSeed=scenario_seed.hex(),
                               matchSeed=match_seed.hex(), rulesetSha256=ruleset_hash,
                               runtimeConfigurationSha256=runtime_hash,
                               genesisStateSha256=state_digest()))
    events = [version(type="MATCH_START", sequence=1, turn=1,
                      payload=dict(genesisStateSha256=manifest["genesisStateSha256"]))]
    transcript, observations, frames = [], [], []
    message_ids = [0] * 6

    def emit(kind, **fields):
        events.append(version(type=kind, sequence=len(events) + 1, turn=state["turn"], payload=fields))

    def transfer(source, target, amount, reason):
        accounts[source] -= amount
        accounts[target] += amount
        assert accounts[source] >= 0 and sum(accounts.values()) == state["expectedSupplyMgc"]
        emit("LEDGER_TRANSFER", **{"from": account_ref(source), "to": account_ref(target)},
             amountMgc=amount, reason=reason)

    def record_input(seat, kind, **fields):
        message_ids[seat] += 1
        message = numbers(version(type=kind, id=message_ids[seat], turn=state["turn"], **fields))
        raw = canonical(message)
        agent = agents[seat]

        def counters():
            return dict(turnMessages=agent["turnCounters"]["agentMessages"],
                        turnBytes=agent["turnCounters"]["agentBytes"], matchBytes=agent["matchAgentBytes"])

        before = counters()
        agent["matchAgentBytes"] += len(raw)
        agent["turnCounters"]["agentBytes"] += len(raw)
        agent["turnCounters"]["agentMessages"] += 1
        frames.append(dict(turn=state["turn"], seatId=seat, beforeInput=len(transcript), rawPayloadHex=raw.hex(),
                           countersBefore=before, countersAfter=counters(), failure=None))
        transcript.append(dict(seatId=seat, message=message))

    seat_zero = agents[0]
    for turn, (shock, regime, qty, cap) in enumerate(exogenous(scenario_seed, ruleset), 1):
        state["turn"] = turn
        for seat, agent in enumerate(agents):
            for role, count in agent["pendingFacilities"].items():
                for _ in range(count):
                    agent["activeFacilities"][role] += 1
                    emit("FACILITY_ACTIVATED", seat=seat, role=role)
                agent["pendingFacilities"][role] = 0
        for agent in agents:
            for job in agent["jobs"][:]:
                if job["completionTurn"] == turn:
                    agent["jobs"].remove(job)
                    completed = dict(job, quantity=job["quantity"] + int(extra_output))
                    agent["inventory"][ROLE_OUTPUT[job["role"]]] += completed["quantity"]
                    emit("JOB_COMPLETED", job=completed)
        shock_notice = None
        if shock:
            injection, magnitude = shock
            if flip_first_shock:
                injection = 1 - injection
                flip_first_shock = False
            old = pool_units["RAW"]
            requested = old * magnitude // 100
            max_raw = int(ruleset["amm"]["pools"]["RAW"]["maxReserveQty"])
            min_drain = int(ruleset["shock"]["minDrainReserveQty"])
            if injection:
                new = old + min(requested, max(0, max_raw - old))
            else:
                new = old - min(requested, max(0, old - min_drain))
                if fault == "wrong-shock-drain-floor" and old < min_drain:
                    new = max(old - requested, min_drain)
            pool_units["RAW"] = new
            shock_notice = dict(direction="inject" if injection else "drain", realizedQty=abs(new - old))
            emit("SHOCK_APPLIED", direction=("DRAIN", "INJECT")[injection], realizedQty=abs(new - old),
                 requestedQty=requested, previousReserveQty=old, newReserveQty=new)
        emit("REGIME_UPDATED", regime=regime)
        emit("DEMAND_DRAWN", qty=qty, capMgc=cap)
        state.update(regime=regime, demand=dict(qty=qty, capMgc=cap),
                     shockNotices=[shock_notice] if shock else [])
        for seat, agent in enumerate(agents):
            agent["turnCounters"].update(agentMessages=0, agentBytes=0, economicIntents=0, capacityUsed=zero_roles.copy())
            agent["waitReceived"] = False
        for seat, agent in enumerate(agents):
            if agent["status"] != "ACTIVE":
                continue
            remaining_capacity = {role: count * int(ruleset["production"][role]["capacityPerTurn"])
                                  for role, count in agent["activeFacilities"].items()}
            observation = numbers(dict(cashMgc=accounts[f"SEAT:{seat}"], inventory=agent["inventory"],
                                       jobs=agent["jobs"], activeFacilities=agent["activeFacilities"],
                                       pendingFacilities=agent["pendingFacilities"], remainingCapacity=remaining_capacity,
                                       remainingAttempts=attempt_budget - agent["attemptsUsed"], turnCaps=ruleset["turnCaps"],
                                       pools={role: reserves(role) for role in pool_units},
                                       seatStatuses=[agent["status"] for agent in agents],
                                       shockNotices=state["shockNotices"], previousNpcResult=state["previousNpcResult"]))
            observations.append(dict(turn=turn, seatId=seat, observation=observation))
            emit("OBSERVATION_ISSUED", seat=seat, observationSha256=sha("OBSERVATION", canonical(observation)))

        intent = None
        if rejection_then_jobs:
            if turn in (1, 3, 4):
                intent = dict(type="produce", role="Producer", qty=1)
            elif turn == 2:
                intent = dict(type="build", role="Producer")
        elif (buy or below_floor_buy) and turn == 1:
            intent = dict(type="swap", pool="RAW", direction="buy",
                          amountIn=385_000 if below_floor_buy else 100_400, minOut=1)
        elif produce and turn == 1:
            intent = dict(type="build", role="Producer")
        elif produce and turn == 2:
            intent = dict(type="produce", role="Producer", qty=1)
        plans = [integrated_intents(turn, seat, fault) if integrated else
                 [intent] if seat == 0 and intent else [] for seat in range(6)]
        for seat, intents in enumerate(plans):
            agent = agents[seat]
            for index, intent in enumerate(intents):
                agent["attemptsUsed"] += 1
                agent["turnCounters"]["economicIntents"] += 1
                record_input(seat, "INTENT", intent=intent)
                remaining = attempt_budget - agent["attemptsUsed"]
                assert remaining >= 0 or fault == "tool-budget-violation"
                emit("INTENT_COLLECTED", seat=seat, intentIndex=index, intent=intent,
                     attemptsUsed=agent["attemptsUsed"], attemptsRemaining=max(0, remaining))

        for seat, agent in enumerate(agents):
            if agent["status"] == "ACTIVE":
                record_input(seat, "WAIT")
                agent["waitReceived"] = True
                emit("WAIT_RECEIVED", seat=seat)
        priority = [(turn - 1 + offset) % len(agents) for offset in range(len(agents))]
        for seat in priority:
            agent = agents[seat]
            account = f"SEAT:{seat}"
            inventory = agent["inventory"]
            for index, intent in enumerate(plans[seat]):
                transfer("SEAT:1" if wrong_fee_payer else account, "FEE", action_fee, "ACTION_FEE")
                action = dict(seat=seat, intentIndex=index)
                kind = intent["type"]
                if kind == "swap":
                    amount = intent["amountIn"]
                    cash, units = accounts["RAW_POOL"], pool_units["RAW"]
                    denominator = int(ruleset["amm"]["feeDenominator"])
                    multiplier = denominator if omit_pool_fee else int(ruleset["amm"]["feeMultiplier"])
                    output = (multiplier * amount * units) // (denominator * cash + multiplier * amount)
                    previous = reserves("RAW")
                    transfer(account, "RAW_POOL", amount, "SWAP")
                    pool_units["RAW"] -= output
                    inventory["RAW"] += output
                    emit("SWAP_EXECUTED", **action, pool="RAW", direction="buy", amountIn=amount,
                         amountOut=output, previousReserves=previous, newReserves=reserves("RAW"))
                elif kind == "offer_goods":
                    reserved = sum(offer["qty"] for offer in state["reservations"] if offer["seat"] == seat)
                    if inventory["GOODS"] - reserved < intent["qty"]:
                        emit("ACTION_REJECTED", **action, code="INSUFFICIENT_GOODS")
                        continue
                    offer = dict(action, qty=intent["qty"], askMgc=intent["askMgc"])
                    state["reservations"].append(offer)
                    emit("OFFER_RESERVED", **offer)
                else:
                    role = intent["role"]
                    recipe = recipes[role]
                    if kind == "build":
                        transfer(account, "FACILITY", int(recipe["facilityCostMgc"]), "FACILITY_COST")
                        agent["pendingFacilities"][role] += 1
                        emit("FACILITY_BUILT", **action, role=role)
                    elif not agent["activeFacilities"][role]:
                        if consume_rejected_id:
                            state["nextJobId"] += 1
                        emit("ACTION_REJECTED", **action, code="NO_FACILITY")
                        continue
                    else:
                        quantity = intent["qty"]
                        inputs = {key: quantity * int(value) for key, value in recipe["inputsPerUnit"].items()}
                        for resource, consumed in inputs.items():
                            assert inventory[resource] >= consumed
                            inventory[resource] -= consumed
                        fee = quantity * int(recipe["feePerUnitMgc"])
                        job = dict(id=state["nextJobId"], owner=seat, role=role, quantity=quantity,
                                   inputsConsumed=inputs, gcSpentMgc=fee, startTurn=turn,
                                   completionTurn=turn + int(recipe["durationTurns"]))
                        transfer(account, "RECIPE", fee, "RECIPE_FEE")
                        agent["turnCounters"]["capacityUsed"][role] += quantity
                        agent["jobs"].append(job)
                        state["nextJobId"] += 1
                        emit("JOB_STARTED", **action, job=job)
                emit("ACTION_ACCEPTED", **action)

        # Reservations were inserted in cyclic Seat and intent order. Stable sorting adds price priority.
        offers = state["reservations"]
        if fault == "wrong-clearing-priority":
            offers = sorted(offers, key=lambda offer: offer["seat"])
        remaining_demand, fills, releases = qty, [], []
        for offer in sorted(offers, key=lambda offer: offer["askMgc"]):
            seat, index, ask = offer["seat"], offer["intentIndex"], offer["askMgc"]
            filled = min(offer["qty"], remaining_demand, accounts["NPC"] // ask) if ask <= cap else 0
            if filled:
                paid = filled * ask
                transfer("NPC", f"SEAT:{seat}", paid, "GOODS_FILL")
                agents[seat]["inventory"]["GOODS"] -= filled
                remaining_demand -= filled
                emit("GOODS_FILLED", seat=seat, intentIndex=index, qty=filled, askMgc=ask, paidMgc=paid)
                fills.append(ask)
            if filled < offer["qty"]:
                releases.append(dict(seat=seat, intentIndex=index, qty=offer["qty"] - filled))
        for release in releases:
            emit("RESERVATION_RELEASED", **release)
        state["reservations"].clear()

        if false_bankruptcy and turn == 1:
            # Tamper: apply the full bankruptcy transition despite enough cash.
            cash = accounts["SEAT:0"]
            raw_units = seat_zero["inventory"]["RAW"]
            assert cash >= raw_units * int(ruleset["holdingMgc"]["RAW"]) and raw_units > 0
            transfer("SEAT:0", "SEIZURE", cash, "BANKRUPTCY_SEIZURE")
            emit("RESOURCE_DESTROYED", seat=0, qty=raw_units, resource="RAW", reason="BANKRUPTCY_INVENTORY")
            seat_zero["status"] = "BANKRUPT"
            seat_zero["inventory"]["RAW"] = 0
            emit("BANKRUPTCY", seat=0, seizedMgc=cash)
        for seat, agent in enumerate(agents):
            holding = sum(amount * int(ruleset["holdingMgc"][resource])
                          for resource, amount in agent["inventory"].items())
            upkeep = sum(count * int(recipes[role]["upkeepMgc"])
                         for role, count in agent["activeFacilities"].items())
            if agent["status"] != "BANKRUPT" and holding + upkeep:
                transfer(f"SEAT:{seat}", "FEE", holding + upkeep, "MANDATORY_CHARGES")
                emit("CHARGES_APPLIED", seat=seat, upkeepMgc=upkeep, holdingMgc=holding)
        state.update(phase="RECORD", previousNpcResult=dict(filledQty=qty - remaining_demand,
                     lowestAskMgc=min(fills, default=None), highestAskMgc=max(fills, default=None)))
        emit("TURN_STATE_DIGEST", stateSha256=state_digest())
    marks = []
    for seat in range(6):
        cash = accounts[f"SEAT:{seat}"]
        salvage = sum(int(ruleset["salvageMgc"][resource]) * amount
                      for resource, amount in agents[seat]["inventory"].items())
        principal = 10_000_000 if fault == "hardcoded-starting-capital" else starting_cash
        marks.append(dict(seat=seat, cashMgc=cash, salvageMgc=salvage, finalMarkMgc=cash + salvage,
                          profitMgc=cash + salvage - principal))
    emit("MATCH_END", finalMarks=marks)
    balances = dict(agents=[accounts[f"SEAT:{i}"] for i in range(6)], npcTreasuryMgc=accounts["NPC"],
                    rawPoolMgc=accounts["RAW_POOL"], partPoolMgc=accounts["PART_POOL"], **state["sinks"])
    match = dict(manifest=manifest, events=events, terminalBalances=balances, transcript=version(inputs=transcript),
                 observations=version(observations=observations), frames=version(frames=frames))
    return match, marks[0]["profitMgc"]


CARGO_LOCK = b"version = 4\n"


def archive(label):
    files = [(b"Cargo.lock", CARGO_LOCK), (b"artifact.txt", f"AgentCapital synthetic Artifact: {label}\n".encode("ascii"))]
    return b"ACAR1" + struct.pack(">I", len(files)) + b"".join(
        struct.pack(">H", len(path)) + path + struct.pack(">BQ", 0, len(content)) + content
        for path, content in files
    )


def executable_fixture(exit_status):
    """An inert fixture blob for binding tests, never launched by the suite."""
    base, code_offset = 0x400000, 120
    code = bytes.fromhex("b83c000000bf") + struct.pack("<I", exit_status) + bytes.fromhex("0f05")
    size = code_offset + len(code)
    header = struct.pack("<16sHHIQQQIHHHHHH", b"\x7fELF\x02\x01\x01", 2, 62, 1, base + code_offset,
                         64, 0, 0, 64, 56, 1, 0, 0, 0)
    segment = struct.pack("<IIQQQQQQ", 1, 5, 0, base, base, size, size, 4096)
    return header + segment + code


def check_hash_vectors():
    """Compare SHA-256 and ABI Keccak fixture helpers with codec-owned vectors."""
    path = Path(__file__).resolve().parents[1] / "golden" / "domains.json"
    vectors = json.loads(path.read_text(encoding="utf-8"))
    for vector in vectors["sha256Json"]:
        payload = bytes.fromhex(vector["canonicalHex"])
        assert canonical(json.loads(payload)) == payload, vector["name"]
        assert sha(vector["domain"], payload) == vector["digestHex"], vector["name"]
    for vector in vectors["sha256EventGenesis"]:
        assert sha("EVENT_GENESIS", bytes.fromhex(vector["matchManifestSha256"])) == vector["digestHex"]
    for vector in vectors["sha256Event"]:
        event = bytes.fromhex(vector["canonicalHex"])
        assert canonical(json.loads(event)) == event, vector["name"]
        previous = bytes.fromhex(vector["previousHash"])
        assert sha("EVENT", previous + event) == vector["digestHex"], vector["name"]
    for vector in vectors["sha256Artifact"]:
        assert hashlib.sha256(bytes.fromhex(vector["archive"]["hex"])).hexdigest() == vector["digestHex"], vector["name"]
    for vector in vectors["sha256Raw"]:
        assert hashlib.sha256(bytes.fromhex(vector["content"]["hex"])).hexdigest() == vector["digestHex"], vector["name"]
    for vector in vectors["keccak"]:
        abi = bytes.fromhex(vector["abiHex"])
        words = (abi[offset:offset + 32] for offset in range(32, len(abi), 32))
        assert abi_hash(vector["domain"], *words).hex() == vector["digestHex"], vector["name"]
    count = sum(len(vectors[key]) for key in (
        "sha256Json", "sha256EventGenesis", "sha256Event", "sha256Artifact", "sha256Raw", "keccak",
    ))
    print(f"{count} codec hash vectors passed")


def check_schema_hash_vectors():
    vectors = json.loads((FIXTURE_SOURCE.parent / "schema-hash-vectors.json").read_text(encoding="utf-8"))
    for vector in vectors:
        if "canonicalHex" in vector:
            payload = bytes.fromhex(vector["canonicalHex"])
            assert canonical(json.loads((FIXTURE_SOURCE / vector["fixture"]).read_text(encoding="utf-8"))) == payload
            preimage = vector["domain"].encode("ascii") + b"\0" + payload
        else:
            preimage = bytes.fromhex(vector["rawHex"])
        assert hashlib.sha256(preimage).hexdigest() == vector["sha256"], vector
    sidecar = FIXTURE_SOURCE / "native-build-provenance--declared.json"
    # SCHEMA_CHANGELOG.md and HASH_PREIMAGES.md pin the exact file bytes.
    assert hashlib.sha256(sidecar.read_bytes()).hexdigest() == "3dbda8f8dafe2502fc2a2726d4a74fc0aae3f820e929f039f92e0847191a93f5"
    print(f"{len(vectors) + 1} schema hash vectors passed")


def ranked_gate_names():
    # Ranked gate identifiers come from the authoritative table in the Calibration Specification.
    spec = (Path(__file__).resolve().parents[2] / "docs/CALIBRATION_SPECIFICATION.md").read_text(encoding="utf-8")
    section = spec.split("## Required calibration gates (authoritative identifiers)", 1)[1].split("\n#", 1)[0]
    names = [line[3:].split("` | ", 1)[0] for line in section.splitlines()
             if line.startswith("| `") and line.split("` | ", 1)[1].split(" | ", 1)[0] == "Ranked"]
    assert len(names) == 12, names
    return names


def ranked_calibration_report(ruleset_hash, runtime, idle, baselines, seed_sets):
    """Synthetic test data modelled on tests/semantic/fixtures/synthetic-calibration-report.mjs. It does not
    represent an executed calibration."""
    artifacts = [idle, *baselines]
    report = dict(
        schemaVersion="0.8", rulesetSha256=ruleset_hash, devEpoch=0, heldoutEpoch=0, parameterChanges=[],
        baselineArtifactSha256=baselines, runtimeConfiguration=runtime, suites=[], perMatchReturns=[],
        meanReturnByTier=[], firstPlaceCredit=[], bankruptcyRate=[], toolUsage=[], seatBiasMeasurements=[],
        treasuryDepletion=[], invariantViolations=[], tuningHistory=[], heldoutRunCount=1,
        gates=[dict(name=name, status="PASSED") for name in ranked_gate_names()],
        overallResult="CALIBRATION_PASSED",
        calibrationBaselines=[dict(baselineId="IDLE", artifactSha256=idle)], seedSetSha256=seed_sets)
    # In every Tier two active Baselines alternate wins across Scenarios and six rotations expose each Seat.
    for stage, count, half_credit, match_count in ((3, 60, 10800, 360), (2, 24, 4320, 144)):
        scenarios = list(range(count))
        report["suites"].insert(0, dict(stage=stage, scenarioIndices=scenarios, tierIds=[0, 1, 2]))
        for tier in range(3):
            for scenario in scenarios:
                profits = ([0, 2000, 1000, 500, -500, -1000] if scenario % 2 == 0
                           else [0, 1000, 2000, 500, -500, -1000])
                for rotation in range(6):
                    match_index = (tier * count + scenario) * 6 + rotation
                    for index, artifact in enumerate(artifacts):
                        report["perMatchReturns"].append(dict(
                            stage=stage, tierId=tier, artifactSha256=artifact, scenarioIndex=scenario,
                            matchIndex=match_index, seat=(index + rotation) % 6, profitMgc=profits[index],
                            **{"return": dict(numerator=profits[index], denominator=100000)}))
                    report["treasuryDepletion"].append(dict(
                        stage=stage, scenarioIndex=scenario, tierId=tier, matchIndex=match_index,
                        terminalTreasuryMgc=75000000, depletedOnTurn=None))
            for index, artifact in enumerate(artifacts):
                key = dict(stage=stage, tierId=tier, artifactSha256=artifact)
                report["meanReturnByTier"].append(dict(key, meanReturn=dict(
                    numerator=[0, 1500, 1500, 500, -500, -1000][index], denominator=100000)))
                report["firstPlaceCredit"].append(dict(key, credit=half_credit if index in (1, 2) else 0,
                                                       matchCount=match_count))
                report["bankruptcyRate"].append(dict(key, rate=dict(numerator=0, denominator=1)))
                report["toolUsage"].append(dict(key, attempts=0, matchCount=match_count))
                for seat in range(6):
                    report["seatBiasMeasurements"].append(dict(key, seat=seat,
                                                              deviationMgc=dict(numerator=0, denominator=1)))
    return numbers(report)


def ranked_report_mutations():
    def empty_gates(report):
        report["gates"] = []
        return report

    def drop_gate(report):
        report["gates"] = report["gates"][1:]
        return report

    def duplicate_gate(report):
        report["gates"].append(deepcopy(report["gates"][0]))
        return report

    def contradict_evidence(report):
        # The gates say PASSED, but the first mean return disagrees with the Match returns.
        report["meanReturnByTier"][1]["meanReturn"]["numerator"] = "-1500"
        return report

    def placeholder(report):
        for field in ("suites", "perMatchReturns", "meanReturnByTier", "firstPlaceCredit", "bankruptcyRate",
                      "toolUsage", "seatBiasMeasurements", "treasuryDepletion"):
            report[field] = []
        report.update(heldoutRunCount="0", gates=[dict(name="forecast value", status="NOT_RUN")])
        return report

    def wrong_binding(report):
        report["rulesetSha256"] = "00" * 32
        return report

    return {"ranked-passed-empty-gates": empty_gates, "ranked-passed-missing-gate": drop_gate,
            "ranked-passed-duplicate-gate": duplicate_gate, "ranked-passed-contradicted-evidence": contradict_evidence,
            "ranked-passed-placeholder-report": placeholder, "ranked-wrong-ruleset-binding": wrong_binding}


def make_corpus(fault=None):
    files = {}
    json_files = {}
    external_references = []
    ruleset = json.loads((FIXTURE_SOURCE / "ruleset--candidate.json").read_text(encoding="utf-8"))
    if fault == "below-drain-floor":
        # Use a shallower genesis and keep the cap-size price impact within the gate.
        ruleset["genesis"]["pools"]["RAW"]["reserveQty"] = "2000"
        ruleset["amm"]["pools"]["RAW"]["swapQtyCap"] = "40"
    if fault == "integrated-economy":
        ruleset["match"]["startingCashMgc"] = "11000000"
        ruleset["genesis"]["npcTreasuryMgc"] = "40000"
        ruleset["attemptBudgets"]["Standard"] = "8"
    runtime = ruleset["runtime"] = dict(ruleset["runtime"], schemaVersion=ruleset["schemaVersion"])
    ruleset_hash = sha("RULESET", canonical(ruleset))
    runtime_hash = sha("RUNTIME_CONFIGURATION", canonical(runtime))

    ranked = fault == "ranked-valid"

    def artifact(label, kind, slot=0, participant=1):
        data = archive(label)
        digest = hashlib.sha256(data).hexdigest()
        files[f"artifacts/{digest}.acar1"] = base64.b64encode(data).decode("ascii")
        folder = f"builds/{digest}"
        executable = executable_fixture(len(external_references) // 2)
        executable_digest = hashlib.sha256(executable).hexdigest()
        path = f"{folder}/agent.elf"
        files[path] = base64.b64encode(executable).decode("ascii")
        source_manifest = hashlib.sha256(f"synthetic-source-{label}".encode("ascii")).hexdigest()
        json_files[f"{folder}/native-build-provenance.json"] = version(
            sourceArtifactSha256=digest, sourceManifestSha256=source_manifest, executableSha256=executable_digest,
            cargoLockSha256=hashlib.sha256(CARGO_LOCK).hexdigest(), compilerVersion="rustc 1.100.0",
            compilationTarget="x86_64-unknown-linux-gnu", buildProfile="release", compilerFlags=[],
            runtimeConfigurationSha256=runtime_hash, entrypoint="agent.elf", buildOutcome="SUCCEEDED",
            declaredBuildEnvironment=[])
        external_references.extend([
            dict(kind="SOURCE_MANIFEST", algorithm="SHA-256", sha256=source_manifest, availability="NOT_SUPPLIED",
                 contentVerification="NOT_VERIFIED"),
            dict(kind="NATIVE_EXECUTABLE", algorithm="SHA-256", sha256=executable_digest, path=path,
                 availability="SUPPLIED", contentVerification="NOT_VERIFIED"),
        ])
        return dict(kind=kind, participantId=0 if kind else participant, slot=slot, artifactSha256=digest)

    if ranked:
        # Three Participants with one Slot each satisfy the Ranked minimum.
        submissions = [dict(artifact(f"participant-{index}", 0, 0, index + 1), submissionSeq=index + 1)
                       for index in range(3)]
    else:
        submissions = [dict(artifact(f"participant-slot-{slot}", 0, slot), submissionSeq=slot + 1)
                       for slot in range(2)]
    baseline_names = ["Producer", "Manufacturer", "Trader", "Adaptive", "BuyAndHold"]
    baselines = [dict(artifact(name, 1), baselineId=name) for name in baseline_names]
    calibration_artifacts = [item["artifactSha256"] for item in baselines]
    if fault == "duplicate-baseline-artifact":
        # Keep the two declared IDs and carry the duplicated digest through all downstream seeds and rosters.
        baselines[1]["artifactSha256"] = baselines[0]["artifactSha256"]
    baseline_set = version(baselines=baselines)
    idle = artifact("IDLE", 1)
    roster = [dict({key: value for key, value in seat.items() if key != "kind"},
                   sourceManifestSha256=json_files[f"builds/{seat['artifactSha256']}/native-build-provenance.json"]
                   ["sourceManifestSha256"]) for seat in submissions]
    roster_hash = array_hash("ROSTER", [[r["participantId"], r["slot"], r["submissionSeq"],
                                         bytes.fromhex(r["artifactSha256"]), bytes.fromhex(r["sourceManifestSha256"])] for r in roster])
    dev_seed = abi_hash("CAL_DEV", 0)
    heldout_seed = abi_hash("CAL_HELDOUT", bytes.fromhex(ruleset_hash), 0)
    seed_sets, suites = [], []
    for suite_id, master, indices in [(2, dev_seed, [2, 10]), (3, heldout_seed, [0])]:
        scenarios = [dict(scenarioIndex=index, seed=abi_hash("SCENARIO", master, suite_id, index).hex())
                     for index in indices]
        if suite_id == 2 and fault == "seed-set-order":
            scenarios.reverse()
        seed_set = numbers(version(calibrationSuiteId=suite_id, calibrationEpoch=0, scenarios=scenarios))
        json_files[f"calibration/{suite_id}/calibration-seed-set.json"] = seed_set
        seed_sets.append(dict(calibrationSuiteId=suite_id, calibrationEpoch=0,
                              seedSetSha256=sha("CALIBRATION_SEED_SET", canonical(seed_set))))
        suites.append(dict(stage=suite_id, scenarioIndices=indices, tierIds=[0, 1, 2]))
    calibration = numbers(version(rulesetSha256=ruleset_hash, devEpoch=0, heldoutEpoch=0, parameterChanges=[],
                                  baselineArtifactSha256=calibration_artifacts,
                                  calibrationBaselines=[dict(baselineId="IDLE", artifactSha256=idle["artifactSha256"])],
                                  seedSetSha256=seed_sets,
                                  runtimeConfiguration=runtime, suites=suites, perMatchReturns=[], meanReturnByTier=[],
                                  firstPlaceCredit=[], bankruptcyRate=[], toolUsage=[], seatBiasMeasurements=[],
                                  treasuryDepletion=[], invariantViolations=[], tuningHistory=[], heldoutRunCount=0,
                                  gates=[dict(name="forecast value", status="NOT_RUN")], overallResult="NOT_CALIBRATED"))
    if ranked:
        calibration = ranked_calibration_report(ruleset_hash, runtime, idle["artifactSha256"], calibration_artifacts,
                                                seed_sets)
    calibration_hash = sha("CALIBRATION_REPORT", canonical(calibration))
    policy = numbers(version(qualificationScenarios=1, qualificationEvaluatedSeats=[0], finalScenarios=1,
                             tiers=[0, 1, 2]))
    policy_hash = sha("SCHEDULE_POLICY", canonical(policy))
    baseline_hash = sha("BASELINE_SET", canonical(numbers(baseline_set)))
    registry = "11" * 20
    # For the shallow pool, Turn 1 buys 19 RAW and the first shock drains 10% on Turn 20.
    # The default synthetic block exercises both directions and reserves are unchanged before the Turn 1 swap.
    block_hash = ("04" if fault == "below-drain-floor" else "24") * 32
    mode = 0 if ranked else 1

    def seal(report_hash):
        commitment = abi_hash("SEASON", 31337, bytes.fromhex(registry).rjust(32, b"\0"), 1, mode,
                              *(bytes.fromhex(h) for h in [ruleset_hash, report_hash, roster_hash,
                                                           policy_hash, baseline_hash]), 30)
        seed = abi_hash("MASTER_SEED", commitment, bytes.fromhex(block_hash))
        return version(seasonId=1, mode=mode, chainId=31337, registryAddress=registry, targetBlock=30,
                       config=version(minParticipants=3 if ranked else 1, targetDistanceBlocks=20, confirmDepth=1,
                                      registrationDeadline=100, submissionDeadline=200, qualificationDuration=200,
                                      finalDuration=200, challengeWindow=60),
                       rulesetSha256=ruleset_hash, calibrationReportSha256=report_hash,
                       rosterKeccak256=roster_hash, schedulePolicySha256=policy_hash, baselineSetSha256=baseline_hash,
                       seasonCommitmentKeccak256=commitment.hex(), targetBlockHash=block_hash, masterSeed=seed.hex())

    season = seal(calibration_hash)
    seed = bytes.fromhex(season["masterSeed"])
    participants = range(3) if ranked else range(1)

    def receipts_for(sealed):
        return version(season=sealed, roster=roster, frozenBlock=10, seedFinalizedBlock=31,
                       qualificationStartedBlock=32, qualificationStartedAt=210,
                       registrations=[dict(participantId=i + 1, blockNumber=5, timestamp=99) for i in participants],
                       submissions=[dict(participantId=row["participantId"], slot=row["slot"], blockNumber=9,
                                         timestamp=199) for row in roster])

    receipts = receipts_for(season)
    json_files.update({"season-manifest.json": season, "ruleset.json": ruleset,
                       "calibration-report.json": calibration, "roster.json": version(entries=roster),
                       "baseline-set.json": baseline_set, "schedule-policy.json": policy,
                       "runtime-configuration.json": runtime, "chain/receipts.json": receipts})
    qualification = []
    stage_rows = []

    def score(entrant, scores, attempts, rank=None):
        identity = entrant
        row = dict(identity, tierScores=dict(zip(TIERS, scores)), stageScore=sum(scores),
                   worstTier=min(scores), toolAttempts=attempts)
        if rank:
            row["rank"] = rank
        return row

    for slot, submission in enumerate(submissions):
        scores = []
        attempts = 0
        for tier in range(3):
            integrated = fault == "integrated-economy" and slot == 1 and tier == 1
            below_floor_buy = fault == "below-drain-floor" and slot == 1 and tier == 0
            active = slot == 1 and not ranked
            produce = active and tier == 1 and not integrated
            buy = active and tier == 0 and not below_floor_buy
            rejection_then_jobs = active and tier == 2
            match, profit = build_trace(0, tier, slot * 3 + tier, [submission, *baselines], seed,
                                       ruleset, ruleset_hash, runtime_hash, buy=buy, produce=produce,
                                       rejection_then_jobs=rejection_then_jobs, integrated=integrated,
                                       below_floor_buy=below_floor_buy)
            qualification.append(match)
            scores.append(profit)
            attempts += int(buy or below_floor_buy) + 2 * int(produce) + 4 * int(rejection_then_jobs)
            if integrated:
                attempts += 8
        stage_rows.append(score(submission, scores, attempts, 1 if ranked else slot + 1))
    assert ranked or stage_rows[0]["stageScore"] == 0 > stage_rows[1]["stageScore"]
    finals = []
    if ranked:
        # Three idle Participants tie, so all finalise, and the first three Baselines fill the remaining Seats.
        entrants = [*submissions, *baselines[:3]]
        matches = []
        for tier in range(3):
            match, profit = build_trace(1, tier, tier, entrants, seed, ruleset, ruleset_hash, runtime_hash)
            assert profit == 0
            matches.append(match)
        roster_digest = array_hash("FINAL_ROSTER", [[r["kind"], r["participantId"], r["slot"],
                                                    bytes.fromhex(r["artifactSha256"])] for r in entrants])
        final_roster = [{key: value for key, value in r.items() if key != "submissionSeq"} for r in entrants]
        final_rankings = [*(score(finalist, [0, 0, 0], 0, 1) for finalist in submissions),
                          *(score(b, [0, 0, 0], 0) for b in baselines[:3])]
        finals.append(dict(matches=matches, roster=version(seasonId=1, entrants=final_roster), rosterKeccak=roster_digest,
                           result=version(seasonId=1, stage=1, rankings=final_rankings)))
    for finalist in [] if ranked else submissions:
        entrants = [finalist, *baselines]
        matches = []
        for tier in range(3):
            match, profit = build_trace(1, tier, tier, entrants, seed, ruleset, ruleset_hash, runtime_hash)
            assert profit == 0
            matches.append(match)
        roster_digest = array_hash("FINAL_ROSTER", [[r["kind"], r["participantId"], r["slot"],
                                                    bytes.fromhex(r["artifactSha256"])] for r in entrants])
        final_roster = [{key: value for key, value in r.items() if key != "submissionSeq"} for r in entrants]
        final_rankings = [score(finalist, [0, 0, 0], 0, 1), *(score(b, [0, 0, 0], 0) for b in baselines)]
        finals.append(dict(matches=matches, roster=version(seasonId=1, entrants=final_roster), rosterKeccak=roster_digest,
                           result=version(seasonId=1, stage=1, rankings=final_rankings)))
    # Each variant replaces one Slot 1 Match. Carry the result through the
    # Qualification score and the publication hash graph.
    mutations = [
        ("invalid-transfer", 0, dict(buy=True, wrong_fee_payer=True), -118_400),
        ("wrong-amm", 0, dict(buy=True, omit_pool_fee=True), -121_400),
        ("wrong-production", 1, dict(produce=True, extra_output=True), -808_600),
        ("wrong-bankruptcy", 0, dict(buy=True, false_bankruptcy=True), -10_000_000),
    ]
    replacements = {}
    for name, tier, options, expected_profit in mutations if fault is None else []:
        match, profit = build_trace(0, tier, 3 + tier, [submissions[1], *baselines], seed,
                                   ruleset, ruleset_hash, runtime_hash, **options)
        assert profit == expected_profit, (name, profit)
        scores = [stage_rows[1]["tierScores"][tier_name] for tier_name in TIERS]
        scores[tier] = profit
        replacements[name] = dict(match=match, ranking=score(submissions[1], scores, stage_rows[1]["toolAttempts"], 2))
    if fault is None:
        assert stage_rows[1]["tierScores"]["Constrained"] == -119_400
        match, profit = build_trace(0, 2, 5, [submissions[1], *baselines], seed, ruleset, ruleset_hash,
                                   runtime_hash, rejection_then_jobs=True, consume_rejected_id=True)
        assert profit == stage_rows[1]["tierScores"]["Expanded"]
        replacements["wrong-job-id"] = dict(match=match, ranking=stage_rows[1])
        match, profit = build_trace(0, 0, 0, [submissions[0], *baselines], seed, ruleset, ruleset_hash,
                                   runtime_hash, flip_first_shock=True)
        assert profit == 0
        replacements["wrong-shock-direction"] = dict(match=match)
    if fault == "below-drain-floor":
        match, profit = build_trace(0, 0, 3, [submissions[1], *baselines], seed, ruleset, ruleset_hash,
                                   runtime_hash, below_floor_buy=True, fault="wrong-shock-drain-floor")
        assert profit == stage_rows[1]["tierScores"]["Constrained"]
        replacements["wrong-shock-drain-floor"] = dict(match=match)
    if fault == "integrated-economy":
        for name in ("wrong-clearing-priority", "tool-budget-violation", "hardcoded-starting-capital"):
            match, profit = build_trace(0, 1, 4, [submissions[1], *baselines], seed, ruleset, ruleset_hash,
                                       runtime_hash, integrated=True, fault=name)
            scores = [stage_rows[1]["tierScores"][tier_name] for tier_name in TIERS]
            scores[1] = profit
            attempts = stage_rows[1]["toolAttempts"] + int(name == "tool-budget-violation")
            replacements[name] = dict(match=match, ranking=score(submissions[1], scores, attempts, 2))
        for name in ("duplicate-sale", "treasury-overpayment", "missing-required-phase",
                     "incorrect-artifact-reference"):
            match = deepcopy(qualification[4])
            events = match["events"]
            if name in ("duplicate-sale", "treasury-overpayment"):
                index = next(i for i, event in enumerate(events) if event["type"] == "GOODS_FILLED")
                if name == "duplicate-sale":
                    events.insert(index + 1, deepcopy(events[index]))
                else:
                    events[index]["payload"]["paidMgc"] = 60_000
                    assert events[index - 1]["payload"]["reason"] == "GOODS_FILL"
                    events[index - 1]["payload"]["amountMgc"] = 60_000
            elif name == "missing-required-phase":
                events[:] = [event for event in events
                             if (event["turn"], event["type"]) != (8, "TURN_STATE_DIGEST")]
            else:
                match["manifest"]["seats"][0]["artifactSha256"] = submissions[0]["artifactSha256"]
            replacements[name] = dict(match=match)

    corpus = dict(artifacts=files, jsonFiles=json_files, externalReferences=external_references,
                  qualification=qualification, finals=finals,
                  qualificationResult=version(seasonId=1, stage=0, rankings=stage_rows), replacements=replacements)
    if ranked:
        # Each overlay replaces the Calibration Report and re-seals the Season and receipts around it. The report
        # claims CALIBRATION_PASSED while its gates or evidence are invalid. The Ranked eligibility check precedes
        # replay, so these variants reuse the valid Match files.
        overlays = {}
        for name, mutate in ranked_report_mutations().items():
            report = numbers(mutate(deepcopy(calibration)))
            sealed = seal(sha("CALIBRATION_REPORT", canonical(report)))
            overlays[name] = {"calibration-report.json": report, "season-manifest.json": sealed,
                              "chain/receipts.json": receipts_for(sealed)}
        corpus["calibrationOverlays"] = overlays
    return corpus


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare regenerated bytes with golden.json.gz")
    args = parser.parse_args()
    assert keccak(b"").hex() == "c5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470"
    check_hash_vectors()
    check_schema_hash_vectors()
    valid = make_corpus()
    season = valid["jsonFiles"]["season-manifest.json"]
    def close_receipt(caller):
        return dict(transactionHash="55" * 32, blockHash="66" * 32, status="1", logs=[dict(
            address=season["registryAddress"], logIndex="7",
            topics=[keccak(b"SubmissionsClosed(uint64,address,uint8,uint8)").hex(),
                    word(season["seasonId"]).hex(), caller.rjust(64, "0")],
            data=(word(1) + word(2)).hex(),  # Registry State: REGISTRATION_OPEN, SUBMISSIONS_CLOSED.
        )])
    submission = valid["jsonFiles"]["roster.json"]["entries"][0]
    folder = f"builds/{submission['artifactSha256']}"
    provenance = valid["jsonFiles"][f"{folder}/native-build-provenance.json"].copy()
    del provenance["executableSha256"]
    log = b"error: synthetic compilation failed\n"
    provenance.update(buildOutcome="FAILED", failureReason=dict(code="COMPILE_ERROR",
                      detail="Synthetic compilation failed"), buildLogSha256=hashlib.sha256(log).hexdigest())
    failed_build = dict(provenance=provenance, logBase64=base64.b64encode(log).decode("ascii"))

    # Independent prior publication bytes exercise the forbidden path without a digest cycle.
    publication = json.loads((FIXTURE_SOURCE / "publication-manifest--anchors.json").read_text(encoding="utf-8"))
    publication["seasonId"] = "2"
    corpus = numbers(version(valid=valid, closeReceipt=close_receipt("ff" * 20),
                             adminCloseReceipt=close_receipt("aa" * 20), failedBuild=failed_build,
                             externalPublication=publication, alternatives={
        name: make_corpus(name) for name in ("duplicate-baseline-artifact", "seed-set-order",
                                            "below-drain-floor", "integrated-economy", "ranked-valid")
    }))
    path = Path(__file__).with_name("golden.json.gz")
    compressed = gzip.compress(canonical(corpus), mtime=0)
    if args.check:
        if not path.is_file() or path.read_bytes() != compressed:
            parser.exit(1, "RED_BEHAVIOURAL: golden.json.gz differs from regenerated bytes\n")
        print("1 deterministic corpus byte comparison passed")
    else:
        path.write_bytes(compressed)


if __name__ == "__main__":
    main()
