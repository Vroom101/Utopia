"""Stage a bounded spectator package from a U3/U4 bundle and supplied U3 report."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import tempfile

from config import HASH, matches, parse_json, require

LABELS = {"execution": "EXECUTION_NOT_VERIFIED", "calibration": "UNCALIBRATED",
          "ranked": "RANKED_NOT_AUTHORIZED"}
PROFILE = "TRUSTED_LOCAL_RPC"
PROFILE_FIELDS = {"format": "utopia-contract-match/v1", "mode": "CONTRACT_BACKED_LOCAL",
                  "profile": PROFILE, "chainId": "31337", "labels": LABELS}
SMOKE_INDEX_SHA256 = "aba6469661dc83cb5294719bab0b61c7e299811bff7b81b661e5c94eb23ee0a5"
SMOKE_GENESIS = "0xa80833dac46d0e1e7944b02f9527caaee8c3f71bde1165b3cec425e60b52e841"
SMOKE_BINDING_DIGEST = "0x5b53155f36c3e532cd41f296ccf2c356ce3f44093a70ae4c2434c8712a5695a0"
PUBLIC = {"deployment/manifest.json", "replay/replay-viewer-input.json",
          "replay/contract-evidence-ref.json", "settlement/completion.json",
          "replay/calibration-report.json"}
PRIVATE = {"deployment/authorization.json", "deployment/input.json", "match/match-manifest.json",
           "match/ruleset.json", "match/trace.jsonl", "match/agent-inputs.json",
           "match/observations.json", "match/byte-counters.json", "match/seats.json",
           "schedule.json", "settlement/journal.jsonl", "settlement/operations.json",
           "settlement/turns.json", "runtime/timings.json", "runtime/gas.json",
           "parity/native-comparison.json"}
OPTIONAL_PRIVATE = {"anchor/anchor-ack.json", "anchor/stage1.json", "anchor/stage2.json"}
REQUIRED = (PUBLIC - {"replay/calibration-report.json"}) | PRIVATE
RESULT_KEYS = {"A_nativeReplay", "B_contractReconciliation", "C_chainEvidence"}
MAX_FILE = 32 * 1024 * 1024
MAX_TOTAL = 128 * 1024 * 1024
REPORT_PATH = "verification/report.json"
SECRET = {"privatekey", "privatekeys", "mnemonic", "mnemonics", "seedphrase", "rpckey", "rpcurl",
          "signerref", "apikey", "accesstoken", "bearertoken", "keystore", "password", "credential",
          "credentials", "rpcendpoint", "authorizationheader", "secret", "secrets"}
KINDS = ("completed", "smoke", "synthetic")


def sha(data):
    return hashlib.sha256(data).hexdigest()


def encoded(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=True).encode()


def bounded(root, relative, limit=MAX_FILE):
    target = root
    for component in relative.split("/"):
        target = target / component
        info = target.lstat()
        require(not target.is_symlink() and not getattr(info, "st_file_attributes", 0) & 0x400,
                "symlink or reparse point in evidence input")
    require(target.resolve().is_relative_to(root) and stat.S_ISREG(info.st_mode),
            "evidence path is outside the bundle or is not a regular file")
    with target.open("rb") as stream:
        data = stream.read(limit + 1)
    require(len(data) <= limit, "evidence file exceeds size limit")
    return data


def no_secrets(value):
    if isinstance(value, dict):
        for name, child in value.items():
            require(re.sub(r"[^a-z0-9]", "", name.lower()) not in SECRET,
                    "credential-like field in publication input")
            no_secrets(child)
    elif isinstance(value, list):
        for child in value:
            no_secrets(child)
    elif isinstance(value, str):
        require(not re.search(r"(-----BEGIN [A-Z ]*PRIVATE KEY-----|https?://[^/\s]+:[^/\s]+@)", value),
                "credential-like text in publication input")


def object_data(data):
    value = parse_json(data)
    require(isinstance(value, dict), "expected JSON object")
    return value


def transaction(value):
    require(matches(value, HASH) and int(value, 16) != 0, "malformed transaction reference")
    return value.lower()


def load_bundle(bundle):
    root = Path(bundle).resolve(strict=True)
    index_bytes = bounded(root, "bundle.json", 65536)
    index = object_data(index_bytes)
    require(all(index.get(k) == v for k, v in PROFILE_FIELDS.items()), "unsupported evidence profile")
    require(index.keys() == PROFILE_FIELDS.keys() | {"files"}, "unexpected evidence index fields")
    allowed = PUBLIC | PRIVATE | OPTIONAL_PRIVATE
    require(isinstance(index["files"], list) and len(index["files"]) <= len(allowed),
            "invalid evidence file index")
    seen, public = set(), {}
    operations = None
    total = 0
    for row in index["files"]:
        require(isinstance(row, dict) and row.keys() == {"path", "sha256", "bytes"}, "invalid index row")
        path = row["path"]
        require(isinstance(path, str) and path in allowed and path not in seen,
                "unsupported, unsafe or duplicate evidence path")
        seen.add(path)
        require(matches(row["bytes"], r"(0|[1-9][0-9]{0,7})") and matches(row["sha256"], r"[0-9a-f]{64}"),
                "invalid evidence length or digest")
        length = int(row["bytes"])
        total += length
        require(length <= MAX_FILE and total <= MAX_TOTAL, "evidence size limit exceeded")
        data = bounded(root, path, length)
        require(len(data) == length and sha(data) == row["sha256"], f"evidence digest or length mismatch: {path}")
        if path.endswith(".jsonl"):
            require(bool(data.strip()), "empty JSONL evidence")
            for line in data.splitlines():
                object_data(line)
        else:
            parsed = parse_json(data)
            require(isinstance(parsed, (list, dict)), "invalid evidence JSON shape")
            if path in PUBLIC:
                no_secrets(parsed)
                public[path] = data
            if path == "settlement/operations.json":
                operations = parsed.get("operations") if isinstance(parsed, dict) else parsed
    require(REQUIRED <= seen, "required U3/U4 evidence files missing from index")
    core = {"files": sorted((row for row in index["files"] if not row["path"].startswith("replay/")),
                            key=lambda row: row["path"])}
    require(isinstance(operations, list), "settlement operation references missing")
    return public, sha(index_bytes), sha(encoded(core)), operations


def report_status(report, manifest, index_sha, core_sha):
    require(report.get("format") == "utopia-contract-verification-report/v1"
            and report.get("profile") == PROFILE
            and all(report.get(k) == v for k, v in LABELS.items()), "unsupported U3 report")
    results = report.get("results")
    require(isinstance(results, dict) and results.keys() == RESULT_KEYS
            and all(result in ("PASS", "FAIL", "NOT_EVALUATED") for result in results.values()),
            "invalid U3 result fields")
    overall = report.get("overall")
    passed = all(result == "PASS" for result in results.values())
    require(overall == ("CONTRACT_BACKED_VERIFIED" if passed else "REJECTED"), "inconsistent U3 verdict")
    anchors = report.get("anchors")
    require(isinstance(anchors, dict), "missing U3 report anchors")
    for key in ("attemptId", "bindingDigest"):
        require(anchors.get(key) == manifest[key], f"U3 report does not match {key}")
    require(anchors.get("bundleIndexSha256") == index_sha or anchors.get("bundleCoreSha256") == core_sha,
            "U3 report does not match the bundle index or core digest")
    return overall


def evidence_document(path, limit, envelope=False):
    source = Path(path)
    data = bounded(source.parent.resolve(), source.name, limit)
    doc = object_data(data)
    if envelope and doc.keys() == {"ok", "output"}:
        require(doc["ok"] is True and isinstance(doc["output"], dict), "verifier output is unsuccessful")
        return doc["output"], data
    return doc, data


def completed_provenance(report, manifest, transactions, index_sha, core_sha, capture_path, expectation_path):
    anchors = report["anchors"]
    require(report["overall"] == "CONTRACT_BACKED_VERIFIED" and report.get("failedChecks") == [],
            "completed publication requires the verified U3 report")
    require(anchors.get("bundleAnchor") == "BUNDLE_INDEX_SHA256"
            and anchors.get("bundleSha256") == anchors.get("bundleIndexSha256") == index_sha
            and anchors.get("bundleCoreSha256") == core_sha, "U3 report does not match the exact sealed bundle digest")
    require(capture_path and expectation_path, "completed publication requires a capture and expectation")
    expected, _ = evidence_document(expectation_path, 1024 * 1024)
    capture, _ = evidence_document(capture_path, MAX_FILE)
    require(expected.get("format") == "utopia-contract-expectation/v1"
            and expected.get("mode") == PROFILE_FIELDS["mode"]
            and capture.get("format") == "utopia-chain-capture/v1"
            and expected.get("profile") == capture.get("profile") == PROFILE, "unsupported chain provenance")
    binding = manifest["binding"]
    genesis = expected.get("genesisHash")
    chain_id = str(binding["chainId"])
    require(matches(genesis, HASH) and int(genesis, 16) != 0
            and anchors.get("genesisHash") == capture.get("genesisHash") == genesis
            and expected.get("chainId") == anchors.get("chainId") == capture.get("chainId") == chain_id,
            "U3 report, expectation and capture chain provenance mismatch")
    blocks = capture.get("blocks")
    require(isinstance(blocks, list) and blocks and isinstance(blocks[0], dict)
            and blocks[0].get("number") == "0" and blocks[0].get("hash") == genesis,
            "capture genesis block mismatch")
    authority = binding.get("authority")
    require(isinstance(authority, str) and isinstance(binding.get("logicalMatchId"), str),
            "sealed deployment identity missing")
    identity = {"authority": authority.lower(), "logicalMatchId": binding["logicalMatchId"],
                "attemptId": manifest["attemptId"], "bindingDigest": manifest["bindingDigest"],
                "bundleSha256": index_sha}
    require(all(expected.get(key) == anchors.get(key) == value for key, value in identity.items()),
            "U3 report, expectation and bundle deployment identity mismatch")
    require(anchors.get("admissionTx") == transactions["admission"]
            and anchors.get("completionTx") == transactions["completion"],
            "U3 report does not match deployment admission or completion")
    receipts = capture.get("receipts")
    require(isinstance(receipts, dict), "capture receipts missing")
    for tx in (*transactions["deployment"].values(), transactions["admission"], transactions["completion"]):
        receipt = receipts.get(tx)
        require(isinstance(receipt, dict) and receipt.get("status") == "1",
                "capture does not match deployment transactions")
    for event in ("admission", "completion"):
        require(matches(anchors.get(event + "Block"), r"(0|[1-9][0-9]*)")
                and anchors[event + "Block"] == receipts[transactions[event]].get("blockNumber"),
                "U3 report does not match capture admission or completion block")
    return genesis


def refs(manifest, ref, completion, core_sha, operations):
    binding = manifest.get("binding")
    require(isinstance(binding, dict) and binding.get("chainId") == 31337, "deployment chain mismatch")
    require(ref.get("format") == "utopia-contract-evidence-ref/v1" and ref.get("bundleSha256") == core_sha
            and ref.get("replayViewerInput") == "replay/replay-viewer-input.json", "invalid replay reference")
    for key in ("attemptId", "bindingDigest"):
        require(matches(manifest.get(key), HASH) and ref.get(key) == manifest[key],
                f"deployment and replay {key} mismatch")
    require(binding.get("attemptId") == manifest["attemptId"], "deployment attempt mismatch")
    require(completion.get("status") == "COMPLETED" and completion.get("receiptStatus") == "0x1",
            "Match completion missing or unsuccessful")
    admit = transaction(manifest.get("admissionTransaction"))
    complete = transaction(completion.get("completeTxHash"))
    require(admit == transaction(ref.get("admissionTransaction"))
            and complete == transaction(ref.get("completionTransaction")), "replay transaction mismatch")
    deploy = manifest.get("deploymentTransactions")
    require(isinstance(deploy, dict) and bool(deploy), "deployment transaction references missing")
    turns = ref.get("txHashesByTurn")
    require(isinstance(turns, list) and len(turns) == 60, "expected 60 replay transaction reference slots")
    hashes = []
    for turn, row in enumerate(turns, 1):
        require(isinstance(row, dict) and row.get("turn") == str(turn)
                and isinstance(row.get("txHashes"), list), "invalid per-Turn transaction reference")
        hashes.extend(transaction(tx) for tx in row["txHashes"])
    expected = []
    for operation in operations:
        require(isinstance(operation, dict) and operation.get("kind") in ("SWAP", "SHOCK")
                and matches(operation.get("turn"), r"[1-9][0-9]?") and int(operation["turn"]) <= 60,
                "invalid settlement operation reference")
        expected.append((operation["turn"], transaction(operation.get("txHash"))))
    actual = [(row["turn"], transaction(tx)) for row in turns for tx in row["txHashes"]]
    require(actual == expected and len(hashes) == len(set(hashes)),
            "replay references differ from indexed settlement operations")
    return {"admission": admit, "completion": complete, "operations": hashes,
            "deployment": {role: transaction(tx) for role, tx in deploy.items()}}


def sidecar(path, format_name, attempt):
    source = Path(path)
    data = bounded(source.parent.resolve(), source.name, 1024 * 1024)
    doc = object_data(data)
    no_secrets(doc)
    require(doc.get("format") == format_name and doc.get("attemptId") == attempt,
            "unsupported or mismatched sponsor evidence sidecar")
    return data


def package(bundle, report_path, output, kind, governance=None, identities=None, viewer_report=None,
            *, capture=None, expectation=None):
    require(kind in KINDS, "invalid publication kind")
    public, index_sha, core_sha, operations = load_bundle(bundle)
    manifest = object_data(public["deployment/manifest.json"])
    ref = object_data(public["replay/contract-evidence-ref.json"])
    completion = object_data(public["settlement/completion.json"])
    transactions = refs(manifest, ref, completion, core_sha, operations)
    report, report_bytes = evidence_document(report_path, 2 * 1024 * 1024, envelope=True)
    no_secrets(report)
    overall = report_status(report, manifest, index_sha, core_sha)
    if index_sha == SMOKE_INDEX_SHA256:
        require(manifest["bindingDigest"] == SMOKE_BINDING_DIGEST
                and report["anchors"].get("chainId") == PROFILE_FIELDS["chainId"]
                and report["anchors"].get("genesisHash") == SMOKE_GENESIS, "known smoke provenance mismatch")
        require(kind == "smoke", "known smoke Match requires the smoke publication kind")
    genesis = None
    if kind == "completed":
        genesis = completed_provenance(report, manifest, transactions, index_sha, core_sha, capture, expectation)
    replay_path = "replay/replay-viewer-input.json"
    replay = object_data(public[replay_path])
    verification = replay.get("verification")
    if viewer_report:
        projected, _ = evidence_document(viewer_report, 2 * 1024 * 1024, envelope=True)
        no_secrets(projected)
        if kind == "completed" and ref.get("verificationStatus") == "PENDING_INDEPENDENT_VERIFICATION":
            require(projected.get("schemaVersion") == "0.9" and projected.get("failedChecks") == [],
                    "invalid verified viewer projection")
            replay["verification"] = verification = projected
            ref["verificationStatus"] = overall
            public[replay_path] = encoded(replay)
            public["replay/contract-evidence-ref.json"] = encoded(ref)
        require(projected == verification, "viewer report differs from replay verification projection")
        public["verification/viewer-report.json"] = encoded(projected)
    require(replay.get("schemaVersion") == "0.9" and isinstance(replay.get("events"), list)
            and isinstance(verification, dict) and verification.get("execution") == LABELS["execution"]
            and verification.get("mode") == "EXHIBITION" and verification.get("ruleset") == "NOT_CALIBRATED",
            "unexpected replay schema or exhibition labels")
    projected_pass = (verification.get("evidence"), verification.get("commitment"),
                      verification.get("transitions")) == ("COMPLETE", "COMMITMENT_VERIFIED", "TRACE_VERIFIED")
    if kind == "completed":
        require(overall == "CONTRACT_BACKED_VERIFIED" and projected_pass,
                "completed publication requires the verified U3 report and final projected replay")
        require(ref.get("verificationStatus") == overall, "final replay reference does not report the U3 verdict")
    else:
        require(overall == "REJECTED" and verification.get("evidence") == "INCOMPLETE"
                and verification.get("commitment") == "COMMITMENT_UNVERIFIED"
                and verification.get("transitions") == "VERIFICATION_FAILED",
                "smoke and synthetic publications require unverified replay and rejected report")

    public[REPORT_PATH] = report_bytes
    for source, label in ((governance, "governance"), (identities, "identities")):
        if source:
            public[f"sponsors/{label}.json"] = sidecar(
                source, f"agentcapital-{label}-evidence/v1", manifest["attemptId"])
    descriptor = {"format": "agentcapital-spectator-package/v1", "labels": LABELS,
                  "classification": {"completed": "COMPLETED_EXHIBITION",
                                     "smoke": "NON_QUALIFYING_EXHIBITION",
                                     "synthetic": "SYNTHETIC_FIXTURE"}[kind],
                  "verificationStatus": overall, "verificationReportPath": REPORT_PATH,
                  "chainId": 31337, "bundleIndexSha256": index_sha, "bundleCoreSha256": core_sha,
                  "attemptId": manifest["attemptId"], "bindingDigest": manifest["bindingDigest"],
                  "transactions": transactions,
                  "files": [{"path": name, "sha256": sha(data), "bytes": len(data)}
                            for name, data in sorted(public.items())]}
    if genesis:
        descriptor["genesisHash"] = genesis
    index_bytes = encoded(descriptor)
    output = Path(output).resolve(strict=True)
    require(output.is_dir() and not output.is_relative_to(Path(bundle).resolve()),
            "publication directory must exist outside the source bundle")
    destination = output / sha(index_bytes)
    require(not destination.exists(), "immutable package already exists")
    staging = Path(tempfile.mkdtemp(prefix=".stage-", dir=output))
    try:
        for name, data in {**public, "index.json": index_bytes}.items():
            target = staging / name
            target.parent.mkdir(parents=True, exist_ok=True)
            with target.open("xb") as stream:
                stream.write(data)
                stream.flush()
                os.fsync(stream.fileno())
        # POSIX mkdtemp is private. Grant the read-only host access at publication.
        staging.chmod(0o755)
        staging.rename(destination)
    finally:
        if staging.exists():
            shutil.rmtree(staging)
    return {"status": "ARTIFACT_PACKAGING_PASSED", "package": str(destination),
            "classification": descriptor["classification"], "verificationStatus": overall}

