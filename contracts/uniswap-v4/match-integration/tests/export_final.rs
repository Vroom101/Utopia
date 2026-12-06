use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use match_integration::{canon, export_final::export, sha256_hex, Result};
use serde_json::{json, Value};

#[path = "support/anchor.rs"]
mod anchor;

const REPLAY: &str = "replay/replay-viewer-input.json";
const MANIFEST: &str = "publication-manifest.json";
const CALIBRATION: &str = match_runner::CALIBRATION_REPORT_PATH;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("match-export-final-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

struct Evidence {
    bundle: PathBuf,
    report: PathBuf,
    viewer: PathBuf,
    capture: PathBuf,
    expectation: PathBuf,
    pin: String,
    _scratch: Option<Temp>,
}

impl Evidence {
    fn qual1() -> Option<Self> {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3).unwrap();
        let artifacts = repo.with_file_name("Utopia_U3_U4_prep").join("qual1");
        let evidence = Self {
            bundle: Path::new(env!("CARGO_MANIFEST_DIR")).join("../script/u4/runs/qual1/out/contract-match-v1"),
            report: artifacts.join("report.json"),
            viewer: artifacts.join("viewer-report.json"),
            capture: artifacts.join("chain-capture.v1.json"),
            expectation: artifacts.join("expectation.json"),
            pin: String::new(),
            _scratch: None,
        };
        evidence.present().then_some(evidence)
    }

    // Reuse the completed transactions as an offline export fixture. All signed data and refreshed
    // verifier artifacts are synthetic copies in scratch space and use a public test key.
    fn authorized_fixture() -> Option<Self> {
        let historical = Self::qual1()?;
        let temp = Temp::new();
        let bundle = temp.0.join("bundle");
        fs::create_dir(&bundle).unwrap();
        let mut index = read_json(&historical.bundle.join("bundle.json"));
        for row in index["files"].as_array().unwrap() {
            let path = row["path"].as_str().unwrap();
            let dest = bundle.join(path);
            fs::create_dir_all(dest.parent().unwrap()).unwrap();
            fs::copy(historical.bundle.join(path), dest).unwrap();
        }
        let artifacts = historical.report.parent().unwrap();
        let mut one = read_json(&artifacts.join("stage1.json"));
        one["ackSigner"] = json!(anchor::SIGNER);
        let mut two = read_json(&artifacts.join("stage2.json"));
        let binding = read_json(&bundle.join("deployment/manifest.json"))["binding"].clone();
        let capture = read_json(&historical.capture);
        let block = capture["blocks"].as_array().unwrap().iter().find(|block| block["number"] == two["admissionBlock"]).unwrap();
        two["admissionBlockHash"] = block["hash"].clone();
        two["headBlockAtIssue"] = two["admissionBlock"].clone();
        two["lastOrdinalAtIssue"] = json!("0");
        two["operators"] = json!({
            "swapOperator": binding["swapOperator"].as_str().unwrap().to_ascii_lowercase(),
            "shockOperator": binding["shockOperator"].as_str().unwrap().to_ascii_lowercase(),
        });
        let manifest = read_json(&bundle.join("match/match-manifest.json"));
        let (signed, ack) = anchor::signed(&one, &mut two, json!({"agentcapitalMatchSha256": "11".repeat(32),
            "nativePolicySha256": manifest["seats"][0]["artifactSha256"], "verifierSha256": "22".repeat(32)}), 1);
        for (path, value) in [("anchor/stage1.json", one), ("anchor/stage2.json", two), ("anchor/anchor-ack.json", ack)] {
            write_json(&bundle.join(path), &value);
        }
        let row = |path: &str| {
            let bytes = fs::read(bundle.join(path)).unwrap();
            json!({"path": path, "sha256": sha256_hex(&bytes), "bytes": bytes.len().to_string()})
        };
        let rows = index["files"].as_array_mut().unwrap();
        rows.retain(|row| row["path"] != "anchor/anchor-ack.json");
        rows.extend(["anchor/stage1.json", "anchor/stage2.json", "anchor/anchor-ack.json"].map(row));
        rows.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
        let core_rows: Vec<_> = rows.iter().filter(|row| !row["path"].as_str().unwrap().starts_with("replay/")).collect();
        let core = sha256_hex(&canon(&json!({"files": core_rows})).unwrap());
        let ref_path = "replay/contract-evidence-ref.json";
        let mut reference = read_json(&bundle.join(ref_path));
        reference["bundleSha256"] = json!(core);
        write_json(&bundle.join(ref_path), &reference);
        *rows.iter_mut().find(|row| row["path"] == ref_path).unwrap() = row(ref_path);
        write_json(&bundle.join("bundle.json"), &index);
        let digest = sha256_hex(&fs::read(bundle.join("bundle.json")).unwrap());
        let mut expectation = read_json(&historical.expectation);
        expectation["bundleSha256"] = json!(digest);
        let mut report = read_json(&historical.report);
        let output = &mut report["output"];
        output["anchors"]["bundleSha256"] = json!(digest);
        output["anchors"]["bundleIndexSha256"] = json!(digest);
        output["anchors"]["bundleCoreSha256"] = json!(core);
        output["captureSha256"] = json!(sha256_hex(&fs::read(&historical.capture).unwrap()));
        output["anchor"] = json!({"ackVerified": true, "status": "VERIFIED", "signer": anchor::SIGNER,
            "stage1Sha256": signed["stage1Sha256"], "stage2Sha256": signed["stage2Sha256"],
            "ackSha256": row("anchor/anchor-ack.json")["sha256"], "bindingsChecked": signed});
        let mut viewer = read_json(&historical.viewer);
        let text = viewer["output"]["trustedFacts"][1].as_str().unwrap();
        viewer["output"]["trustedFacts"][1] = json!(text.replace(
            read_json(&historical.expectation)["bundleSha256"].as_str().unwrap(), &digest));
        let evidence = Self { bundle, report: temp.0.join("report.json"), viewer: temp.0.join("viewer-report.json"),
            expectation: temp.0.join("expectation.json"), capture: historical.capture,
            pin: signed["stage1Sha256"].as_str().unwrap().to_owned(), _scratch: Some(temp) };
        for (path, value) in [(&evidence.report, report), (&evidence.viewer, viewer), (&evidence.expectation, expectation)] {
            write_json(path, &value);
        }
        Some(evidence)
    }

    fn present(&self) -> bool {
        for path in [&self.bundle.join("bundle.json"), &self.report, &self.viewer, &self.capture, &self.expectation] {
            if !path.is_file() {
                eprintln!("SKIPPED export-final evidence test: missing {}", path.display());
                return false;
            }
        }
        true
    }

    fn export(&self, out: &Path) -> Result<Value> {
        export(&self.bundle, &self.report, &self.viewer, &self.capture, &self.expectation, &self.pin, out)
    }

    fn refuses(&self, out: &Path, code: &str) {
        let error = self.export(out).unwrap_err();
        assert_eq!(error.code, code, "{error}");
        assert!(!out.exists());
    }
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn write_json(path: &Path, value: &Value) {
    fs::write(path, canon(value).unwrap()).unwrap();
}

fn hashes(root: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, result: &mut BTreeMap<String, String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, result);
            } else {
                let relative = path.strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/");
                result.insert(relative, sha256_hex(&fs::read(path).unwrap()));
            }
        }
    }
    let mut result = BTreeMap::new();
    walk(root, root, &mut result);
    result
}

#[test]
fn valid_authorized_fixture_publication() {
    let Some(evidence) = Evidence::authorized_fixture() else { return };
    let temp = Temp::new();
    let out = temp.0.join("publication");
    let summary = evidence.export(&out).unwrap();
    let manifest = read_json(&out.join(MANIFEST));
    let mut actual = hashes(&out);
    assert_eq!(summary["manifestSha256"], actual.remove(MANIFEST).unwrap());
    let rows = manifest["files"].as_array().unwrap();
    let capture_row = rows.iter().find(|row| row["path"] == "chain-capture.v1.json").unwrap();
    assert_eq!(manifest["captureSha256"], capture_row["sha256"]);
    assert_eq!(manifest["captureSha256"], read_json(&evidence.report)["output"]["captureSha256"]);
    assert_eq!(actual.len(), rows.len());
    for row in rows {
        let path = row["path"].as_str().unwrap();
        assert_eq!(row["sha256"], actual.remove(path).unwrap());
        assert_eq!(row["bytes"], fs::metadata(out.join(path)).unwrap().len().to_string());
    }
    assert!(actual.is_empty());
    let replay = read_json(&out.join(REPLAY));
    let mut original = read_json(&evidence.bundle.join(REPLAY));
    original["verification"] = read_json(&evidence.viewer)["output"].clone();
    assert_eq!(replay, original);
    assert_eq!(manifest["labels"], json!({
        "execution": "EXECUTION_NOT_VERIFIED", "calibration": "UNCALIBRATED", "ranked": "RANKED_NOT_AUTHORIZED",
    }));
    assert_eq!(read_json(&out.join("replay/contract-evidence-ref.json"))["verificationStatus"], "CONTRACT_BACKED_VERIFIED");
    assert_eq!(fs::read(out.join("contract-match-v1").join(CALIBRATION)).unwrap(), fs::read(evidence.bundle.join(CALIBRATION)).unwrap());
    for (name, path) in [
        ("report.json", &evidence.report), ("viewer-report.json", &evidence.viewer),
        ("chain-capture.v1.json", &evidence.capture), ("expectation.json", &evidence.expectation),
    ] {
        assert_eq!(fs::read(out.join(name)).unwrap(), fs::read(path).unwrap());
    }
}

#[test]
fn missing_report() {
    let temp = Temp::new();
    let missing = temp.0.join("absent.json");
    let out = temp.0.join("publication");
    let evidence = Evidence {
        bundle: temp.0.clone(), report: missing.clone(), viewer: missing.clone(), capture: missing.clone(), expectation: missing,
        pin: String::new(), _scratch: None,
    };
    // The output must be a sibling of the input bundle, even for an incomplete fixture.
    let root = temp.0.join("bundle");
    fs::create_dir(&root).unwrap();
    Evidence { bundle: root, ..evidence }.refuses(&out, "MISSING_REPORT");
}

fn altered_report(change: impl FnOnce(&mut Value), code: &str) {
    let Some(mut evidence) = Evidence::authorized_fixture() else { return };
    let temp = Temp::new();
    let mut report = read_json(&evidence.report);
    change(&mut report["output"]);
    evidence.report = temp.0.join("report.json");
    write_json(&evidence.report, &report);
    evidence.refuses(&temp.0.join("publication"), code);
}

#[test]
fn wrong_match() {
    altered_report(|report| report["anchors"]["logicalMatchId"] = json!(format!("0x{}", "ab".repeat(32))), "WRONG_MATCH");
}

#[test]
fn wrong_attempt() {
    altered_report(|report| report["anchors"]["attemptId"] = json!(format!("0x{}", "ab".repeat(32))), "WRONG_ATTEMPT");
}

#[test]
fn wrong_chain() {
    altered_report(|report| report["anchors"]["chainId"] = json!("31338"), "WRONG_CHAIN");
}

#[test]
fn wrong_genesis() {
    altered_report(|report| report["anchors"]["genesisHash"] = json!(format!("0x{}", "ab".repeat(32))), "WRONG_GENESIS");
}

#[test]
fn wrong_deployment() {
    altered_report(|report| report["anchors"]["authority"] = json!(format!("0x{}", "ab".repeat(20))), "WRONG_DEPLOYMENT");
}

#[test]
fn altered_bundle() {
    let temp = Temp::new();
    let root = temp.0.join("bundle");
    fs::create_dir(&root).unwrap();
    write_json(&root.join("bundle.json"), &json!({
        "format": "utopia-contract-match/v1", "mode": "CONTRACT_BACKED_LOCAL", "profile": "TRUSTED_LOCAL_RPC", "chainId": "31337",
        "labels": {"execution": "EXECUTION_NOT_VERIFIED", "calibration": "UNCALIBRATED", "ranked": "RANKED_NOT_AUTHORIZED"},
        "files": [{"path":"claims.json","sha256":sha256_hex(b"{}"),"bytes":"2"}],
    }));
    fs::write(root.join("claims.json"), b"[]").unwrap();
    let report = temp.0.join("report.json");
    write_json(&report, &json!({}));
    Evidence { bundle: root, report: report.clone(), viewer: report.clone(), capture: report.clone(), expectation: report,
        pin: String::new(), _scratch: None }
        .refuses(&temp.0.join("publication"), "ALTERED_BUNDLE");
}

#[test]
fn wrong_bundle_index_anchor() {
    altered_report(|report| report["anchors"]["bundleIndexSha256"] = json!("ab".repeat(32)), "ALTERED_BUNDLE");
}

#[test]
fn unverified_report() {
    altered_report(|report| report["overall"] = json!("REJECTED"), "REPORT_NOT_VERIFIED");
}

#[test]
fn producer_verification_is_refused() {
    altered_report(|report| *report = match_integration::run::unverified_report(), "NOT_INDEPENDENT_REPORT");
}

#[test]
fn wrong_viewer_projection() {
    let Some(mut evidence) = Evidence::authorized_fixture() else { return };
    let temp = Temp::new();
    let mut viewer = read_json(&evidence.viewer);
    viewer["output"]["trustedFacts"][1] = json!("Contract anchors from another Match");
    evidence.viewer = temp.0.join("viewer-report.json");
    write_json(&evidence.viewer, &viewer);
    evidence.refuses(&temp.0.join("publication"), "VIEWER_REPORT_MISMATCH");
}

#[test]
fn old_non_qualifying_smoke1() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3).unwrap();
    let artifacts = repo.with_file_name("Utopia_U3_U4_prep").join("a2");
    let evidence = Evidence {
        bundle: Path::new(env!("CARGO_MANIFEST_DIR")).join("../script/u4/runs/smoke1/out/contract-match-v1"),
        report: artifacts.join("smoke1-report-2.json"),
        viewer: artifacts.join("smoke1-viewer-report.json"),
        capture: artifacts.join("smoke1-capture-2.v1.json"),
        expectation: artifacts.join("smoke1-expectation.json"),
        pin: String::new(),
        _scratch: None,
    };
    if !evidence.present() {
        return;
    }
    let report = read_json(&evidence.report);
    assert!(report["output"]["failedChecks"].as_array().unwrap().iter().any(|check| check["code"] == "START_GATE_VIOLATION"));
    let temp = Temp::new();
    evidence.refuses(&temp.0.join("publication"), "NON_QUALIFYING_BUNDLE");
}

#[test]
fn reproducible_publication() {
    let Some(evidence) = Evidence::authorized_fixture() else { return };
    let temp = Temp::new();
    let first = temp.0.join("first");
    let second = temp.0.join("second");
    evidence.export(&first).unwrap();
    evidence.export(&second).unwrap();
    assert_eq!(hashes(&first), hashes(&second));
}

#[test]
fn sealed_bundle_remains_byte_identical() {
    let Some(evidence) = Evidence::authorized_fixture() else { return };
    let temp = Temp::new();
    let out = temp.0.join("publication");
    let before = hashes(&evidence.bundle);
    evidence.export(&out).unwrap();
    assert_eq!(hashes(&evidence.bundle), before);
    assert_eq!(hashes(&out.join("contract-match-v1")), before);
    assert_eq!(evidence.export(&out).unwrap_err().code, "PUBLICATION_EXISTS");
    let nested = evidence.bundle.join("publication");
    evidence.refuses(&nested, "PUBLICATION_OUTPUT");
    assert_eq!(hashes(&evidence.bundle), before);
}

#[test]
fn legacy_qual1_is_historical_and_cannot_be_published_as_authorized() {
    let Some(evidence) = Evidence::qual1() else { return };
    let temp = Temp::new();
    assert_eq!(read_json(&evidence.report)["output"]["overall"], "CONTRACT_BACKED_VERIFIED");
    evidence.refuses(&temp.0.join("publication"), "LEGACY_UNSIGNED");
}

#[test]
fn capture_digest_must_match_the_verifier_report() {
    altered_report(|report| report["captureSha256"] = json!("aa".repeat(32)), "CAPTURE_DIGEST_MISMATCH");
}
