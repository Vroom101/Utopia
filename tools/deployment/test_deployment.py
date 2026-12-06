import copy
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from config import BINDING_FIELDS, CATALOG, ROOT, Invalid, load_config, read_json
from evidence import (LABELS, PROFILE, PROFILE_FIELDS, REQUIRED, SMOKE_BINDING_DIGEST, SMOKE_GENESIS, encoded,
                      load_bundle, package, sha)
from gas import calculate
from preflight import Rpc, Unavailable, run
from readiness import evaluate


def addr(n):
    return f"0x{n:040x}"


def word(n):
    return f"0x{n:064x}"


SMOKE_ATTEMPT = "0x1582dcb9ca1c8e9aa25d8a6e6b8c0577b6688a4af1ceee025bd47fcc99f196e4"
QUAL_GENESIS = "0xf7efc3dbb64f2b08b5721c58ccb21ea243e44dce558db6a7b08f36c5446df1d4"
LOGICAL_MATCH = "0xdf5ad120495bc42b1355b28881acf4b9cbcbc55ce9ad4f26d468da7484b29930"


def put(path, document):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(encoded(document))


class WorkspaceTest(unittest.TestCase):
    def setUp(self):
        base = ROOT / "deployment/runtime"
        base.mkdir(exist_ok=True)
        folder = tempfile.TemporaryDirectory(dir=base)
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)


class FakeRpc:
    chain = "0xaa36a7"
    methods = {"eth_chainId", "eth_getBlockByNumber", "eth_getCode", "eth_getBalance", "eth_gasPrice"}

    def __init__(self, *args):
        pass

    def call(self, method, *args):
        if method not in self.methods:
            raise AssertionError(method)
        return {"eth_chainId": self.chain, "eth_getBlockByNumber": {"number": "0x2", "hash": word(9),
                "baseFeePerGas": "0x1"}, "eth_getCode": "0x6000",
                "eth_getBalance": hex(10**16), "eth_gasPrice": "0x2"}[method]


class ConfigTest(WorkspaceTest):
    def setUp(self):
        super().setUp()
        self.cfg = read_json(ROOT / "deployment/sepolia.example.json")
        self.path = self.root / "config.json"
        self.cfg["contracts"].update({key: addr(n) for n, key in enumerate(BINDING_FIELDS, 10)})
        self.cfg["contracts"]["shockVault"] = self.cfg["contracts"]["settlementCustodian"]
        self.cfg["contracts"]["poolManager"] = read_json(CATALOG)["addresses"]["poolManager"]
        self.cfg["identity"] = {"attemptId": word(1), "bindingDigest": word(2)}
        self.env = {self.cfg["rpcRef"]: "https://rpc.invalid/private-path"}
        for n, signer in enumerate(self.cfg["signers"].values(), 1):
            signer["address"] = addr(n)
            self.env[signer["ref"]] = "protected-reference"
        binding = {target: self.cfg["contracts"][key] for key, target in BINDING_FIELDS.items()}
        binding.update({"chainId": 11155111, "attemptId": word(1),
                        "swapOperator": addr(2), "shockOperator": addr(3)})
        self.manifest = self.root / self.cfg["paths"]["manifest"]
        self.manifest_data = {"binding": binding, **self.cfg["identity"], "owner": addr(1)}
        put(self.manifest, self.manifest_data)
        for key in ("evidence", "journal"):
            (self.root / self.cfg["paths"][key]).mkdir()
        put(self.path, self.cfg)

    def test_mode_network_and_addresses(self):
        for key, value in (("chainId", 1), ("executionMode", "mainnet"), ("network", "mainnet"),
                           ("extra", "invalid")):
            with self.subTest(key=key):
                put(self.path, {**self.cfg, key: value})
                with self.assertRaises(Invalid):
                    load_config(self.path)
        for address in ("0x123", addr(0), addr(100)):
            with self.subTest(address=address):
                cfg = copy.deepcopy(self.cfg)
                cfg["contracts"]["poolManager"] = address
                put(self.path, cfg)
                with self.assertRaises(Invalid):
                    load_config(self.path)

    def test_signer_and_manifest(self):
        cfg = copy.deepcopy(self.cfg)
        cfg["signers"]["owner"]["ref"] = None
        put(self.path, cfg)
        with self.assertRaisesRegex(Invalid, "signer"):
            load_config(self.path)
        put(self.path, self.cfg)
        put(self.manifest, {**self.manifest_data, "bindingDigest": word(999)})
        with self.assertRaisesRegex(Invalid, "bindingDigest"):
            load_config(self.path)

    def test_preflight_pass_and_missing_rpc(self):
        with patch.dict(os.environ, {}, clear=True):
            self.assertEqual(run(self.path)["status"], "PREFLIGHT_UNVERIFIED")
        with patch.dict(os.environ, self.env, clear=True):
            result = run(self.path, FakeRpc)
            self.assertEqual(result["status"], "PREFLIGHT_PASSED")
            self.assertEqual(result["checks"]["codeBytes"]["poolManager"], 2)
            self.assertNotIn("private-path", str(result))
            with patch.object(FakeRpc, "chain", "0x1"):
                self.assertEqual(run(self.path, FakeRpc)["status"], "PREFLIGHT_BLOCKED")
            with patch.object(FakeRpc, "call", side_effect=Unavailable("unreachable")):
                self.assertEqual(run(self.path, FakeRpc)["status"], "PREFLIGHT_UNVERIFIED")

    def test_read_only_allowlist(self):
        rpc = Rpc("https://rpc.invalid", 1)
        with self.assertRaisesRegex(Invalid, "allowlist"):
            rpc.call("eth_sendRawTransaction", "0x")
        with self.assertRaises(Invalid):
            Rpc("http://external.invalid:8550", 1, local=True)

    def test_governed_and_ens_catalog(self):
        cfg = copy.deepcopy(self.cfg)
        addrs = read_json(CATALOG)["addresses"]
        cfg["executionMode"] = "governed-contract-backed"
        cfg["contracts"].update({"basicFactory": addrs["basicFactory"], "governedMarketAdapter": addr(77)})
        cfg["ens"] = {"chainId": 11155111, "universalResolver": addrs["ensUniversalResolver"],
                      "rootRegistry": addrs["ensRootRegistry"]}
        put(self.path, cfg)
        with patch.dict(os.environ, self.env, clear=True):
            result = run(self.path, FakeRpc)
        self.assertIn("basicAccountImplementation", result["checks"]["codeBytes"])
        self.assertIn("universalResolver", result["checks"]["codeBytes"])


class PackageTest(WorkspaceTest):
    def fixture(self, attempt=word(1), passed=False, *, genesis=QUAL_GENESIS, pending=False):
        self.bundle = self.root / "bundle"
        self.report = self.root / "report.json"
        self.out = self.root / "public"
        self.out.mkdir(exist_ok=True)
        labels = ("COMPLETE", "COMMITMENT_VERIFIED", "TRACE_VERIFIED") if passed else (
            "INCOMPLETE", "COMMITMENT_UNVERIFIED", "VERIFICATION_FAILED")
        replay = {"schemaVersion": "0.9", "events": [],
                  "verification": {"mode": "EXHIBITION", "ruleset": "NOT_CALIBRATED",
                                   "execution": LABELS["execution"], "evidence": labels[0],
                                   "commitment": labels[1], "transitions": labels[2]}}
        overall = "CONTRACT_BACKED_VERIFIED" if passed else "REJECTED"
        binding = {"attemptId": attempt, "bindingDigest": SMOKE_BINDING_DIGEST}
        chain = {"chainId": "31337", "genesisHash": genesis}
        deployment = {"authority": addr(1), "logicalMatchId": LOGICAL_MATCH}
        self.capture = self.root / "capture.json"
        self.expectation = self.root / "expectation.json"
        self.viewer = self.root / "viewer.json"
        if pending:
            projection = {**replay["verification"], "schemaVersion": "0.9", "failedChecks": []}
            put(self.viewer, {"ok": True, "output": projection})
            replay["verification"].update(evidence="INCOMPLETE", commitment="COMMITMENT_UNVERIFIED",
                                          transitions="VERIFICATION_FAILED")
        ref_path = "replay/contract-evidence-ref.json"
        data = {name: {"synthetic": True} for name in REQUIRED - {ref_path}}
        data.update({
            "deployment/manifest.json": {**binding, "binding": {**deployment, "chainId": 31337, "attemptId": attempt},
                                         "admissionTransaction": word(3), "deploymentTransactions": {"test": word(5)}},
            "settlement/completion.json": {"status": "COMPLETED", "receiptStatus": "0x1", "completeTxHash": word(4)},
            "settlement/operations.json": {"operations": [{"kind": "SWAP", "turn": "1", "txHash": word(6)}]},
            "replay/replay-viewer-input.json": replay,
        })
        rows = []
        for path, doc in sorted(data.items()):
            put(self.bundle / path, doc)
            raw = (self.bundle / path).read_bytes()
            rows.append({"path": path, "sha256": sha(raw), "bytes": str(len(raw))})
        core = sha(encoded({"files": [row for row in rows if not row["path"].startswith("replay/")]}))
        ref = {**binding, "format": "utopia-contract-evidence-ref/v1", "bundleSha256": core,
               "replayViewerInput": "replay/replay-viewer-input.json",
               "verificationStatus": "PENDING_INDEPENDENT_VERIFICATION" if pending else overall,
               "admissionTransaction": word(3), "completionTransaction": word(4),
               "txHashesByTurn": [{"turn": str(i), "txHashes": [word(6)] if i == 1 else []}
                                  for i in range(1, 61)]}
        put(self.bundle / ref_path, ref)
        raw = encoded(ref)
        rows.append({"path": ref_path, "sha256": sha(raw), "bytes": str(len(raw))})
        self.index = self.bundle / "bundle.json"
        put(self.index, {**PROFILE_FIELDS, "files": rows})
        index_sha = sha(self.index.read_bytes())
        identity = {**binding, **chain, **deployment, "bundleSha256": index_sha}
        put(self.report, {"format": "utopia-contract-verification-report/v1", "profile": PROFILE, **LABELS,
                          "anchors": {**identity, "bundleCoreSha256": core, "bundleIndexSha256": index_sha,
                                      "bundleAnchor": "BUNDLE_INDEX_SHA256", "admissionTx": word(3),
                                      "admissionBlock": "27", "completionTx": word(4), "completionBlock": "73"},
                          "overall": overall, "failedChecks": [] if passed else [{"code": "FIXTURE_REJECTED"}],
                          "results": {"A_nativeReplay": "PASS", "B_contractReconciliation": "PASS" if passed else "FAIL",
                                      "C_chainEvidence": "PASS"}})
        put(self.expectation, {"format": "utopia-contract-expectation/v1", **identity,
                               "mode": PROFILE_FIELDS["mode"], "profile": PROFILE})
        put(self.capture, {"format": "utopia-chain-capture/v1", "profile": PROFILE, **chain,
                           "blocks": [{"number": "0", "hash": genesis}],
                           "receipts": {word(3): {"status": "1", "blockNumber": "27"},
                                        word(4): {"status": "1", "blockNumber": "73"},
                                        word(5): {"status": "1"}}})

    def completed(self, **kwargs):
        return package(self.bundle, self.report, self.out, "completed",
                       capture=self.capture, expectation=self.expectation, **kwargs)

    def test_reproducibility_and_isolation(self):
        self.fixture()
        first = package(self.bundle, self.report, self.out, "synthetic")
        self.assertEqual(first["classification"], "SYNTHETIC_FIXTURE")
        first_path = Path(first["package"])
        other = self.root / "other"
        other.mkdir()
        second = package(self.bundle, self.report, other, "synthetic")
        second_path = Path(second["package"])
        self.assertEqual(first_path.name, second_path.name)
        self.assertEqual((first_path / "index.json").read_bytes(), (second_path / "index.json").read_bytes())
        self.assertFalse((first_path / "settlement/journal.jsonl").exists())
        with self.assertRaisesRegex(Invalid, "already exists"):
            package(self.bundle, self.report, self.out, "synthetic")

    def test_smoke_refuses_promotion(self):
        self.fixture(SMOKE_ATTEMPT, genesis=SMOKE_GENESIS)
        with patch("evidence.SMOKE_INDEX_SHA256", sha(self.index.read_bytes())):
            result = package(self.bundle, self.report, self.out, "smoke")
            self.assertEqual(result["classification"], "NON_QUALIFYING_EXHIBITION")
            with self.assertRaisesRegex(Invalid, "known smoke Match"):
                self.completed()
        self.fixture(SMOKE_ATTEMPT, passed=True, genesis=SMOKE_GENESIS)
        with patch("evidence.SMOKE_INDEX_SHA256", sha(self.index.read_bytes())):
            with self.assertRaisesRegex(Invalid, "known smoke Match"):
                self.completed()
            with self.assertRaisesRegex(Invalid, "rejected report"):
                package(self.bundle, self.report, self.out, "smoke")

    def test_completed_fixture_accepts_pass_projection(self):
        self.fixture(passed=True)
        self.assertEqual(self.completed()["verificationStatus"], "CONTRACT_BACKED_VERIFIED")

    def test_missing_report_and_file(self):
        self.fixture()
        self.report.unlink()
        with self.assertRaises(FileNotFoundError):
            package(self.bundle, self.report, self.out, "synthetic")
        (self.bundle / "settlement/completion.json").unlink()
        with self.assertRaises(FileNotFoundError):
            load_bundle(self.bundle)

    def test_unsafe_path_digest_and_version(self):
        self.fixture()
        doc = json.loads(self.index.read_bytes())
        for key, value, error in (("path", "../.env", "path"), ("sha256", "0" * 64, "digest")):
            mutated = copy.deepcopy(doc)
            mutated["files"][0][key] = value
            put(self.index, mutated)
            with self.subTest(key=key), self.assertRaisesRegex(Invalid, error):
                load_bundle(self.bundle)
        put(self.index, {**doc, "format": "utopia-contract-match/v2"})
        with self.assertRaisesRegex(Invalid, "profile"):
            load_bundle(self.bundle)

    def test_report_anchor_and_secret(self):
        self.fixture()
        report = read_json(self.report)
        altered = copy.deepcopy(report)
        altered["anchors"]["bundleCoreSha256"] = "0" * 64
        altered["anchors"]["bundleIndexSha256"] = "0" * 64
        put(self.report, altered)
        with self.assertRaisesRegex(Invalid, "core digest"):
            package(self.bundle, self.report, self.out, "synthetic")
        put(self.report, {**report, "private_key": "synthetic"})
        with self.assertRaisesRegex(Invalid, "credential"):
            package(self.bundle, self.report, self.out, "synthetic")

    def test_original_sealed_smoke_bundle(self):
        bundle = (ROOT.parent / "Utopia_U3_U4/contracts/uniswap-v4/script/u4/runs/smoke1"
                  / "out/contract-match-v1")
        report = ROOT.parent / "Utopia_U3_U4_prep/a2/smoke1-report-2.json"
        if not bundle.is_dir() or not report.is_file():
            self.skipTest("read-only smoke1 bundle or independent report unavailable")
        self.fixture()
        result = package(bundle, report, self.out, "smoke")
        self.assertEqual(result["classification"], "NON_QUALIFYING_EXHIBITION")
        with self.assertRaisesRegex(Invalid, "known smoke Match"):
            package(bundle, report, self.out, "completed")

    def test_other_genesis_with_same_attempt_is_not_smoke_or_qualified_by_genesis(self):
        self.fixture(SMOKE_ATTEMPT, genesis=QUAL_GENESIS)
        self.assertEqual(package(self.bundle, self.report, self.out, "synthetic")["classification"],
                         "SYNTHETIC_FIXTURE")
        with self.assertRaisesRegex(Invalid, "verified U3 report"):
            self.completed()

    def test_verified_publication_with_same_logical_match_and_attempt(self):
        self.fixture(SMOKE_ATTEMPT, passed=True)
        index = read_json(Path(self.completed()["package"]) / "index.json")
        self.assertEqual(index["attemptId"], SMOKE_ATTEMPT)
        self.assertEqual(index["genesisHash"], QUAL_GENESIS)
        self.assertEqual(index["classification"], "COMPLETED_EXHIBITION")

    def test_completed_rejects_altered_seal_even_when_core_matches(self):
        self.fixture(passed=True)
        self.index.write_bytes(self.index.read_bytes() + b"\n")
        with self.assertRaisesRegex(Invalid, "exact sealed bundle digest"):
            self.completed()

    def test_completed_rejects_report_for_another_deployment_or_chain(self):
        self.fixture(passed=True)
        report = read_json(self.report)
        for key, value, error in (("authority", addr(2), "deployment identity"),
                                  ("admissionTx", word(10), "deployment admission"),
                                  ("genesisHash", SMOKE_GENESIS, "chain provenance"),
                                  ("attemptId", word(10), "attemptId")):
            with self.subTest(key=key), self.assertRaisesRegex(Invalid, error):
                put(self.report, {**report, "anchors": {**report["anchors"], key: value}})
                self.completed()

    def test_completed_requires_independent_report(self):
        self.fixture(passed=True)
        self.report.unlink()
        with self.assertRaises(FileNotFoundError):
            self.completed()

    def test_completed_rejects_unverified_report_even_with_pass_projection(self):
        self.fixture(passed=True)
        report = read_json(self.report)
        report["overall"] = "REJECTED"
        report["results"]["C_chainEvidence"] = "NOT_EVALUATED"
        put(self.report, report)
        with self.assertRaisesRegex(Invalid, "verified U3 report"):
            self.completed()

    def test_verified_publication_projects_sealed_replay(self):
        self.fixture(passed=True, pending=True)
        sealed_replay = self.bundle / "replay/replay-viewer-input.json"
        original = sealed_replay.read_bytes()
        result = self.completed(viewer_report=self.viewer)
        published = Path(result["package"])
        self.assertEqual(read_json(published / "replay/replay-viewer-input.json")["verification"],
                         read_json(self.viewer)["output"])
        self.assertEqual(read_json(published / "replay/contract-evidence-ref.json")["verificationStatus"],
                         "CONTRACT_BACKED_VERIFIED")
        self.assertEqual(sealed_replay.read_bytes(), original)


class OtherTest(unittest.TestCase):
    def test_gas(self):
        inputs = read_json(ROOT / "deployment/gas-sepolia-full-match.json")
        result = calculate(inputs)
        self.assertEqual(result["knownGas"], 491739070)
        self.assertEqual(result["knownTestEthWithContingency"], "0.614673838")
        self.assertEqual(len(result["unknownGasClasses"]), 3)

    def test_sponsor_missing(self):
        result = evaluate(read_json(ROOT / "deployment/sponsor-references.example.json"))
        self.assertEqual(result["status"], "SPONSOR_INTEGRATION_PENDING")
        self.assertIn("rejectedTx", result["missingOrInvalid"]["particle"])
        self.assertIn("admittedRosterUrl", result["missingOrInvalid"]["ens"])


if __name__ == "__main__":
    unittest.main()

