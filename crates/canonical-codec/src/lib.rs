mod abi;
mod acar;
mod canonical;
mod decimal;
/// OFFLINE calibration contract `offline-cal-1` (separate evidence class; see the contract document).
pub mod offline;
mod schema;
mod seeds;
mod typed;

pub use abi::{RosterEntry, encode_final_roster, encode_roster, keccak_domain};
pub use acar::{AcarEntry, decode_acar1, encode_acar1, extract_acar1, sha256_artifact};
pub use alloy_primitives::{B256, keccak256};
pub use canonical::{canonicalize_json, parse_json};
pub use decimal::{parse_decimal_integer, parse_unsigned};
pub use schema::validate_json;
pub use seeds::{
    SeasonFields, derive_agent_seed, derive_baseline_seed, derive_cal_dev_seed,
    derive_cal_heldout_seed, derive_master_seed, derive_match_seed, derive_rng_draw,
    derive_scenario_seed, derive_season_commitment,
};
pub use typed::{sha256_event, sha256_event_genesis, sha256_json};
use sha2::{Digest, Sha256};
use std::{error::Error, fmt};

#[derive(Debug)]
pub struct CodecError {
    pub code: &'static str,
    pub reason: String,
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.reason)
    }
}

impl Error for CodecError {}

pub type Result<T> = std::result::Result<T, CodecError>;

fn error(code: &'static str, reason: impl Into<String>) -> CodecError {
    CodecError { code, reason: reason.into() }
}

pub fn sha256_raw(input: &[u8]) -> [u8; 32] {
    Sha256::digest(input).into()
}

fn sha256_domain(domain: &str, fields: &[&[u8]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(domain.as_bytes());
    hash.update([0]);
    for field in fields {
        hash.update(field);
    }
    hash.finalize().into()
}
