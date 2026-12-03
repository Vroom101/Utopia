"""Generate Seam 6 golden JSON with Python's standard library only.

Run with --check to compare the committed vectors without rewriting them.
Sources: RULESET.md §§2, 8, 12–14, OPEN_QUESTIONS.md §2,
and SCHEMAS_AND_INTERFACES.md sections 1–3.
"""

import argparse
from functools import cache
from hashlib import sha256
from itertools import product
import json
from pathlib import Path

from keccak import keccak256


# Candidate policy inputs from RULESET §13. By position, the second tuple
# gives the evaluated Seat for each consecutive Qualification Scenario.
POLICIES = {"preferred": (0, 1, 2, 3, 4, 5), "fallback": (0, 3, 1, 4)}
SEATS = 6
TIERS = range(3)
FINAL_SCENARIOS = range(12)
BASELINE_NAMES = ("Producer", "Manufacturer", "Trader", "Adaptive", "BuyAndHold")
VERSION = "0.8"
POLICY_DOMAIN = "AGENTCAPITAL_SCHEDULE_POLICY_V1"
GOLDEN = Path(__file__).resolve().parents[2] / "golden"


def golden(name):
    return json.loads((GOLDEN / f"{name}.json").read_text(encoding="utf-8"))


SEED_VECTORS = golden("seeds")["valid"]
DOMAINS = golden("domains")
VECTOR = next(row for row in SEED_VECTORS if row["name"] == "exhibition-qualification")
SEASON_ID = VECTOR["season"]["seasonId"]

# Ordered ABI field layouts from interfaces/HASH_PREIMAGES.md.
SEASON_FIELDS = (
    ("chainId", 256), ("registryAddress", "address"), ("seasonId", 64), ("mode", 8),
    ("rulesetSha256", "bytes32"), ("calibrationReportSha256", "bytes32"),
    ("rosterKeccak256", "bytes32"), ("schedulePolicySha256", "bytes32"),
    ("baselineSetSha256", "bytes32"), ("targetBlock", 64),
)
ROSTER_FIELDS = (
    ("participantId", 32), ("slot", 8), ("submissionSeq", 64),
    ("artifactSha256", "bytes32"), ("sourceManifestSha256", "bytes32"),
)
FINAL_ROSTER_FIELDS = (("kind", 8), ("participantId", 32), ("slot", 8), ("artifactSha256", "bytes32"))
SEED_TYPES = {
    "MASTER_SEED": ("bytes32", "bytes32"),
    "SCENARIO": ("bytes32", 8, 32),
    "MATCH": ("bytes32", 8, 32),
    "AGENT_SEED": ("bytes32", 8),
    "BASELINE_SEED": ("bytes32", 8, 8, "bytes32"),
}


def label(domain):
    return f"AGENTCAPITAL_{domain}_V1".encode("ascii")


@cache
def domain_word(domain):
    return keccak256(label(domain))


def word(value, field_type):
    if isinstance(field_type, int):
        number = int(value)
        if not 0 <= number < 1 << field_type:
            raise ValueError(f"{value} is outside uint{field_type}")
        return number.to_bytes(32, "big")
    size = {"address": 20, "bytes32": 32}[field_type]
    raw = bytes.fromhex(value)
    if len(raw) != size or raw.hex() != value:
        raise ValueError(f"Invalid canonical {field_type}: {value}")
    return raw.rjust(32, b"\0")


def abi(domain, values, types):
    return domain_word(domain) + b"".join(word(value, kind) for value, kind in zip(values, types, strict=True))


def season_abi(season):
    return abi("SEASON", [season[key] for key, _ in SEASON_FIELDS],
               [field_type for _, field_type in SEASON_FIELDS])


def roster_abi(domain, season_id, entries, fields):
    head = abi(domain, [season_id, 96, len(entries)], [64, 256, 256])
    return head + b"".join(word(entry[key], field_type) for entry in entries for key, field_type in fields)


def seed_abi(domain, *values):
    return abi(domain, values, SEED_TYPES[domain])


@cache
def seed(domain, *values):
    return keccak256(seed_abi(domain, *values)).hex()


def typed_preimage(domain, document):
    # Scheduler documents and the applicable goldens contain ASCII keys/strings.
    canonical = json.dumps(document, sort_keys=True, separators=(",", ":")).encode("ascii")
    return label(domain) + b"\0" + canonical


def typed_digest(domain, document):
    return sha256(typed_preimage(domain, document)).hexdigest()


def baseline_registry(baseline_set):
    baselines = baseline_set["baselines"]
    if len({entry["artifactSha256"] for entry in baselines}) != len(baselines):
        raise ValueError("DUPLICATE_BASELINE_ARTIFACT")
    return {entry["baselineId"]: entry for entry in baselines}


def bound_baseline(entrant, registry):
    fields = ("kind", "participantId", "slot", "baselineId", "artifactSha256")
    baseline = {field: entrant[field] for field in fields}
    if registry.get(baseline["baselineId"]) != baseline:
        raise ValueError(f"Unbound Baseline: {baseline}")
    return baseline["artifactSha256"]


def final_roster_abi(roster, registry):
    for entry in roster["entrants"]:
        if entry["kind"] == "1":
            bound_baseline(entry, registry)
    return roster_abi("FINAL_ROSTER", roster["seasonId"], roster["entrants"], FINAL_ROSTER_FIELDS)


def golden_document(vector):
    return json.loads(bytes.fromhex(vector["canonicalHex"]))


JSON_VECTORS = {vector["name"]: vector for vector in DOMAINS["sha256Json"]}
SEASON_TEMPLATE = golden_document(JSON_VECTORS["SEASON_MANIFEST"])


def require_equal(actual, expected, check):
    if actual != expected:
        raise ValueError(f"Golden mismatch: {check}")


def check_vectors():
    domain_abi = {}
    baseline_set = golden_document(JSON_VECTORS["BASELINE_SET"])
    for vector in SEED_VECTORS:
        season = vector["season"]
        preimages = {"SEASON": season_abi(season)}
        commitment = keccak256(preimages["SEASON"]).hex()
        require_equal(commitment, vector["seasonCommitment"], vector["name"] + ".seasonCommitment")
        chain = [
            ("MASTER_SEED", "masterSeed", (commitment, vector["targetBlockHash"])),
            ("SCENARIO", "scenarioSeed", (vector["scenario"]["stage"], vector["scenario"]["scenarioIndex"])),
            ("MATCH", "matchSeed", (vector["match"]["tierId"], vector["match"]["matchIndex"])),
            ("AGENT_SEED", "agentSeed", (vector["agent"]["seatId"],)),
        ]
        derived = None
        for domain, field, args in chain:
            values = args if derived is None else (derived, *args)
            preimages[domain] = seed_abi(domain, *values)
            derived = seed(domain, *values)
            require_equal(derived, vector[field], f"{vector['name']}.{field}")
        if "baseline" in vector:
            baseline = vector["baseline"]
            artifact = bound_baseline(baseline, baseline_registry(baseline_set))
            values = (vector["scenarioSeed"], baseline["tierId"], baseline["seatId"], artifact)
            preimages["BASELINE_SEED"] = seed_abi("BASELINE_SEED", *values)
            require_equal(seed("BASELINE_SEED", *values), vector["baselineSeed"], vector["name"] + ".baselineSeed")
        if vector is VECTOR:
            domain_abi.update(preimages)

    for vector in golden("roster")["valid"]:
        entries = [dict(zip((key for key, _ in ROSTER_FIELDS), row, strict=True)) for row in vector["entries"]]
        preimage = roster_abi("ROSTER", vector["seasonId"], entries, ROSTER_FIELDS)
        require_equal(preimage.hex(), vector["abiHex"], vector["name"] + ".abiHex")
        require_equal(keccak256(preimage).hex(), vector["digestHex"], vector["name"] + ".digestHex")
        if entries:
            domain_abi["ROSTER"] = preimage
    for vector in golden("final-roster")["valid"]:
        preimage = final_roster_abi(vector["roster"], baseline_registry(vector["baselineSet"]))
        require_equal(preimage.hex(), vector["abiHex"], vector["name"] + ".abiHex")
        require_equal(keccak256(preimage).hex(), vector["digestHex"], vector["name"] + ".digestHex")
        domain_abi["FINAL_ROSTER"] = preimage
    abi_vectors = {vector["name"]: vector for vector in DOMAINS["keccak"]}
    for name, preimage in domain_abi.items():
        vector = abi_vectors[name]
        require_equal(label(name), vector["domainUtf8"].encode("utf-8"), name + ".domainUtf8")
        require_equal(domain_word(name).hex(), vector["domainHex"], name + ".domainHex")
        require_equal(preimage.hex(), vector["abiHex"], name + ".abiHex")
        require_equal(keccak256(preimage).hex(), vector["digestHex"], name + ".digestHex")

    json_names = (
        "RULESET", "CALIBRATION_REPORT", "BASELINE_SET", "BASELINE_SET_SCHEMA_REFERENCE",
        "SCHEDULE_POLICY", "SEASON_MANIFEST", "SCHEDULE_MANIFEST", "FINAL_MATRIX",
        "FINAL_MATRIX_SCHEMA_REFERENCE",
    )
    for name in json_names:
        vector = JSON_VECTORS[name]
        preimage = typed_preimage(vector["domain"], golden_document(vector))
        require_equal(preimage.hex(), vector["preimageHex"], name + ".preimageHex")
        require_equal(sha256(preimage).hexdigest(), vector["digestHex"], name + ".digestHex")
    duplicate = next(vector for vector in DOMAINS["invalidTyped"] if vector["name"] == "duplicate-baseline-artifact")
    try:
        baseline_registry(json.loads(bytes.fromhex(duplicate["inputHex"])))
    except ValueError as error:
        require_equal(str(error), duplicate["expectedErrorCode"], duplicate["name"])
    else:
        raise ValueError(f"Unexpected acceptance: {duplicate['name']}")
    print(f"Golden vectors verified: {len(SEED_VECTORS)} seed chains, {len(domain_abi)} ABI domains, "
          f"{len(json_names)} typed JSON domains/variants, 1 rejection, and supplemental roster vectors")

# Synthetic roster and per-Match Qualification results. Attempt counts are
# literal test data and fit inside all three Tier budgets.
# Intentionally unsorted input tests canonical numeric participant/slot order.
SUBMISSIONS = {
    (20, 2): (1, (1000, 1000, 1000), 3),
    (2, 2): (9, (-1000, -1000, -1000), 2),
    (10, 0): (2, (3000, 1000, 0), 5),
    (20, 0): (8, (1000, 1000, 1000), 2),
    (2, 0): (7, (0, 3000, -6000), 1),
    (10, 2): (5, (2000, 1000, 0), 1),
    (2, 1): (4, (-1000, -1000, -1000), 3),
    (20, 1): (3, (1000, 1000, 1000), 2),
    (10, 1): (6, (3000, 1000, 0), 2),
}


def digest(text):
    return sha256(text.encode("ascii")).hexdigest()


def submission(participant_id, slot):
    key = f"{participant_id}:{slot}"
    return {
        "participantId": str(participant_id),
        "slot": str(slot),
        "submissionSeq": str(SUBMISSIONS[participant_id, slot][0]),
        "artifactSha256": digest(f"artifact:{key}"),
        "sourceManifestSha256": digest(f"source:{key}"),
    }


def participant(sub):
    return {"kind": "0", **{key: sub[key] for key in (
        "participantId", "slot", "submissionSeq", "artifactSha256",
    )}}


def match(index, stage, scenario, tier, seats):
    return {
        "stage": str(stage),
        "matchIndex": str(index),
        "scenarioIndex": str(scenario),
        "tierId": str(tier),
        "priorityBaseSeat": "0",
        "seats": [{"seatId": str(seat), **entrant} for seat, entrant in enumerate(seats)],
    }


def qualification(evaluated_seats, baselines):
    matches = []
    results = []
    scores = {}
    for ordinal, (participant_id, slot) in enumerate(sorted(SUBMISSIONS)):
        entrant = participant(submission(participant_id, slot))
        seq, profits, attempts = SUBMISSIONS[participant_id, slot]
        tier_totals = [0, 0, 0]
        total_attempts = 0
        for (scenario, seat), tier in product(enumerate(evaluated_seats), TIERS):
            seats = [None] * SEATS
            seats[seat] = entrant
            for j, baseline in enumerate(baselines):
                seats[(seat + 1 + j) % SEATS] = baseline
            index = ordinal * (len(evaluated_seats) * len(TIERS)) + scenario * len(TIERS) + tier
            row = match(index, 0, scenario, tier, seats)
            matches.append(row)
            profit = profits[tier]
            if (participant_id, slot, tier) == (2, 2, 2):
                # This slot loses by 1 mGC preferred and wins by 1 mGC fallback.
                profit += {0: 1, 4: -2}.get(scenario, 0)
            results.append({
                "stage": "0",
                "matchIndex": row["matchIndex"],
                "seatId": str(seat),
                "profitMgc": str(profit),
                "attempts": str(attempts),
            })
            tier_totals[tier] += profit
            total_attempts += attempts
        scores[participant_id, slot] = (
            sum(tier_totals), min(tier_totals), -total_attempts, -seq,
        )

    finalists = []
    for participant_id in sorted({participant for participant, _ in scores}):
        candidates = [key for key in scores if key[0] == participant_id]
        finalists.append(submission(*max(candidates, key=scores.__getitem__)))
    return matches, list(reversed(results)), finalists


def final_roster(finalists, baselines):
    entrants = [
        {key: value for key, value in participant(entry).items() if key != "submissionSeq"}
        for entry in finalists
    ]
    entrants.extend(baselines[:SEATS - len(entrants)])
    return {"schemaVersion": VERSION, "seasonId": SEASON_ID, "entrants": entrants}


# SPEC-GAP: Final Matrix participant seats require submissionSeq, but the
# Final Roster omits it. Look up metadata in the selected Submissions.
def final_schedule(finalists, baselines):
    entrants = [participant(entry) for entry in finalists]
    entrants.extend(baselines[:SEATS - len(entrants)])
    matches = []
    for scenario, tier in product(FINAL_SCENARIOS, TIERS):
        seats = [None] * SEATS
        for index, entrant in enumerate(entrants):
            seats[(index + scenario) % SEATS] = entrant
        matches.append(match(scenario * len(TIERS) + tier, 1, scenario, tier, seats))
    return matches


def seeded_match(row, master_seed, registry):
    tier = row["tierId"]
    scenario_inputs = [master_seed, row["stage"], row["scenarioIndex"]]
    scenario_seed = seed("SCENARIO", *scenario_inputs)
    match_seed = seed("MATCH", scenario_seed, tier, row["matchIndex"])
    wire_seats = []
    agent_inputs = []
    baseline_inputs = []
    for seat in row["seats"]:
        seat_id = seat["seatId"]
        wire_seat = {**seat, "agentSeed": seed("AGENT_SEED", match_seed, seat_id)}
        agent_inputs.append(["matchSeed", seat_id])
        if seat["kind"] == "1":
            artifact = bound_baseline(seat, registry)
            wire_seat["baselineSeed"] = seed("BASELINE_SEED", scenario_seed, tier, seat_id, artifact)
            baseline_inputs.append(["scenarioSeed", tier, seat_id, artifact])
        wire_seats.append(wire_seat)
    return {
        **row,
        "scenarioSeed": scenario_seed,
        "matchSeed": match_seed,
        "seats": wire_seats,
        "seedInputs": {
            "SCENARIO": scenario_inputs,
            "MATCH": ["scenarioSeed", tier, row["matchIndex"]],
            "AGENT_SEED": agent_inputs,
            "BASELINE_SEED": baseline_inputs,
        },
    }


def manifest_match(row):
    return {key: value for key, value in row.items() if key != "seedInputs"}


def final_case(finalists, baselines, matches, name):
    roster = [participant(entry) for entry in finalists]
    roster.extend(baselines[:SEATS - len(roster)])
    indexes = {(entry["kind"], entry["artifactSha256"]): i for i, entry in enumerate(roster)}
    tier_totals = [[0, 0, 0] for _ in roster]
    total_attempts = [0] * len(roster)
    results = []
    for row in matches:
        tier = int(row["tierId"])
        scenario = int(row["scenarioIndex"])
        seat_results = []
        for seat in row["seats"]:
            entrant = indexes[seat["kind"], seat["artifactSha256"]]
            profit, attempts = (-1 - tier, 2)
            if roster[entrant]["kind"] == "1":
                profit, attempts = (1000 * entrant, 1)
            elif entrant == 2:
                attempts = 0
                if scenario == 0:
                    if name != "secondary keys":
                        profit -= int(tier == 2)
                    else:
                        profit += (1, 0, -1)[tier]
            elif entrant == 3:
                profit = -20
            elif entrant == 1 and name == "secondary keys" and (scenario, tier) == (0, 0):
                attempts = 1
            tier_totals[entrant][tier] += profit
            total_attempts[entrant] += attempts
            seat_results.append({"profitMgc": str(profit), "attempts": str(attempts)})
        results.append({"stage": "1", "matchIndex": row["matchIndex"], "seats": seat_results})

    keys = [(sum(tiers), min(tiers), -attempts)
            for tiers, attempts in zip(tier_totals, total_attempts, strict=True)]
    ranked_indexes = sorted(
        (i for i, entry in enumerate(roster) if entry["kind"] == "0"),
        key=keys.__getitem__,
        reverse=True,
    )
    ranked = []
    baseline_results = []
    # SPEC-GAP: Baseline display order is unspecified. Keep Final roster order.
    for index in [*ranked_indexes, *(i for i, entry in enumerate(roster) if entry["kind"] == "1")]:
        score, worst, attempts = keys[index]
        result = {
            **roster[index],
            "tierScores": dict(zip(
                ("Constrained", "Standard", "Expanded"), map(str, tier_totals[index]), strict=True,
            )),
            "stageScore": str(score),
            "worstTier": str(worst),
            "toolAttempts": str(-attempts),
        }
        if roster[index]["kind"] == "1":
            baseline_results.append(result)
        else:
            result["rank"] = str(1 + sum(keys[i] > keys[index] for i in ranked_indexes))
            ranked.append(result)
    return {
        "name": name,
        "roster": final_roster(finalists, baselines),
        "submissions": finalists,
        "results": list(reversed(results)),
        "ranking": {
            "schemaVersion": VERSION, "seasonId": SEASON_ID, "stage": "1",
            "rankings": ranked + baseline_results,
        },
    }


def season(policy, evaluated_seats):
    baselines = [
        {"kind": "1", "participantId": "0", "slot": "0",
         "baselineId": name, "artifactSha256": digest(f"baseline:{name}")}
        for name in BASELINE_NAMES
    ]
    policy_doc = {
        "schemaVersion": VERSION,
        "qualificationScenarios": str(len(evaluated_seats)),
        "qualificationEvaluatedSeats": list(map(str, evaluated_seats)),
        "finalScenarios": str(len(FINAL_SCENARIOS)),
        "tiers": list(map(str, TIERS)),
    }
    baseline_set = {"schemaVersion": VERSION, "baselines": baselines}
    registry = baseline_registry(baseline_set)
    approved = [submission(*key) for key in sorted(SUBMISSIONS)]
    season_manifest = {
        **SEASON_TEMPLATE,
        **VECTOR["season"],
        "targetBlockHash": VECTOR["targetBlockHash"],
        "rosterKeccak256": keccak256(roster_abi("ROSTER", SEASON_ID, approved, ROSTER_FIELDS)).hex(),
        "schedulePolicySha256": typed_digest("SCHEDULE_POLICY", policy_doc),
        "baselineSetSha256": typed_digest("BASELINE_SET", baseline_set),
    }
    commitment = keccak256(season_abi(season_manifest)).hex()
    master_seed = seed("MASTER_SEED", commitment, season_manifest["targetBlockHash"])
    season_manifest.update(seasonCommitmentKeccak256=commitment, masterSeed=master_seed)

    qual_matches, qual_results, finalists = qualification(evaluated_seats, baselines)
    qual_matches = [seeded_match(row, master_seed, registry) for row in qual_matches]
    final_matches = [seeded_match(row, master_seed, registry) for row in final_schedule(finalists, baselines)]
    roster = final_roster(finalists, baselines)
    final_matrix = {
        "schemaVersion": VERSION, "seasonId": SEASON_ID,
        "matches": list(map(manifest_match, final_matches)),
    }
    schedule_manifest = {
        "schemaVersion": VERSION, "seasonId": SEASON_ID,
        "schedulePolicyHashDomain": POLICY_DOMAIN,
        "schedulePolicySha256": season_manifest["schedulePolicySha256"],
        "matches": list(map(manifest_match, qual_matches)) + final_matrix["matches"],
    }
    fourth = {
        "participantId": "31", "slot": "0", "submissionSeq": "10",
        "artifactSha256": digest("artifact:31:0"),
        "sourceManifestSha256": digest("source:31:0"),
    }
    four = [*finalists, fourth]
    return {
        "schemaVersion": VERSION,
        "rulesetVersion": VERSION,
        "input": {
            "seasonId": SEASON_ID, "policy": policy_doc, "masterSeed": master_seed,
            "submissions": [submission(*key) for key in SUBMISSIONS], "baselines": baselines,
        },
        "seasonManifest": season_manifest,
        "qualification": {
            "evaluatedSeats": list(map(str, evaluated_seats)),
            "reducedSeatExposure": policy == "fallback",
            "matches": qual_matches,
        },
        "qualificationResults": qual_results,
        # SPEC-GAP: The seam requires missing/duplicate diagnostics but does
        # not name them. These are proposed adapter error codes.
        "invalidQualification": {
            "missing": {"expectedRejectionCode": "MISSING_MATCH_RESULT", "removeIndex": 0},
            "duplicate": {"expectedRejectionCode": "DUPLICATE_MATCH_RESULT",
                          "replaceIndex": 1, "copyIndex": 0},
        },
        "finalists": finalists,
        "finalRoster": roster,
        "final": {"matches": final_matches},
        "finalMatrix": final_matrix,
        "scheduleManifest": schedule_manifest,
        "digests": {
            "seasonManifestSha256": typed_digest("SEASON_MANIFEST", season_manifest),
            "scheduleManifestSha256": typed_digest("SCHEDULE_MANIFEST", schedule_manifest),
            "finalRosterKeccak256": keccak256(final_roster_abi(roster, registry)).hex(),
            "finalMatrixSha256": typed_digest("SCHEDULE_MANIFEST", final_matrix),
        },
        "totalMatches": len(qual_matches) + len(final_matches),
        "finalCases": [
            final_case(finalists, baselines, final_matches, "shared rank"),
            final_case(finalists, baselines, final_matches, "secondary keys"),
            final_case(four, baselines, final_schedule(four, baselines), "four Participants"),
        ],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--check-vectors", action="store_true")
    args = parser.parse_args()
    check_vectors()
    if args.check_vectors:
        return
    output = Path(__file__).resolve().parents[1]
    mismatches = []
    for policy, evaluated_seats in POLICIES.items():
        path = output / f"{policy}.json"
        data = (json.dumps(season(policy, evaluated_seats), separators=(",", ":")) + "\n").encode("utf-8")
        if args.check:
            if not path.is_file() or path.read_bytes() != data:
                mismatches.append(f"{path.name}: fixture differs from generator")
                continue
        else:
            path.write_bytes(data)
        print(f"{path.name}: {'verified' if args.check else 'generated'}")
    if mismatches:
        parser.exit(1, "\n".join(mismatches) + "\n")


if __name__ == "__main__":
    main()
