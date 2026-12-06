//! U4: one local P20 Match played by the normal Match runner (`match_runner::play_with`) whose real step is settled
//! on a local Anvil deployment of the real Uniswap v4 PoolManager, DeploymentAuthority, SettlementCustodian, router,
//! hook and AttemptTokens through the qualified U2 `Orchestrator` and `AnvilPort`.
//!
//! * `config`: the run configuration and its refusals.
//! * `fixture`: the retail 0.9 Match manifest, the V1/V2 identities and the 60-slot shock schedule.
//! * `node`: Anvil, forge and cast processes (PID ledger, loopback only).
//! * `deploy`: deployment, admission and manifest finalization (reuses `DeployU2Attempt.s.sol`).
//! * `driver`: the `RealStep` that routes each real step through `Orchestrator::run_turn`.
//! * `parity`: the native control and its comparison.
//! * `bundle`: the `utopia-contract-match/v1` producer bundle.
//! * `export_final`: offline replay publication from independently verified evidence.
//! * `run`: the lifecycle.

pub mod bundle;
pub mod calibration;
pub mod config;
pub mod deploy;
pub mod driver;
pub mod export_final;
pub mod fixture;
pub mod node;
pub mod parity;
pub mod run;
#[path = "../../../../crates/verifier/src/market/acknowledgement.rs"]
mod anchor_wire;

use std::fmt;

#[derive(Debug, Clone)]
pub struct Error {
    pub code: &'static str,
    pub reason: String,
}

impl Error {
    pub fn new(code: &'static str, reason: impl Into<String>) -> Self {
        Self { code, reason: reason.into() }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.reason)
    }
}

impl std::error::Error for Error {}

impl From<match_runner::RunnerError> for Error {
    fn from(error: match_runner::RunnerError) -> Self {
        Self { code: error.code, reason: error.reason }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::new("IO", error.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::new("JSON", error.to_string())
    }
}

impl From<canonical_codec::CodecError> for Error {
    fn from(error: canonical_codec::CodecError) -> Self {
        Self { code: error.code, reason: error.reason }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Lowercase hex SHA-256 of exact bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(canonical_codec::sha256_raw(bytes))
}

/// RFC 8785 canonical bytes of a JSON value.
pub fn canon(value: &serde_json::Value) -> Result<Vec<u8>> {
    Ok(canonical_codec::canonicalize_json(&serde_json::to_vec(value)?)?)
}
