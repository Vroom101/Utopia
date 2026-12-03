//! Shared harness: builds the real Agent and verifier binaries once, runs the honest Match once.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use serde_json::Value;

pub mod agent_binary;

pub const RUNNER: &str = env!("CARGO_BIN_EXE_match-runner");

pub struct Bins {
    pub agent: PathBuf,
    pub verifier: PathBuf,
}

pub fn workspace_root() -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    // Node rejects the verbatim prefix that Windows canonicalization adds.
    let text = path.to_string_lossy().into_owned();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
}

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// The real native-agent and verifier executables. Environment overrides come first; otherwise Cargo builds each
/// in this test's profile and Target directory (see `agent_binary`), never relying on an earlier build step.
pub fn bins() -> &'static Bins {
    static BINS: OnceLock<Bins> = OnceLock::new();
    BINS.get_or_init(|| Bins {
        agent: agent_binary::current("native-agent", "AGENTCAPITAL_BIN_NATIVE_AGENT"),
        verifier: agent_binary::current("verifier", "AGENTCAPITAL_BIN_VERIFIER"),
    })
}

pub fn scratch(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("w1").join(format!("match-runner-tests-{}", std::process::id())).join(label);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn cli(args: &[&str]) -> Output {
    Command::new(RUNNER).args(args).stdin(Stdio::null()).output().expect("spawn match-runner")
}

/// Real Agent runs are serialized so that wall-clock Runtime timeouts never race a busy test host.
static RUN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn run_into(out: &Path, extra: &[&str]) -> Output {
    let _serial = RUN_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let agent = bins().agent.to_str().unwrap().to_owned();
    let mut args = vec!["run", "--out", out.to_str().unwrap(), "--agent-bin", &agent];
    args.extend_from_slice(extra);
    cli(&args)
}

/// The honest Match, run once and shared by every test that only reads its evidence. The evidence
/// digest is taken inside the same initialisation, before any other code can read the run.
fn honest_run() -> &'static (PathBuf, String) {
    static RUN: OnceLock<(PathBuf, String)> = OnceLock::new();
    RUN.get_or_init(|| {
        let out = scratch("honest");
        let output = run_into(&out, &[]);
        assert!(output.status.success(), "run failed: {}", String::from_utf8_lossy(&output.stderr));
        let digest = tree_digest(&out);
        (out, digest)
    })
}

pub fn honest() -> &'static PathBuf {
    &honest_run().0
}

pub fn json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))).unwrap()
}

pub fn match_dir(run: &Path, index: usize) -> PathBuf {
    run.join(format!("bundle/matches/0-{index}/attempt-1"))
}

/// The recorded events of one Match, in trace order.
pub fn trace_events(run: &Path, index: usize) -> Vec<Value> {
    let text = std::fs::read_to_string(match_dir(run, index).join("trace.jsonl")).unwrap();
    text.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|record| record["type"] == "EVENT")
        .map(|record| record["event"].clone())
        .collect()
}

pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The verifier's full response for a written run: the real `match-runner verification-request`
/// envelope piped into the real `verifier` binary.
pub fn verify(run: &Path) -> Value {
    let request = cli(&["verification-request", "--run", run.to_str().unwrap()]);
    assert!(request.status.success(), "{}", String::from_utf8_lossy(&request.stderr));
    verify_request(request.stdout)
}

pub fn verify_request(body: Vec<u8>) -> Value {
    let mut child = Command::new(&bins().verifier)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn verifier");
    use std::io::Write;
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(&body).unwrap());
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).expect("verifier JSON")
}

fn canon(value: &Value) -> Vec<u8> {
    canonical_codec::canonicalize_json(&serde_json::to_vec(value).unwrap()).unwrap()
}

fn raw_sha(bytes: &[u8]) -> String {
    hex::encode(canonical_codec::sha256_raw(bytes))
}

/// Edit one Match's events in a copy of a run, then recompute every dependent hash: the event
/// hash chain, the trace's evidence-manifest entry, the manifest's typed hash and its anchor in the
/// chain evidence. The result is a self-consistent bundle whose only fault is the edit.
pub fn rewrite_match(run: &Path, index: usize, edit: impl FnOnce(&mut Vec<Value>)) {
    let folder = match_dir(run, index);
    let manifest = json(&folder.join("match-manifest.json"));
    let manifest_hash = canonical_codec::sha256_json("MATCH_MANIFEST", "match-manifest",
        &serde_json::to_vec(&manifest).unwrap()).unwrap();
    let text = std::fs::read_to_string(folder.join("trace.jsonl")).unwrap();
    let records: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let mut events: Vec<Value> = records.iter().filter(|r| r["type"] == "EVENT").map(|r| r["event"].clone()).collect();
    edit(&mut events);
    let mut lines = vec![canon(&records[0])];
    let mut previous = canonical_codec::sha256_event_genesis(&manifest_hash);
    for event in &events {
        previous = canonical_codec::sha256_event(&previous, &serde_json::to_vec(event).unwrap()).unwrap();
        lines.push(canon(&serde_json::json!({"schemaVersion": "0.8", "type": "EVENT", "event": event,
            "eventSha256": hex::encode(previous)})));
    }
    lines.push(canon(records.last().unwrap()));
    let mut bytes = Vec::new();
    for line in lines {
        bytes.extend(line);
        bytes.push(b'\n');
    }
    rewrite_evidence(run, &format!("matches/0-{index}/attempt-1/trace.jsonl"), &bytes);
}

/// Update a file and its enclosing evidence and chain hashes, leaving semantic checks to the verifier.
pub fn rewrite_evidence(run: &Path, relative: &str, bytes: &[u8]) {
    std::fs::write(run.join("bundle").join(relative), bytes).unwrap();
    let manifest_path = run.join("bundle/stages/qualification-evidence-manifest.json");
    let mut evidence = json(&manifest_path);
    let file = evidence["files"].as_array_mut().unwrap().iter_mut()
        .find(|file| file["path"] == relative).expect("anchored file");
    file["sha256"] = Value::String(raw_sha(bytes));
    std::fs::write(&manifest_path, canon(&evidence)).unwrap();
    let chain_path = run.join("chain-evidence.json");
    let mut chain = json(&chain_path);
    chain["qualificationCommitment"]["evidenceManifestSha256"] = Value::String(hex::encode(
        canonical_codec::sha256_json("EVIDENCE_MANIFEST", "evidence-manifest", &serde_json::to_vec(&evidence).unwrap()).unwrap()));
    std::fs::write(&chain_path, canon(&chain)).unwrap();
}

/// Validate files against the frozen JSON Schemas with the repository's Ajv validator (Node).
pub fn schema_check(pairs: &[(&str, &Path)]) {
    let script = workspace_root().join("tests/match-runner/schema-check.mjs");
    let mut command = Command::new("node");
    command.arg(script);
    for (schema, path) in pairs {
        command.arg(schema).arg(path);
    }
    let output = command.output().expect("spawn node");
    assert!(output.status.success(), "schema check failed: {}", String::from_utf8_lossy(&output.stderr));
}

/// SHA-256 over every file the runner wrote (bundle tree and chain evidence), by sorted path.
pub fn tree_digest(run: &Path) -> String {
    fn walk(root: &Path, dir: &Path, out: &mut std::collections::BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.insert(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read(&path).unwrap());
            }
        }
    }
    let mut files = std::collections::BTreeMap::new();
    walk(run, &run.join("bundle"), &mut files);
    files.insert("chain-evidence.json".into(), std::fs::read(run.join("chain-evidence.json")).unwrap());
    let mut preimage = Vec::new();
    for (path, bytes) in &files {
        preimage.extend(format!("{path}\n{}\n", raw_sha(bytes)).as_bytes());
    }
    raw_sha(&preimage)
}

/// Digest of the honest run's evidence taken the moment the runner finished.
pub fn honest_digest() -> &'static String {
    &honest_run().1
}

/// The verifier's report for the honest run exactly as the runner wrote it (no event is moved, no
/// hash recomputed). The report is stored beside the bundle, never inside it.
pub fn verified() -> &'static (PathBuf, Value) {
    static VERIFIED: OnceLock<(PathBuf, Value)> = OnceLock::new();
    VERIFIED.get_or_init(|| {
        let run = honest();
        let report = verify(run);
        std::fs::write(run.join("verification-report.json"), serde_json::to_vec(&report).unwrap()).unwrap();
        (run.clone(), report)
    })
}
