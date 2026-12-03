//! OFFLINE calibration contract `offline-cal-2` (documented in `ETHWorld_Wave3/reports/OFFLINE_CALIBRATION_CONTRACT.md`).
//!
//! A separate, versioned evidence class. It never produces a tournament `match-manifest`, never uses a
//! tournament typed-hash domain and never touches the frozen closed schemas. Shared by the producer
//! (`match-runner`) and the independent verifier; schedule enumeration, priority, genesis and replay are
//! deliberately NOT here.

mod digest;
mod evidence;
mod manifest;
mod plan;
mod syntax;

pub use digest::{arm_root, match_evidence_id, typed_digest, OFFLINE_DOMAINS};
pub use evidence::{
    AttemptRecord, Disposition, PathKind, build_inventory, build_ledger, terminal_rows, classify_path, match_dir, ARM_DIR_PREFIX,
    INVENTORY_PATH, PLAN_PATH, RULESET_PATH, VOID_REASONS,
};
pub use manifest::{Derived, Manifest, MatchKey, Seeds, build_manifest, derive_seeds, match_index, parse_manifest};
pub use plan::{Arm, Coverage, Lineup, Plan, Policy, ROLES, REVISION, SUITES};
