"""Generate the Seam 1 fixture corpus with independent Python references."""

import argparse
from copy import deepcopy
import hashlib
import json
from pathlib import Path
import re
import struct

from Crypto.Hash import keccak
import rfc8785


GOLDEN = Path(__file__).resolve().parent.parent
ROOT = GOLDEN.parents[1]
DOCS = ROOT / "docs"
SCHEMA_FIXTURES = ROOT / "tests" / "schema" / "fixtures" / "valid"
VERSION = json.loads((ROOT / "schemas" / "common.schema.json").read_text(encoding="utf-8"))["$defs"]["version"]["const"]
INTERFACES = (DOCS / "SCHEMAS_AND_INTERFACES.md").read_text(encoding="utf-8")
RULESET = (DOCS / "RULESET.md").read_text(encoding="utf-8")
PATH_MAX, FILE_MAX, MIB_MAX = map(
    int, re.search(r"path ≤ (\d+) bytes, ≤ (\d+) files, archive ≤ (\d+) MiB", INTERFACES).groups()
)
ARCHIVE_MAX = MIB_MAX * 1024**2
BALANCE_BITS = int(re.search(r"Maximum balance: 2\^(\d+) − 1", RULESET)[1])
QUANTITY_MAX = int(re.search(r"Maximum resource quantity per Agent per resource: ([\d,]+)", RULESET)[1].replace(",", ""))


def domain_names(algorithm):
    domain_line = next(line for line in INTERFACES.splitlines() if line.startswith("Keccak domains:"))
    keccak_line, sha_line = domain_line.split(". SHA-256 domains", 1)
    return re.findall(r"\x60([A-Z_]+)\x60", keccak_line if algorithm == "keccak" else sha_line)


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON key")
        result[key] = value
    return result


def canonicalize(data):
    return rfc8785.dumps(json.loads(data.decode("utf-8"), object_pairs_hook=unique_object, parse_int=float))


def jcs_vectors():
    source = {
        "recursive-object-order-and-array-order": r' { "2":{"z":1,"a":0}, "10":[{"z":true,"a":null},false], "0":[] } ',
        "utf16-code-unit-order": r'{"\uffff":4,"\ue000":3,"\ud83d\ude00":2,"\u20ac":1,"a":0}',
        "escape-minimization-and-no-normalization": r'{"text":"\u0061\/\u000f\b\t\n\f\r\"\\\u00e9e\u0301"}',
        "binary64-serialization": '[333333333.33333329,-0,5e-324,1.7976931348623157e+308,1E-6,1e-7,1e20,1e21]',
        "top-level-string": r' "\u0061" ',
        "top-level-null": " null ",
    }
    invalid = {
        "duplicate-key": b'{"x":0,"x":1}',
        "duplicate-escaped-nested-key": br'{"outer":[{"a":0,"\u0061":1}]}',
        "invalid-utf8": b'{"x":"\xc3\x28"}',
        "lone-surrogate-value": br'{"x":"\ud800"}',
        "lone-surrogate-key": br'{"\udfff":0}',
        "overflow-to-infinity": b"1e400",
        "non-json-nan": b"NaN",
        "invalid-number": b"01",
        "trailing-data": b"null true",
    }
    for name, raw in invalid.items():
        try:
            canonicalize(raw)
        except ValueError:
            continue
        raise AssertionError(f"Python accepted invalid JCS input: {name}")
    return {
        "valid": [
            dict(name=name, inputHex=raw.encode().hex(), canonicalHex=canonicalize(raw.encode()).hex())
            for name, raw in source.items()
        ],
        "invalid": [
            dict(name=name, inputHex=raw.hex(), expectedErrorCode={
                "duplicate-key": "DUPLICATE_KEY",
                "duplicate-escaped-nested-key": "DUPLICATE_KEY",
                "invalid-utf8": "UTF8",
                "overflow-to-infinity": "NUMBER_RANGE",
                "non-json-nan": "JSON",
            }.get(name, "JSON"))
            for name, raw in invalid.items()
        ],
    }


def label(domain):
    return f"AGENTCAPITAL_{domain}_V1".encode()


def keccak256(payload):
    return keccak.new(digest_bits=256, data=payload).digest()


def abi_uint(value, bits):
    return int(value).to_bytes(bits // 8, "big").rjust(32, b"\0")


def abi_bytes32(value):
    raw = bytes.fromhex(value)
    if len(raw) != 32:
        raise ValueError("bytes32 length")
    return raw


def word_array(rows):
    return abi_uint(96, 256) + abi_uint(len(rows), 256) + b"".join(rows)


def roster_body(season_id, entries):
    return abi_uint(season_id, 64) + word_array([
        abi_uint(participant, 32) + abi_uint(slot, 8) + abi_uint(sequence, 64)
        + abi_bytes32(artifact) + abi_bytes32(source)
        for participant, slot, sequence, artifact, source in entries
    ])


def hex32(byte):
    return f"{byte:02x}" * 32


def roster_vectors():
    entries = [
        ["1", "0", "5", hex32(0xA1), hex32(0x11)],
        ["1", "2", "9007199254740993", hex32(0xA2), hex32(0x12)],
        ["2", "0", "6", hex32(0xA4), hex32(0x14)],
        ["4294967295", "1", "18446744073709551615", hex32(0xA3), hex32(0x13)],
    ]
    domain = keccak256(label("ROSTER"))
    valid = []
    for name, season_id, rows in [
        ("empty-tuple-array", "0", []),
        ("ordered-roster-with-width-boundaries", "18446744073709551615", entries),
    ]:
        abi = domain + roster_body(season_id, rows)
        valid.append(dict(name=name, seasonId=season_id, entries=rows, abiHex=abi.hex(), digestHex=keccak256(abi).hex()))
    roster_fields = ("participantId", "slot", "submissionSeq", "artifactSha256", "sourceManifestSha256")
    valid[1]["roster"] = dict(schemaVersion=VERSION, entries=[dict(zip(roster_fields, row)) for row in entries])
    invalid = [dict(name="season-id-u64-overflow", seasonId="18446744073709551616", entries=[],
                    expectedErrorCode="INTEGER_RANGE")]
    for name, index, value in [
        ("participant-u32-overflow", 0, "4294967296"),
        ("participant-u32-underflow", 0, "-1"),
        ("slot-u8-overflow", 1, "256"),
        ("sequence-u64-overflow", 2, "18446744073709551616"),
        ("short-artifact-digest", 3, "ab" * 31),
        ("long-source-digest", 4, "ab" * 33),
    ]:
        entry = entries[0].copy()
        entry[index] = value
        code = "DIGEST_LENGTH" if index in (3, 4) else "INTEGER_RANGE"
        invalid.append(dict(name=name, seasonId="1", entries=[entry], expectedErrorCode=code))
    return dict(valid=valid, invalid=invalid)


def sha_vector(name, domain, body, **fields):
    preimage = label(domain) + b"\0" + body
    return dict(name=name, domain=domain, domainUtf8=label(domain).decode(),
                preimageHex=preimage.hex(), digestHex=hashlib.sha256(preimage).hexdigest(), **fields)


def schema_example(name):
    return json.loads((SCHEMA_FIXTURES / f"{name}.json").read_text(encoding="utf-8"))


def final_roster_vectors(season_id, baseline_set, finalist):
    roster = dict(schemaVersion=VERSION, seasonId=season_id, entrants=[
        dict(kind="0", participantId=finalist[0], slot=finalist[1], artifactSha256=finalist[3]),
        *deepcopy(baseline_set["baselines"]),
    ])
    invalid = []
    for name, code, index, field, value in [
        ("missing-season-id", "SCHEMA", None, "seasonId", None),
        ("participant-uses-baseline-sentinel", "SCHEMA", 0, "participantId", "0"),
        ("baseline-participant-id", "SCHEMA", 1, "participantId", "1"),
        ("baseline-slot", "SCHEMA", 1, "slot", "1"),
        ("baseline-identifier-mismatch", "BASELINE_IDENTITY_MISMATCH", 1, "baselineId", "Manufacturer"),
        ("baseline-artifact-mismatch", "BASELINE_IDENTITY_MISMATCH", 1, "artifactSha256", hex32(0xFE)),
    ]:
        changed = deepcopy(roster)
        if index is None:
            del changed[field]
        else:
            changed["entrants"][index][field] = value
        invalid.append(dict(name=name, roster=changed, baselineSet=baseline_set, expectedErrorCode=code))
    return roster, invalid


def seeds_and_domains(roster, archive, build_source):
    sha_json = []
    invalid_typed = []

    def typed(name, domain, schema, value):
        body = rfc8785.dumps(value)
        v = sha_vector(name, domain, body, schema=schema, canonicalHex=body.hex())
        sha_json.append(v)
        return v["digestHex"]

    def invalid(name, domain, schema, value, code):
        invalid_typed.append(dict(name=name, domain=domain, schema=schema,
                                  inputHex=rfc8785.dumps(value).hex(), expectedErrorCode=code))

    ruleset = typed("RULESET", "RULESET", "ruleset", schema_example("ruleset--candidate"))
    report = schema_example("calibration-report--not-run")
    report["rulesetSha256"] = ruleset
    report["baselineArtifactSha256"] = [row["artifactSha256"] for row in report["calibrationBaselines"]]
    report["seedSetSha256"] = []
    seed_schema = "calibration-seed-set"
    seed_domain = "CALIBRATION_SEED_SET"
    for suite, legacy, fixture in [("DEVELOPMENT", "dev", "numeric-order"), ("HELD_OUT", "heldout", "held-out")]:
        seed_set = schema_example(f"{seed_schema}--{fixture}")
        seed_hash = typed(f"{seed_domain}_{suite}", seed_domain, seed_schema, seed_set)
        report[legacy + "Epoch"] = seed_set["calibrationEpoch"]
        report[legacy + "SeedSetSha256"] = seed_hash
        report["seedSetSha256"].append(dict(
            calibrationSuiteId=seed_set["calibrationSuiteId"], calibrationEpoch=seed_set["calibrationEpoch"],
            seedSetSha256=seed_hash,
        ))
        if suite == "DEVELOPMENT":
            first, second = seed_set["scenarios"]
            invalid("seed-set-shuffled", seed_domain, seed_schema, dict(seed_set, scenarios=[second, first]),
                    "SEED_SET_ORDER")
            invalid("seed-set-duplicate-index", seed_domain, seed_schema,
                    dict(seed_set, scenarios=[first, dict(second, scenarioIndex=first["scenarioIndex"])]),
                    "SEED_SET_ORDER")
    calibration = typed("CALIBRATION_REPORT", "CALIBRATION_REPORT", "calibration-report", report)
    runtime = typed("RUNTIME_CONFIGURATION", "RUNTIME_CONFIGURATION", "runtime-configuration",
                    schema_example("runtime-configuration--versioned"))
    policy = typed("SCHEDULE_POLICY", "SCHEDULE_POLICY", "schedule-policy",
                   schema_example("schedule-policy--exhibition"))
    baseline_set = schema_example("baseline-set--declared")
    typed("BASELINE_SET_SCHEMA_REFERENCE", "BASELINE_SET", "baseline-set", baseline_set)
    baseline_set["baselines"][0]["artifactSha256"] = archive["digestHex"]
    baseline_digest = typed("BASELINE_SET", "BASELINE_SET", "baseline-set", baseline_set)
    duplicate = deepcopy(baseline_set)
    duplicate["baselines"][1]["artifactSha256"] = duplicate["baselines"][0]["artifactSha256"]
    invalid("duplicate-baseline-artifact", "BASELINE_SET", "baseline-set", duplicate, "DUPLICATE_BASELINE_ARTIFACT")
    hashes = {}

    def commit(domain, body):
        prefix = keccak256(label(domain))
        abi = prefix + body
        digest = keccak256(abi)
        hashes.setdefault(domain, dict(name=domain, domain=domain, domainUtf8=label(domain).decode(),
                                       domainHex=prefix.hex(), abiHex=abi.hex(), digestHex=digest.hex()))
        return digest.hex()

    def derive(name, season, block_hash, stage, scenario_index, tier, match_index, seat):
        commitment = commit(
            "SEASON",
            abi_uint(season["chainId"], 256) + bytes.fromhex(season["registryAddress"]).rjust(32, b"\0")
            + abi_uint(season["seasonId"], 64) + abi_uint(season["mode"], 8)
            + b"".join(abi_bytes32(season[key]) for key in (
                "rulesetSha256", "calibrationReportSha256", "rosterKeccak256", "schedulePolicySha256", "baselineSetSha256"
            )) + abi_uint(season["targetBlock"], 64),
        )
        master = commit("MASTER_SEED", abi_bytes32(commitment) + abi_bytes32(block_hash))
        scenario = commit("SCENARIO", abi_bytes32(master) + abi_uint(stage, 8) + abi_uint(scenario_index, 32))
        match = commit("MATCH", abi_bytes32(scenario) + abi_uint(tier, 8) + abi_uint(match_index, 32))
        agent = commit("AGENT_SEED", abi_bytes32(match) + abi_uint(seat, 8))
        return dict(name=name, season=season, targetBlockHash=block_hash,
                    scenario=dict(stage=str(stage), scenarioIndex=str(scenario_index)),
                    match=dict(tierId=str(tier), matchIndex=str(match_index)), agent=dict(seatId=str(seat)),
                    seasonCommitment=commitment, masterSeed=master, scenarioSeed=scenario, matchSeed=match, agentSeed=agent)

    entries = roster["valid"][1]["entries"]
    roster_hash = commit("ROSTER", roster_body("18446744073709551615", entries))
    season = dict(chainId="11155111", registryAddress="00112233445566778899aabbccddeeff00112233",
                  seasonId="18446744073709551615", mode="1", rulesetSha256=ruleset,
                  calibrationReportSha256=calibration, rosterKeccak256=roster_hash,
                  schedulePolicySha256=policy, baselineSetSha256=baseline_digest, targetBlock="9007199254740993")
    first_chain = derive("exhibition-qualification", season, hex32(0x66), 0, 0, 0, 0, 0)
    second_chain = derive(
        "ranked-final-width-boundaries",
        dict(season, mode="0", chainId=str(2**256 - 1), targetBlock=str(2**64 - 1)),
        hex32(0x67), 1, 0xFFFFFFFF, 2, 0xFFFFFFFF, 5,
    )
    season_manifest = schema_example("season-manifest--commitment-inputs")
    season_manifest.update(season, targetBlockHash=first_chain["targetBlockHash"],
                           seasonCommitmentKeccak256=first_chain["seasonCommitment"],
                           masterSeed=first_chain["masterSeed"])
    typed("SEASON_MANIFEST", "SEASON_MANIFEST", "season-manifest", season_manifest)

    final_roster, invalid_final_rosters = final_roster_vectors(season["seasonId"], baseline_set, entries[0])
    final_roster_hash = commit("FINAL_ROSTER", abi_uint(final_roster["seasonId"], 64) + word_array([
        abi_uint(row["kind"], 8) + abi_uint(row["participantId"], 32) + abi_uint(row["slot"], 8)
        + abi_bytes32(row["artifactSha256"]) for row in final_roster["entrants"]
    ]))
    final_rosters = dict(valid=[dict(name="final-roster-with-versioned-baseline-set", roster=final_roster,
                                   baselineSet=baseline_set, abiHex=hashes["FINAL_ROSTER"]["abiHex"],
                                   digestHex=final_roster_hash)], invalid=invalid_final_rosters)
    scenario = abi_bytes32(first_chain["scenarioSeed"])
    baseline = baseline_set["baselines"][0]
    first_chain["baseline"] = dict(baseline, tierId="2", seatId="5")
    first_chain["baselineSeed"] = commit(
        "BASELINE_SEED", scenario + abi_uint(2, 8) + abi_uint(5, 8) + abi_bytes32(baseline["artifactSha256"]),
    )
    commit("RNG", scenario + abi_uint(7, 8) + abi_uint(60, 16) + abi_uint(0xFFFFFFFF, 32))
    commit("CAL_DEV", abi_uint(0xFFFFFFFF, 32))
    commit("CAL_HELDOUT", abi_bytes32(season["rulesetSha256"]) + abi_uint(1, 32))
    raw_files, genesis, events, invalid_provenance = result_and_event_vectors(
        typed, invalid, commit, season_manifest, policy, runtime, final_roster_hash,
        final_roster, roster["valid"][1]["roster"]["entries"], build_source,
    )
    drain = next(v for v in events if v["name"] == "drain-shock")
    lowercase_shock = json.loads(bytes.fromhex(drain["canonicalHex"]))
    lowercase_shock["payload"]["direction"] = "drain"
    invalid_events = [dict(name="lowercase-shock-direction", previousHash=drain["previousHash"],
                           inputHex=rfc8785.dumps(lowercase_shock).hex(), expectedErrorCode="SCHEMA")]
    artifact = dict(name=archive["name"], archive=archive["archive"], digestHex=archive["digestHex"])
    return dict(valid=[first_chain, second_chain]), final_rosters, dict(
        sha256Json=sha_json, invalidTyped=invalid_typed, sha256EventGenesis=[genesis], sha256Event=events,
        invalidEvent=invalid_events, sha256Artifact=[artifact], sha256Raw=raw_files,
        invalidProvenance=invalid_provenance,
        keccak=[hashes[domain] for domain in domain_names("keccak")],
    )


def result_and_event_vectors(typed, invalid, commit, season, policy, runtime, final_roster_hash,
                             final_roster, roster, build_source):
    season_id = season["seasonId"]
    finalist = final_roster["entrants"][0]
    finalist_sequence = next(
        row["submissionSeq"] for row in roster
        if (row["participantId"], row["slot"]) == (finalist["participantId"], finalist["slot"])
    )
    state = schema_example("game-state--genesis")
    state_hash = typed("STATE", "STATE", "game-state", state)
    invalid("genesis-next-job-id-not-one", "STATE", "game-state", dict(state, nextJobId="2"), "SCHEMA")
    record = dict(state, turn="1", phase="RECORD")
    typed("STATE_RECORD", "STATE", "game-state", record)
    record_hash = typed("STATE_NEXT_JOB_ID", "STATE", "game-state", dict(record, nextJobId="2"))
    issued = schema_example("observation-sidecar--ordered")["observations"][0]
    observation = issued["observation"]
    observation_hash = typed("OBSERVATION", "OBSERVATION", "observation", observation)
    for name, field, value in [
        ("CASH", "cashMgc", str(int(observation["cashMgc"]) - 1)),
        ("INVENTORY", "inventory", dict(observation["inventory"], RAW="1")),
        ("JOBS", "jobs", [dict(id="1", owner=issued["seatId"], role="Producer", quantity="1",
                               inputsConsumed=dict(RAW="0", PART="0"), gcSpentMgc="0",
                               startTurn="1", completionTurn="2")]),
        ("REMAINING_ATTEMPTS", "remainingAttempts", str(int(observation["remainingAttempts"]) - 1)),
    ]:
        typed(f"OBSERVATION_{name}", "OBSERVATION", "observation", {**observation, field: value})

    schedule = schema_example("schedule-manifest--planned-match")
    schedule.update(seasonId=season_id, schedulePolicySha256=policy,
                    schedulePolicyHashDomain=label("SCHEDULE_POLICY").decode())
    matrix = schema_example("final-matrix--scheduled-final")
    typed("FINAL_MATRIX_SCHEMA_REFERENCE", "SCHEDULE_MANIFEST", "final-matrix", matrix)
    matrix.update(seasonId=season_id)
    for planned in schedule["matches"] + matrix["matches"]:
        scenario_seed = commit("SCENARIO", abi_bytes32(season["masterSeed"])
                               + abi_uint(planned["stage"], 8) + abi_uint(planned["scenarioIndex"], 32))
        match_seed = commit("MATCH", abi_bytes32(scenario_seed)
                            + abi_uint(planned["tierId"], 8) + abi_uint(planned["matchIndex"], 32))
        planned.update(scenarioSeed=scenario_seed, matchSeed=match_seed)
        seats = []
        for seat_id, entrant in enumerate(final_roster["entrants"]):
            seat = dict(entrant, seatId=str(seat_id), agentSeed=commit(
                "AGENT_SEED", abi_bytes32(match_seed) + abi_uint(seat_id, 8),
            ))
            if entrant["kind"] == "0":
                seat["submissionSeq"] = finalist_sequence
            else:
                seat["baselineSeed"] = commit(
                    "BASELINE_SEED", abi_bytes32(scenario_seed) + abi_uint(planned["tierId"], 8)
                    + abi_uint(seat_id, 8) + abi_bytes32(entrant["artifactSha256"]),
                )
            seats.append(seat)
        planned["seats"] = seats
    typed("SCHEDULE_MANIFEST", "SCHEDULE_MANIFEST", "schedule-manifest", schedule)
    matrix_hash = typed("FINAL_MATRIX", "SCHEDULE_MANIFEST", "final-matrix", matrix)
    old_matrix = dict(matrix, schedulePolicySha256=policy)
    wrong_stage = deepcopy(matrix)
    wrong_stage["matches"][0]["stage"] = "0"
    invalid("final-matrix-policy-field", "SCHEDULE_MANIFEST", "final-matrix", old_matrix, "SCHEMA")
    invalid("final-matrix-qualification-stage", "SCHEDULE_MANIFEST", "final-matrix", wrong_stage, "SCHEMA")
    match = schema_example("match-manifest--six-seats")
    match.update(schedule["matches"][0], seasonId=season_id, rulesetSha256=season["rulesetSha256"],
                 genesisStateSha256=state_hash, runtimeConfigurationSha256=runtime)
    match_hash = typed("MATCH_MANIFEST", "MATCH_MANIFEST", "match-manifest", match)
    genesis = sha_vector("match-genesis", "EVENT_GENESIS", bytes.fromhex(match_hash),
                         matchManifestSha256=match_hash)
    start_event = schema_example("match-trace--event")["event"]
    start_event["payload"]["genesisStateSha256"] = state_hash
    events = []
    previous = genesis["digestHex"]
    for name, event in [
        ("first-event", start_event),
        ("observation-issued", dict(schemaVersion=VERSION, type="OBSERVATION_ISSUED", turn=issued["turn"],
                                    payload=dict(seat=issued["seatId"], observationSha256=observation_hash))),
        ("turn-state-digest", dict(schemaVersion=VERSION, type="TURN_STATE_DIGEST", turn="1",
                                  payload=dict(stateSha256=record_hash))),
        ("drain-shock", dict(schema_example("event--drain-shock"), turn="2")),
        ("inject-shock", dict(schema_example("event--inject-shock"), turn="3")),
    ]:
        event_bytes = rfc8785.dumps(dict(event, sequence=str(len(events) + 1)))
        link = sha_vector(name, "EVENT", bytes.fromhex(previous) + event_bytes,
                          previousHash=previous, canonicalHex=event_bytes.hex())
        events.append(link)
        previous = link["digestHex"]

    def score(constrained, standard, expanded, attempts):
        scores = dict(Constrained=constrained, Standard=standard, Expanded=expanded)
        return dict(tierScores={tier: str(points) for tier, points in scores.items()},
                    stageScore=str(sum(scores.values())), worstTier=str(min(scores.values())),
                    toolAttempts=str(attempts))

    ranking = []
    # The first two keys tie on score, worst tier and attempts despite distinct sequences.
    for row, rank, scores in zip(roster, ("1", "1", "3", "4"),
                                 ((9, -1, 0, 4), (0, 9, -1, 4), (9, -2, 1, 1), (9, -2, 1, 2)), strict=True):
        ranking.append(dict(kind="0", participantId=row["participantId"], slot=row["slot"],
                            submissionSeq=row["submissionSeq"], artifactSha256=row["artifactSha256"],
                            rank=rank, **score(*scores)))
    qualification = dict(schemaVersion=VERSION, seasonId=season_id, stage="0", rankings=ranking)
    qualification_hash = typed("QUALIFICATION_RESULT", "STAGE_RESULT", "stage-result", qualification)
    final = dict(schemaVersion=VERSION, seasonId=season_id, stage="1", rankings=[
        dict(finalist, submissionSeq=finalist_sequence, rank="1", **score(0, 0, 0, 1)),
        *[dict(row, **score(1, 1, 1, 0)) for row in final_roster["entrants"][1:]],
    ])
    final_hash = typed("FINAL_STAGE_RESULT", "STAGE_RESULT", "stage-result", final)
    result = dict(schemaVersion=VERSION, seasonId=season_id, qualificationResultSha256=qualification_hash,
                  finalRosterKeccak256=final_roster_hash, finalMatrixSha256=matrix_hash, finalResultSha256=final_hash)
    typed("RESULT_MANIFEST", "RESULT_MANIFEST", "result-manifest", result)

    raw_files = []

    def raw_entry(name, content, path=None):
        digest = hashlib.sha256(content).hexdigest()
        vector = dict(name=name, content=blob(content), digestHex=digest)
        if path is not None:
            vector["path"] = path
        raw_files.append(vector)
        return dict(path=path, sha256=digest)

    def file_entry(name, path, value):
        return raw_entry(name, rfc8785.dumps(value) + b"\n", path)

    raw_entry("raw-file-schema-reference", b"{}\n")
    raw_entry("provenance-file-schema-reference", (SCHEMA_FIXTURES / "native-build-provenance--declared.json").read_bytes())
    artifact_entry = raw_entry("native-source-artifact", expand(build_source["archive"]), "build/source.acar1")
    executable_entry = raw_entry("native-executable-file", b"\x00\x80\xffsynthetic-executable\n", "build/agent.bin")
    lock_entry = raw_entry("native-cargo-lock", expand(build_source["decodedEntries"][0]["content"]), "build/Cargo.lock")
    provenance = schema_example("native-build-provenance--declared")
    provenance.update(sourceArtifactSha256=artifact_entry["sha256"], executableSha256=executable_entry["sha256"],
                      cargoLockSha256=lock_entry["sha256"], runtimeConfigurationSha256=runtime, entrypoint="agent.bin")
    provenance_entry = file_entry("native-build-provenance-file", "build/native-build-provenance.json", provenance)
    external_references = [
        dict(kind="SOURCE_MANIFEST", algorithm="SHA-256", sha256=provenance["sourceManifestSha256"],
             availability="NOT_SUPPLIED", contentVerification="NOT_VERIFIED"),
        dict(kind="NATIVE_EXECUTABLE", algorithm="SHA-256", **executable_entry,
             availability="SUPPLIED", contentVerification="NOT_VERIFIED"),
    ]

    config = season["config"]
    target = int(season["targetBlock"])
    frozen_block = target - int(config["targetDistanceBlocks"])
    registered_at = str(int(config["registrationDeadline"]) - 1)
    submitted_at = str(int(config["submissionDeadline"]) - 1)
    receipts = dict(
        schemaVersion=VERSION, season=season, roster=roster,
        frozenBlock=str(frozen_block), seedFinalizedBlock=str(target + 1),
        qualificationStartedBlock=str(target + 1 + int(config["confirmDepth"])),
        qualificationStartedAt=str(int(config["submissionDeadline"]) + 1),
        registrations=[
            dict(participantId=participant, blockNumber=str(frozen_block - 2), timestamp=registered_at)
            for participant in dict.fromkeys(row["participantId"] for row in roster)
        ],
        submissions=[
            dict(participantId=row["participantId"], slot=row["slot"],
                 blockNumber=str(frozen_block - 1), timestamp=submitted_at)
            for row in roster
        ],
    )
    receipts_entry = file_entry("receipts-file", "chain/receipts.json", receipts)
    qualification_entry = file_entry("qualification-result-file", "stages/qualification-result.json", qualification)
    snapshot = dict(schemaVersion=VERSION, externalReferences=external_references, files=sorted(
        [artifact_entry, executable_entry, lock_entry, provenance_entry, receipts_entry, qualification_entry],
        key=lambda row: row["path"].encode(),
    ))
    missing_path = deepcopy(snapshot)
    del missing_path["externalReferences"][1]["path"]
    invalid("supplied-external-evidence-without-path", "EVIDENCE_MANIFEST", "evidence-manifest", missing_path, "SCHEMA")
    unsupplied_verified = deepcopy(snapshot)
    unsupplied_verified["externalReferences"][0]["contentVerification"] = "VERIFIED"
    invalid("unsupplied-external-evidence-claims-verification", "EVIDENCE_MANIFEST", "evidence-manifest",
            unsupplied_verified, "SCHEMA")
    typed("QUALIFICATION_EVIDENCE", "EVIDENCE_MANIFEST", "evidence-manifest", snapshot)
    evidence_entries = [
        file_entry("qualification-evidence-file", "stages/qualification-evidence-manifest.json", snapshot),
        file_entry("result-manifest-file", "stages/result-manifest.json", result),
        *snapshot["files"],
    ]
    typed("EVIDENCE_MANIFEST", "EVIDENCE_MANIFEST", "evidence-manifest",
          dict(schemaVersion=VERSION, externalReferences=external_references,
               files=sorted(evidence_entries, key=lambda row: row["path"].encode())))

    failed = dict(provenance, buildOutcome="FAILED",
                  failureReason=dict(code="COMPILE_ERROR", detail="Compilation rejected a type mismatch"))
    del failed["executableSha256"]
    log_entry = raw_entry("native-failed-build-log", b"error: type mismatch\r\nbuild aborted\n",
                          "build/failed-with-log/build.log")
    for variant, attempted, extra_entries in [
        ("without-log", failed, []),
        ("with-log", dict(failed, buildLogSha256=log_entry["sha256"]), [log_entry]),
    ]:
        failed_entry = file_entry(f"native-failed-build-provenance-{variant}",
                                  f"build/failed-{variant}/native-build-provenance.json", attempted)
        files = sorted([artifact_entry, lock_entry, failed_entry, *extra_entries], key=lambda row: row["path"].encode())
        typed(f"EVIDENCE_FAILED_BUILD_{variant.upper().replace('-', '_')}", "EVIDENCE_MANIFEST", "evidence-manifest",
              dict(schemaVersion=VERSION, files=files, externalReferences=external_references[:1]))

    invalid_provenance = [
        dict(name=f"failed-build-with-{name}", expectedErrorCode="SCHEMA",
             inputHex=(rfc8785.dumps(dict(failed, executableSha256=digest)) + b"\n").hex())
        for name, digest in [("executable-digest", executable_entry["sha256"]), ("zero-executable-digest", "00" * 32)]
    ]
    return raw_files, genesis, events, invalid_provenance


def blob(raw=b"", zero_bytes=0):
    return {"hex": raw.hex(), **({"zeroBytes": zero_bytes} if zero_bytes else {})}


def expand(data):
    return bytes.fromhex(data["hex"]) + bytes(data.get("zeroBytes", 0))


def file(path, mode=0, raw=b"", zero_bytes=0):
    return dict(path=path, mode=mode, content=blob(raw, zero_bytes))


def wire_entry(path, mode=0, body=b"", length=None):
    return struct.pack(">H", len(path)) + path + struct.pack(">BQ", mode, len(body) if length is None else length) + body


def header(count):
    return struct.pack(">5sI", b"ACAR1", count)


def portable_path_rejections():
    yield "file-directory-prefix", ("a", "a/b.rs"), "PREFIX_COLLISION"
    yield "case-insensitive", ("a.rs", "A.rs"), "CASE_COLLISION"
    yield "case-insensitive-directory", ("Src/a.rs", "src/b.rs"), "CASE_COLLISION"
    yield "case-insensitive-file-directory-prefix", ("a", "A/b.rs"), "PREFIX_COLLISION"
    yield "empty-segment", ("src//main.rs",), "EMPTY_SEGMENT"
    yield "trailing-slash", ("src/main.rs/",), "EMPTY_SEGMENT"
    yield "trailing-dot-collision", ("a.", "a"), "TRAILING_DOT"
    yield "nested-trailing-dot-collision", ("a/b.", "a/b"), "TRAILING_DOT"
    yield "directory-trailing-dot", ("src./main.rs",), "TRAILING_DOT"
    yield "trailing-space-collision", ("a ", "a"), "TRAILING_SPACE"
    yield "nested-trailing-space-collision", ("a/b ", "a/b"), "TRAILING_SPACE"
    yield "directory-trailing-space", ("src /main.rs",), "TRAILING_SPACE"
    for device in ("CON", "PRN", "AUX", "NUL", "COM1", "LPT1"):
        stem = device.lower()
        yield f"reserved-{stem}", (device,), "RESERVED_DEVICE"
        yield f"reserved-{stem}-extension", (f"{stem}.txt",), "RESERVED_DEVICE"
    yield "reserved-directory", ("src/CoM9.rs/main.rs",), "RESERVED_DEVICE"
    yield "reserved-lpt9", ("LpT9",), "RESERVED_DEVICE"


def acar_vectors():
    # SPEC-GAP: The count has no specified positive minimum. Zero is a valid
    # wire encoding. The candidate size cap applies to the entire archive.
    cases = [
        ("empty-archive", []),
        ("sort-modes-empty-and-binary-content", [
            file("src/z", 1, b"\x00\x80\xff"), file("a"), file("B", 0, b"hello\n"), file("src/Y", 1),
        ]),
        ("maximum-path-length", [file("x" * PATH_MAX)]),
        ("maximum-file-count", [file(f"dir/{i:03d}") for i in reversed(range(FILE_MAX))]),
        ("native-build-source", [file("Cargo.lock", raw=b"version = 4\n")]),
    ]
    max_body = ARCHIVE_MAX - len(header(1)) - len(wire_entry(b"z"))
    cases.append(("maximum-archive-size", [file("z", zero_bytes=max_body)]))
    cases.extend([
        ("portable-nested-siblings", [file(path) for path in ("src/z.rs", "src/lib/a.rs", "src/main.rs")]),
        ("portable-distinct-prefixes", [file(path) for path in ("ab/main.rs", "a", "src/a.rs", "lib/A.rs")]),
        ("portable-device-near-misses", [file(path) for path in ("nulled.txt", "COM0.rs", "LPT10/readme", ".config", "CON-tmp")]),
    ])
    valid = []
    for name, entries in cases:
        sorted_entries = sorted(entries, key=lambda record: record["path"].encode())
        if name == "maximum-archive-size":
            wire = blob(header(1) + wire_entry(b"z", length=max_body), max_body)
        else:
            wire = blob(header(len(entries)) + b"".join(
                wire_entry(record["path"].encode(), record["mode"], expand(record["content"]))
                for record in sorted_entries
            ))
        valid.append(dict(name=name, entries=entries, decodedEntries=sorted_entries, archive=wire,
                          digestHex=hashlib.sha256(expand(wire)).hexdigest()))

    invalid_decode = {}
    invalid_encode = {}
    paths = {
        "empty-path": b"", "absolute-path": b"/a", "dot-segment": b"x/./a", "parent-segment": b"x/../a",
        "backslash": b"a\\b", "null-byte": b"a\0b", "outside-portable-subset": "caf\u00e9".encode(),
        "path-too-long": b"x" * (PATH_MAX + 1),
    }
    for name, raw in paths.items():
        invalid_decode[name] = blob(header(1) + wire_entry(raw))
        invalid_encode[name] = [file(raw.decode())]
    for name, payload in {
        "invalid-path-utf8": header(1) + wire_entry(b"\xff"),
        "wrong-magic": b"BCAR1" + header(0)[5:],
        "truncated-count": header(0)[:-1],
        "truncated-entry": header(1) + b"\x00\x02a",
        "truncated-file-length": header(1) + wire_entry(b"a")[:-1],
        "truncated-content": header(1) + wire_entry(b"a", body=b"\xff", length=2),
        "trailing-byte": header(0) + b"\0",
        "duplicate-path": header(2) + wire_entry(b"a") * 2,
        "descending-paths": header(2) + wire_entry(b"z") + wire_entry(b"A"),
        "unknown-mode": header(1) + wire_entry(b"a", 2),
        "file-count-too-high": header(FILE_MAX + 1) + b"".join(
            wire_entry(f"dir/{i:03d}".encode()) for i in range(FILE_MAX + 1)
        ),
        "maximum-u32-file-count": header(2**32 - 1),
        "unsafe-js-content-length": header(1) + wire_entry(b"a", length=2**53 + 1),
        "maximum-u64-content-length": header(1) + wire_entry(b"a", length=2**64 - 1),
    }.items():
        invalid_decode[name] = blob(payload)
    invalid_decode["archive-one-byte-over-cap"] = blob(header(1) + wire_entry(b"z", length=max_body + 1), max_body + 1)
    invalid_encode.update({
        "duplicate-path": [file("a"), file("a")],
        "unknown-mode": [file("a", 2)],
        "file-count-too-high": [file(f"dir/{i:03d}") for i in range(FILE_MAX + 1)],
        "archive-one-byte-over-cap": [file("z", zero_bytes=max_body + 1)],
    })
    vectors = dict(
        valid=valid,
        invalidDecode=[dict(name=name, archive=archive, expectedErrorCode=archive_code(name))
                       for name, archive in invalid_decode.items()],
        invalidEncode=[dict(name=name, entries=entries, expectedErrorCode=archive_code(name))
                       for name, entries in invalid_encode.items()],
    )
    for name, paths, code in portable_path_rejections():
        name = f"portable-{name}"
        expected = dict(expectedErrorCode=f"ACAR_PATH_{code}")
        raw_paths = sorted(path.encode("ascii") for path in paths)
        archive = blob(header(len(paths)) + b"".join(wire_entry(path) for path in raw_paths))
        vectors["invalidDecode"].append(dict(name=name, archive=archive, **expected))
        entries = [file(path) for path in paths]
        vectors["invalidEncode"].append(dict(name=name, entries=entries, **expected))
        if len(entries) > 1:
            vectors["invalidEncode"].append(dict(name=f"{name}-reversed-input", entries=entries[::-1], **expected))
    return vectors


def archive_code(name):
    # SPEC-GAP: Proposed diagnostic names for ACAR1 validation.
    if name.startswith("truncated-") or name.endswith("-content-length"):
        return "ACAR_TRUNCATED"
    return {
        "invalid-path-utf8": "UTF8",
        "wrong-magic": "ACAR_MAGIC",
        "trailing-byte": "ACAR_TRAILING",
        "duplicate-path": "ACAR_DUPLICATE_PATH",
        "descending-paths": "ACAR_PATH_ORDER",
        "unknown-mode": "ACAR_MODE",
        "file-count-too-high": "ACAR_COUNT_LIMIT",
        "maximum-u32-file-count": "ACAR_COUNT_LIMIT",
        "archive-one-byte-over-cap": "ACAR_SIZE_LIMIT",
    }.get(name, "ACAR_PATH")


def arithmetic_vectors():
    valid, invalid = [], []
    ranges = {
        "uint8": (0, 2**8 - 1), "uint16": (0, 2**16 - 1), "uint32": (0, 2**32 - 1),
        "uint64": (0, 2**64 - 1), "uint128": (0, 2**128 - 1), "uint256": (0, 2**256 - 1),
        "int128": (-2**127, 2**127 - 1),
        "balance-mgc": (0, 2**BALANCE_BITS - 1), "resource-quantity": (0, QUANTITY_MAX),
    }
    for name, (low, high) in ranges.items():
        bounds = {"min": str(low), "max": str(high)}
        for suffix, value in [("min", low), ("max", high)]:
            valid.append(dict(name=f"{name}-{suffix}", input=str(value), expected=str(value), **bounds))
        for suffix, value in [("under", low - 1), ("over", high + 1)]:
            invalid.append(dict(name=f"{name}-{suffix}", input=str(value), expectedErrorCode="INTEGER_RANGE", **bounds))
    valid.append(dict(name="above-js-safe-integer", input="9007199254740993", expected="9007199254740993",
                      min="0", max=str(2**64 - 1)))
    for name, value in [
        ("negative-zero", "-0"), ("leading-zero", "01"), ("negative-leading-zero", "-01"),
        ("leading-plus", "+1"), ("exponent", "1e3"), ("decimal-point", "1.0"),
        ("leading-space", " 1"), ("final-newline", "1\n"), ("non-ascii-digit", "\u0661"), ("empty", ""),
        ("json-number", 1),
    ]:
        invalid.append(dict(name=name, input=value, min="-10", max="1000", expectedErrorCode="INTEGER_SYNTAX"))
    return dict(valid=valid, invalid=invalid)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare with the existing fixtures without writing")
    args = parser.parse_args()
    archives = acar_vectors()
    roster = roster_vectors()
    build_source = next(v for v in archives["valid"] if v["name"] == "native-build-source")
    seeds, final_roster, domains = seeds_and_domains(roster, archives["valid"][1], build_source)
    files = {
        "canonical-json": jcs_vectors(), "domains": domains, "roster": roster, "seeds": seeds, "final-roster": final_roster,
        "acar1": archives, "arithmetic": arithmetic_vectors(),
    }
    for name, data in files.items():
        for vectors in data.values():
            for vector in vectors:
                vector["schemaVersion"] = VERSION
        path = GOLDEN / f"{name}.json"
        serialized = json.dumps(data, indent=2, ensure_ascii=True) + "\n"
        if args.check:
            if path.read_bytes() != serialized.encode():
                raise SystemExit(f"Fixture differs: {path}")
        else:
            path.write_text(serialized, encoding="utf-8", newline="\n")
        print(f"{name}: {sum(map(len, data.values()))} vectors")


if __name__ == "__main__":
    main()
