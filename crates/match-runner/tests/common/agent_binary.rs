//! Resolution of the real `native-agent` and `verifier` executables for the Match Runner tests.
//!
//! Included by both the integration tests (`tests/common/mod.rs`) and the library unit tests
//! (`src/observation_agreement.rs`, through `#[path]`), so there is exactly one resolver.
#![allow(dead_code)]

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

const INIT_FRAME: &str = include_str!("../../../../fixtures/golden/retail/init-p20-byte-bound.json");
const OBSERVATION_FRAME: &str = include_str!("../../../../fixtures/golden/retail/observation-p20-projection.json");
const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

/// How to build a Workspace executable: where, with which profile, with which Cargo.
pub struct BuildPlan {
    pub workspace: PathBuf,
    pub target_dir: PathBuf,
    pub release: bool,
    pub cargo: OsString,
}

impl BuildPlan {
    /// The plan matching the running test: the Target directory this test executable lives in and its profile.
    pub fn for_running_test() -> Self {
        let workspace = workspace_root();
        Self {
            target_dir: target_dir_of_running_test(&workspace),
            workspace,
            release: !cfg!(debug_assertions),
            cargo: std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()),
        }
    }
}

/// The nearest ancestor of this test executable that Cargo marked as a Target directory (`CACHEDIR.TAG`), which
/// holds for `--target-dir`, `CARGO_TARGET_DIR` and the default alike.
fn target_dir_of_running_test(workspace: &Path) -> PathBuf {
    let marked = std::env::current_exe().ok().and_then(|exe| {
        exe.ancestors().skip(1).find(|dir| dir.join("CACHEDIR.TAG").is_file()).map(Path::to_path_buf)
    });
    marked.or_else(|| std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from)).unwrap_or_else(|| workspace.join("target"))
}

pub fn workspace_root() -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    // Node rejects the verbatim prefix that Windows canonicalization adds.
    let text = path.to_string_lossy().into_owned();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
}

fn exe_name(package: &str) -> String {
    format!("{package}{}", std::env::consts::EXE_SUFFIX)
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    Ok(hex::encode(canonical_codec::sha256_raw(&bytes)))
}

/// Builds `package` with Cargo in the plan's Target directory and profile and returns the executable Cargo reports.
/// Cargo's own fingerprinting decides what to rebuild, so an executable left by an earlier source revision is
/// replaced, and the path is never guessed.
fn build(package: &str, plan: &BuildPlan) -> Result<PathBuf, String> {
    let mut command = Command::new(&plan.cargo);
    let crate_name = if package == "native-policy" { "native-agent" } else { package };
    command.args(["build", "--offline", "--locked", "-p", crate_name, "--bin", package,
        "--message-format=json-render-diagnostics", "--target-dir"])
        .arg(&plan.target_dir).current_dir(&plan.workspace);
    if plan.release {
        command.arg("--release");
    }
    let output = command.output().map_err(|error| format!("cannot run cargo: {error}"))?;
    if !output.status.success() {
        return Err(format!("cargo build -p {package} failed ({}): {}", output.status, String::from_utf8_lossy(&output.stderr)));
    }
    String::from_utf8_lossy(&output.stdout).lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| message["reason"] == "compiler-artifact" && message["target"]["name"] == package
            && message["target"]["kind"].as_array().is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin")))
        .filter_map(|message| message["executable"].as_str().map(PathBuf::from))
        .last()
        .ok_or_else(|| format!("cargo build -p {package} reported no executable"))
}

fn verify_native_agent(path: &Path) -> Result<(), String> {
    probe_native_agent(path).map_err(|reason| format!(
        "native-agent {} (sha256 {}) does not speak the retail 0.9 Agent protocol: {reason}. Rebuild it with \
         `cargo build -p native-agent` in the same profile, or correct AGENTCAPITAL_BIN_NATIVE_AGENT.",
        path.display(), sha256_file(path).unwrap_or_else(|error| error)))
}

/// The executable of `package`: the explicit override when given, otherwise a Cargo build. The native Agent must
/// answer a retail 0.9 Turn in the 0.9 protocol, or resolution fails with the executable's identity.
pub fn resolve(package: &str, plan: &BuildPlan, override_path: Option<PathBuf>) -> Result<PathBuf, String> {
    let path = match override_path {
        Some(path) => path,
        None => build(package, plan)?,
    };
    if package == "native-agent" {
        verify_native_agent(&path)?;
    }
    Ok(path)
}

/// The judgement of a native Agent's replies to a retail 0.9 INIT and OBSERVATION: every frame speaks 0.9 and
/// the Turn ends in a WAIT. A legacy 0.8 Agent answers the same input with 0.8 frames.
pub fn judge_replies(stdout: &[u8]) -> Result<(), String> {
    let frames: Vec<Value> = String::from_utf8_lossy(stdout).lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).map_err(|error| format!("non-JSON reply {line:?}: {error}")))
        .collect::<Result<_, _>>()?;
    let summary: Vec<String> = frames.iter()
        .map(|frame| format!("{}/{}", frame["schemaVersion"].as_str().unwrap_or("?"), frame["type"].as_str().unwrap_or("?")))
        .collect();
    if frames.is_empty() {
        return Err("no reply frames".into());
    }
    if frames.iter().any(|frame| frame["schemaVersion"] != "0.9") {
        return Err(format!("reply frames not all schemaVersion 0.9: {summary:?}"));
    }
    if frames.last().is_some_and(|frame| frame["type"] != "WAIT") {
        return Err(format!("the Turn did not end in WAIT: {summary:?}"));
    }
    Ok(())
}

/// Runs the executable against a retail 0.9 INIT, OBSERVATION and SHUTDOWN, with a bounded wait.
pub fn probe_native_agent(exe: &Path) -> Result<(), String> {
    let init: Value = serde_json::from_str(INIT_FRAME).map_err(|error| error.to_string())?;
    let observation: Value = serde_json::from_str(OBSERVATION_FRAME).map_err(|error| error.to_string())?;
    let shutdown = serde_json::json!({"schemaVersion": "0.9", "type": "SHUTDOWN", "turn": observation["turn"], "id": "99"});
    let input: String = [init, observation, shutdown].iter().map(|frame| format!("{frame}\n")).collect();
    let mut child = Command::new(exe).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|error| format!("cannot start {}: {error}", exe.display()))?;
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let _ = stdin.write_all(input.as_bytes());
    drop(stdin);
    let started = Instant::now();
    while child.try_wait().map_err(|error| error.to_string())?.is_none() {
        if started.elapsed() > PROBE_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("no exit within {PROBE_TIMEOUT:?} after SHUTDOWN"));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    judge_replies(&reader.join().unwrap_or_default())
}

static RESOLVED: Mutex<Vec<(String, PathBuf)>> = Mutex::new(Vec::new());

/// The executable of `package` for this test process, resolved once. `override_var` names the environment variable
/// that may point at a prebuilt executable.
pub fn current(package: &str, override_var: &str) -> PathBuf {
    let mut resolved = RESOLVED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, path)) = resolved.iter().find(|(name, _)| name == package) {
        return path.clone();
    }
    let plan = BuildPlan::for_running_test();
    let path = resolve(package, &plan, std::env::var_os(override_var).map(PathBuf::from))
        .unwrap_or_else(|error| panic!("{error}"));
    eprintln!("harness: {package} = {} (profile {}, sha256 {}, source identity {})", path.display(),
        if plan.release { "release" } else { "debug" }, sha256_file(&path).unwrap_or_default(), source_identity(&plan.workspace, package));
    resolved.push((package.to_owned(), path.clone()));
    path
}

/// SHA-256 over the package manifest and sources plus `Cargo.lock`, to tie a recorded executable hash to its inputs.
fn source_identity(workspace: &Path, package: &str) -> String {
    let mut files = vec![workspace.join("Cargo.lock"), workspace.join("crates").join(package).join("Cargo.toml")];
    if let Ok(entries) = std::fs::read_dir(workspace.join("crates").join(package).join("src")) {
        files.extend(entries.filter_map(Result::ok).map(|entry| entry.path()));
    }
    files.sort();
    let mut bytes = Vec::new();
    for file in files {
        bytes.extend(file.file_name().unwrap_or_default().as_encoded_bytes());
        bytes.extend(std::fs::read(&file).unwrap_or_default());
    }
    hex::encode(canonical_codec::sha256_raw(&bytes))
}
