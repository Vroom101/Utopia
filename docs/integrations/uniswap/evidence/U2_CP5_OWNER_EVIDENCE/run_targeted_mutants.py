"""Apply reviewer mutations in a fresh scratch copy and restore bytes after each run."""
import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import tempfile

EVIDENCE = Path(__file__).resolve().parent
ROOT = EVIDENCE.parents[4]
REVIEWER = Path("C:/Users/avane/AppData/Local/Temp/claude/s/038475676925/scratchpad/cp5_review/mutants.py")
RPC_TEST = "rpc_faults::live_mutation_receipt_guards_refuse_inconsistent_readbacks_and_unspent_nonce"
TESTS = {
    "M04": ("c4a", "mutation_m04_current_shock_position_must_follow_the_preceding_turn_before_signing"),
    "M08": ("anvil_live", RPC_TEST),
    "M09": ("anvil_live", RPC_TEST),
    "M10": ("anvil_live", RPC_TEST),
    "M11": ("anvil_live", RPC_TEST),
    "M12": ("c4a", "mutation_m12_final_reserve_drift_blocks_application_even_with_a_matching_receipt"),
    "M13": ("c4a", "mutation_m13_first_turn_reserves_must_match_binding_even_when_port_matches_engine"),
    "M14": ("c4a", "mutation_m14_verified_engine_start_rejects_an_altered_first_turn_request"),
    "M15": ("core_ops", "mutation_m15_a_valid_shock_event_after_a_swap_is_refused"),
    "M19": ("recovery", "mutation_m19_a_different_application_filename_for_this_turn_blocks_publication"),
    "M20": ("c4a", "mutation_m20_ordinal_drift_is_refused_before_preflight_or_signing"),
    "M21": ("anvil_live", RPC_TEST),
    "M27": ("anvil_live", RPC_TEST),
}


EXPECTED_FAILURE = {
    "M04": "unwrap_err()",
    "M08": "Calldata: Confirmed",
    "M09": "Deadline: Confirmed",
    "M10": "Ordinal: Confirmed",
    "M11": "Claims: Confirmed",
    "M12": "unwrap_err()",
    "M13": "unwrap_err()",
    "M14": "verified Engine state and event cursor",
    "M15": "DeriveError::OutOfOrderShock",
    "M19": "unwrap_err()",
    "M20": "custodian lastOrdinal",
    "M21": "no receipt and an unspent nonce leave this transaction executable",
    "M27": "ExtraBlockTransaction: Confirmed",
}


def copy_scratch():
    scratch = Path(tempfile.mkdtemp(prefix="u2-cp5-mut-"))
    directories = (
        ".cargo", "contracts/uniswap-v4", "crates/canonical-codec", "crates/economy-engine",
        "schemas", "fixtures/golden", "tests/schema/fixtures/retail/valid",
    )
    for rel in directories:
        shutil.copytree(ROOT / rel, scratch / rel, ignore=shutil.ignore_patterns(
            ".git", "target", "broadcast", "test-results", "oracle", "c4b-*.input.json", "c4b-*.output.json"
        ))
    for toolchain in ROOT.glob("rust-toolchain*"):
        shutil.copy2(toolchain, scratch / toolchain.name)
    rel = Path("docs/integrations/uniswap/U2_INTEGRATION_PARITY_REPORT.md")
    (scratch / rel).parent.mkdir(parents=True)
    shutil.copyfile(ROOT / rel, scratch / rel)
    return scratch


def sha(data):
    return hashlib.sha256(data).hexdigest()


def execute(mutant_id, crate, specs, env):
    rel, old, new = specs[mutant_id]
    harness, test = TESTS[mutant_id]
    command = ["cargo", "test", "--offline", "--locked", "--test", harness, test,
               "--", "--exact", "--nocapture"]
    path = crate / rel
    original = path.read_bytes()
    source = original.decode()
    if "\r\n" in source:
        old = old.replace("\n", "\r\n")
        new = new.replace("\n", "\r\n")
    if source.count(old) != 1:
        return {"id": mutant_id, "status": "NOT_RUN", "reason": f"source match count {source.count(old)}"}
    mutated = source.replace(old, new).encode()
    log = EVIDENCE / f"{mutant_id}-targeted.log"
    print(f"{mutant_id} {' '.join(command)}", flush=True)
    try:
        path.write_bytes(mutated)
        with log.open("wb") as output:
            process = subprocess.Popen(command, cwd=crate, env=env, stdout=output, stderr=subprocess.STDOUT)
            code = process.wait()
    finally:
        path.write_bytes(original)
        assert sha(path.read_bytes()) == sha(original)
    original_repo = ROOT / "contracts/uniswap-v4/market-settlement" / rel
    assert sha(original_repo.read_bytes()) == sha(original)
    detail = log.read_text(encoding="utf-8", errors="replace")
    if (code == 101 and f"test {test} ... FAILED" in detail
            and EXPECTED_FAILURE[mutant_id] in detail and "ENVIRONMENT_UNAVAILABLE" not in detail):
        status = "KILLED"
    elif code == 0 and f"test {test} ... ok" in detail and "NON-PASS" not in detail:
        status = "SURVIVED"
    else:
        status = "ERROR"
    return {
        "id": mutant_id, "status": status, "exit": code, "cargoPid": process.pid,
        "command": command, "test": test, "source": rel, "log": log.name,
        "sha256Before": sha(original), "sha256Mutant": sha(mutated),
        "sha256AfterRestore": sha(path.read_bytes()), "sha256Repository": sha(original_repo.read_bytes()),
    }


def main():
    scratch = copy_scratch()
    print(f"Scratch root: {scratch}; runner PID: {os.getpid()}", flush=True)
    crate = scratch / "contracts/uniswap-v4/market-settlement"
    specs = {mid: (rel, old, new) for mid, rel, old, new, _ in runpy.run_path(str(REVIEWER))["M"]}
    env = dict(os.environ, CARGO_TARGET_DIR=str(scratch / "target"), FOUNDRY_OFFLINE="true")
    env.pop("U2_ALLOW_SKIP_LIVE", None)
    env.pop("U2_FOUNDRY_BIN", None)
    results = []
    out = EVIDENCE / "targeted-mutants.json"
    for mutant_id in sys.argv[1:] or TESTS:
        entry = execute(mutant_id, crate, specs, env)
        results.append(entry)
        out.write_text(json.dumps({"scratch": str(scratch), "results": results}, indent=2) + "\n")
        print(f"{mutant_id} {entry['status']} exit={entry.get('exit')}", flush=True)
        if entry["status"] == "ERROR":
            print("Stopped this run. Inspect the exact command and error in its log.", flush=True)
            return 1
    return int(any(r["status"] != "KILLED" for r in results))


if __name__ == "__main__":
    sys.exit(main())
