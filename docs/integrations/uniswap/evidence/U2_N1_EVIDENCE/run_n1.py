"""Run the N1 qualification sequence without overlapping Cargo or Foundry commands."""
from collections import Counter
from datetime import datetime
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

EVIDENCE = Path(__file__).resolve().parent
ROOT = EVIDENCE.parents[4]
PROJECT = ROOT / "contracts/uniswap-v4"
MARKET = PROJECT / "market-settlement"
LIVE_EVIDENCE = EVIDENCE.parent / "U2_C4B_evidence"
TEST = "c4b2::live_recovery_reopens_every_interruption_boundary_without_resettling"
CARGO = ["cargo", "test", "--offline", "--locked"]
GATE = ["powershell.exe", "-NoProfile", "-File", str(MARKET / "verify-live.ps1")]
EXACT = CARGO + ["--test", "anvil_live", TEST, "--", "--exact", "--nocapture", "--test-threads=1"]
FORGE_FMT = ["C:/Users/avane/.foundry/bin/forge.exe", "fmt", "--check"]
ENV = dict(os.environ, FOUNDRY_OFFLINE="true")
ENV.pop("U2_ALLOW_SKIP_LIVE", None)
ENV.pop("U2_FOUNDRY_BIN", None)
SUMMARY = EVIDENCE / "summary.json"
RESULTS = {"runnerPid": os.getpid(), "runs": [], "cpuLoad": []}

WORKER = """
import hashlib, json, os, sys, time
from pathlib import Path
stop, ready = map(Path, sys.argv[1:])
start = time.process_time()
value = b"N1-only local CPU load"
ready.write_text(str(os.getpid()))
rounds = 0
while not stop.exists():
    for _ in range(4096):
        value = hashlib.sha256(value).digest()
    rounds += 4096
print(json.dumps({"pid": os.getpid(), "cpuSeconds": time.process_time()-start, "hashRounds": rounds}), flush=True)
"""

def save():
    SUMMARY.write_text(json.dumps(RESULTS, indent=2) + "\n", encoding="utf-8")

def nodes():
    return set(LIVE_EVIDENCE.glob("run-*/*/anvil-process.json"))

def run(label, command, cwd):
    before = nodes()
    log_path = EVIDENCE / f"{label}.log"
    start = datetime.now().isoformat(timespec="seconds")
    clock = time.monotonic()
    with log_path.open("wb") as log:
        child = subprocess.Popen(command, cwd=cwd, env=ENV, stdout=log, stderr=subprocess.STDOUT)
        print(f"{label} started (PID {child.pid}, {start})", flush=True)
        code = child.wait()
    body = log_path.read_text(encoding="utf-8", errors="replace")
    count = Counter()
    if label.startswith("gate-"):
        for state, amount in re.findall(r"^(EXECUTED_AND_PASSED|EXPLICITLY_SKIPPED|ENVIRONMENT_UNAVAILABLE|FAILED)=(\d+)\s*$", body, re.M):
            count[state] = int(amount)
    for row in re.findall(r"^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored", body, re.M):
        for state, amount in zip(("passed", "failed", "ignored"), row):
            count[state] += int(amount)
    anvil = []
    for path in sorted(nodes()-before):
        data = json.loads(path.read_text(encoding="utf-8"))
        anvil.append({**data, "testBinaryPid": int(path.parents[1].name[4:]),
                      "evidence": path.relative_to(ROOT).as_posix()})
    entry = {"name": label, "cwd": str(cwd.relative_to(ROOT)), "command": command,
             "pid": child.pid, "exit": code, "counts": dict(count), "started": start,
             "seconds": round(time.monotonic()-clock, 2), "log": log_path.name, "anvil": anvil}
    RESULTS["runs"].append(entry)
    save()
    print(f"{label} exit {code}, {dict(count)}, {entry['seconds']}s, Anvil PIDs {[p['pid'] for p in anvil]}", flush=True)
    if code:
        print(f"Stopped sequence at {label}; inspect {log_path}", flush=True)
        raise SystemExit(code)
    if label.startswith("gate-") and (not count["EXECUTED_AND_PASSED"]
            or any(count[key] for key in ("EXPLICITLY_SKIPPED", "ENVIRONMENT_UNAVAILABLE", "FAILED"))):
        raise RuntimeError(f"invalid live qualification outcome: {entry}")
    if label.startswith("isolated-") and (count["passed"] != 1 or "NON-PASS" in body):
        raise RuntimeError(f"isolated live case did not execute: {entry}")

def under_cpu_load():
    workers = []
    stop = EVIDENCE / f"cpu-stop-{os.getpid()}.flag"
    amount = max(1, min(9, (os.cpu_count() or 2) - 2))
    try:
        for index in range(1, amount + 1):
            ready = EVIDENCE / f"cpu-ready-{os.getpid()}-{index}.pid"
            path = EVIDENCE / f"cpu-worker-{index:02}.log"
            with path.open("wb") as log:
                child = subprocess.Popen([sys.executable, "-c", WORKER, str(stop), str(ready)],
                                         stdout=log, stderr=subprocess.STDOUT)
            record = {"pid": child.pid, "log": path.name}
            workers.append((child, ready, record))
            RESULTS["cpuLoad"].append(record)
            save()
        limit = time.monotonic() + 15
        while not all(ready.exists() for _, ready, _ in workers):
            if time.monotonic() >= limit or any(child.poll() is not None for child, _, _ in workers):
                raise RuntimeError("CPU load workers did not all become ready")
            time.sleep(0.1)
        print(f"CPU workers ready: {[child.pid for child, _, _ in workers]}", flush=True)
        run("isolated-under-load", EXACT, MARKET)
    finally:
        if workers:
            stop.write_text("stop\n", encoding="ascii")
        for child, _, record in workers:
            try:
                code = child.wait(timeout=10)
            except subprocess.TimeoutExpired:
                child.terminate()
                record["terminatedOwnedChild"] = True
                code = child.wait(timeout=10)
            record["exit"] = code
            log = (EVIDENCE / record["log"]).read_text(encoding="utf-8", errors="replace").strip()
            if log and code == 0:
                record["measurement"] = json.loads(log)
        save()

def main():
    print(f"N1 runner PID {os.getpid()}", flush=True)
    save()
    for index in range(1,6):
        run(f"gate-{index:02}", GATE, ROOT)
    for index in range(1,6):
        run(f"isolated-{index:02}", EXACT, MARKET)
    under_cpu_load()
    run("market-settlement", CARGO, MARKET)
    run("identity-rs", CARGO, PROJECT / "identity-rs")
    run("forge-fmt", FORGE_FMT, PROJECT)

if __name__ == "__main__":
    main()
