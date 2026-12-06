//! The run configuration of `agentcapital-match run --config <file>`, checked before anything starts.
//!
//! Refused (code in brackets): any mode other than `uniswap-v4-local` / `native-reference` [UNSUPPORTED_MODE], a
//! non-loopback RPC host [NON_LOOPBACK_RPC], a chain id other than 31337 [WRONG_CHAIN], a Ruleset whose
//! `schemaVersion` is not 0.9 [ECONOMY_VERSION_MISMATCH], and anything other than six Seats [SEAT_COUNT]. No mode is
//! inferred from RPC settings or from files on disk.
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The Match runner with every real step settled on the local Anvil deployment.
    UniswapV4Local,
    /// The unchanged native Match runner (`match_runner::play`) with the same fixture; no chain.
    NativeReference,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::UniswapV4Local => "uniswap-v4-local",
            Mode::NativeReference => "native-reference",
        }
    }
}

pub const LOCAL_CHAIN_ID: u64 = 31337;
pub const SEATS: usize = 6;

#[derive(Clone, Debug)]
pub struct RunConfig {
    pub mode: Mode,
    pub rpc_host: Ipv4Addr,
    pub rpc_port: u16,
    pub chain_id: u64,
    pub ruleset_path: PathBuf,
    pub ruleset_bytes: Vec<u8>,
    pub ruleset: Value,
    /// Manifest `seasonId` (u64 decimal). The binding uses its big-endian uint256 word.
    pub season_id: u64,
    pub stage: u8,
    pub scenario_index: u32,
    pub match_index: u32,
    /// Manifest attempt (1-based); the authority attempt is `manifest_attempt - 1`.
    pub manifest_attempt: u8,
    pub scenario_seed: [u8; 32],
    pub tier: u8,
    /// `AGENTCAPITAL_CAL_POLICY` value per Seat, Seat order 0..5.
    pub seat_policies: Vec<String>,
    pub agent_executable: PathBuf,
    pub foundry_bin: PathBuf,
    pub solc: PathBuf,
    /// `contracts/uniswap-v4` of the worktree (forge project root, holds `out/` and `script/`).
    pub contracts_dir: PathBuf,
    /// Process ledger: every process this run starts is appended with its PID.
    pub proc_log: Option<PathBuf>,
    /// Optional orchestrator-issued Match manifest (`matchManifest`). When set, the runner refuses unless the file
    /// validates against the frozen retail 0.9 schema and equals the manifest derived from this configuration.
    pub match_manifest: Option<PathBuf>,
    /// Live START recovery test (`run --recovery-test yes` on the command line only; never read from the config
    /// file): cases a, b and c on the first three scheduled START-shock Turns. A run with it is never qualifying;
    /// `admit` and `play` refuse it.
    pub recovery_test: bool,
}

fn refuse(code: &'static str, reason: impl Into<String>) -> Error {
    Error::new(code, reason)
}

fn text<'a>(config: &'a Value, pointer: &str) -> Result<&'a str, Error> {
    config.pointer(pointer).and_then(Value::as_str)
        .ok_or_else(|| refuse("CONFIG", format!("missing string {pointer}")))
}

fn number<T: std::str::FromStr>(config: &Value, pointer: &str) -> Result<T, Error> {
    let value = config.pointer(pointer).ok_or_else(|| refuse("CONFIG", format!("missing {pointer}")))?;
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => return Err(refuse("CONFIG", format!("{pointer} must be a decimal"))),
    };
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) || (text.len() > 1 && text.starts_with('0')) {
        return Err(refuse("CONFIG", format!("{pointer} must be a canonical unsigned decimal")));
    }
    text.parse().map_err(|_| refuse("CONFIG", format!("{pointer} is out of range")))
}

fn path(base: &Path, config: &Value, pointer: &str) -> Result<PathBuf, Error> {
    let raw = PathBuf::from(text(config, pointer)?);
    Ok(if raw.is_absolute() { raw } else { base.join(raw) })
}

/// Parse and check a configuration document. Relative paths resolve against `base` (the config file's folder).
pub fn parse(config: &Value, base: &Path) -> Result<RunConfig, Error> {
    let mode = match text(config, "/mode")? {
        "uniswap-v4-local" => Mode::UniswapV4Local,
        "native-reference" => Mode::NativeReference,
        other => return Err(refuse("UNSUPPORTED_MODE", format!("mode {other:?} is not uniswap-v4-local or native-reference"))),
    };
    let host = text(config, "/rpc/host")?;
    let rpc_host: Ipv4Addr = host.parse()
        .map_err(|_| refuse("NON_LOOPBACK_RPC", format!("RPC host {host:?} is not an IPv4 loopback address")))?;
    if rpc_host != Ipv4Addr::LOCALHOST {
        return Err(refuse("NON_LOOPBACK_RPC", format!("RPC host {host} is not 127.0.0.1")));
    }
    let rpc_port: u16 = number(config, "/rpc/port")?;
    if rpc_port == 0 {
        return Err(refuse("CONFIG", "RPC port 0 is not a fixed port"));
    }
    let chain_id: u64 = number(config, "/rpc/chainId")?;
    if chain_id != LOCAL_CHAIN_ID {
        return Err(refuse("WRONG_CHAIN", format!("chain id {chain_id} is not the local chain 31337")));
    }
    let seats = config.pointer("/seats").and_then(Value::as_array)
        .ok_or_else(|| refuse("SEAT_COUNT", "seats must be an array of six Seat specifications"))?;
    if seats.len() != SEATS {
        return Err(refuse("SEAT_COUNT", format!("{} Seats configured; exactly six are required", seats.len())));
    }
    let seat_policies = seats.iter().enumerate().map(|(seat, row)| {
        row["policy"].as_str().filter(|policy| !policy.is_empty() && policy.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
            .map(str::to_owned)
            .ok_or_else(|| refuse("CONFIG", format!("Seat {seat} needs a native-policy selector")))
    }).collect::<Result<Vec<_>, _>>()?;

    let ruleset_path = path(base, config, "/ruleset")?;
    let ruleset_bytes = std::fs::read(&ruleset_path)
        .map_err(|e| refuse("CONFIG", format!("read Ruleset {}: {e}", ruleset_path.display())))?;
    let ruleset: Value = serde_json::from_slice(&ruleset_bytes).map_err(|e| refuse("CONFIG", format!("Ruleset JSON: {e}")))?;
    if ruleset["schemaVersion"] != "0.9" {
        return Err(refuse("ECONOMY_VERSION_MISMATCH", format!("Ruleset schemaVersion {} is not 0.9", ruleset["schemaVersion"])));
    }

    let seed_text = text(config, "/scenarioSeed")?;
    let seed = hex::decode(seed_text).ok().filter(|bytes| bytes.len() == 32 && seed_text == hex::encode(bytes))
        .ok_or_else(|| refuse("CONFIG", "scenarioSeed must be 64 lowercase hex digits"))?;
    let tier: u8 = number(config, "/tierId")?;
    if tier > 2 {
        return Err(refuse("CONFIG", "tierId must be 0, 1 or 2"));
    }
    let manifest_attempt: u8 = number(config, "/match/attempt")?;
    if !(1..=3).contains(&manifest_attempt) {
        return Err(refuse("CONFIG", "manifest attempt must be 1, 2 or 3"));
    }
    let stage: u8 = number(config, "/match/stage")?;
    if stage > 3 {
        return Err(refuse("CONFIG", "stage must be 0..3"));
    }
    Ok(RunConfig {
        mode, rpc_host, rpc_port, chain_id, ruleset_path, ruleset_bytes, ruleset,
        season_id: number(config, "/match/seasonId")?,
        stage,
        scenario_index: number(config, "/match/scenarioIndex")?,
        match_index: number(config, "/match/matchIndex")?,
        manifest_attempt,
        scenario_seed: seed.try_into().expect("32 bytes"),
        tier,
        seat_policies,
        agent_executable: path(base, config, "/agentExecutable")?,
        foundry_bin: path(base, config, "/foundryBin")?,
        solc: path(base, config, "/solc")?,
        contracts_dir: path(base, config, "/contractsDir")?,
        proc_log: config.get("procLog").map(|_| path(base, config, "/procLog")).transpose()?,
        match_manifest: config.get("matchManifest").map(|_| path(base, config, "/matchManifest")).transpose()?,
        recovery_test: false,
    })
}
