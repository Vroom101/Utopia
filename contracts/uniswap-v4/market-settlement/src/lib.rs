//! Phase U2 settlement orchestration around the unchanged Economy Engine.
//!
//! * `chain`: the local Anvil adapter and chain receipt provenance.
//! * `core`: operation identity, derivation of market operations from Engine plan events, provenance
//!   and receipt types.
//! * `journal`: hash-chained, write-once per-record settlement journal with an enforced transition table.
//! * `shocks`: independent shock schedule hooks and the G1/G2/G3 completeness gates.
//! * `port`: the `SettlementPort` trait shared by the chain adapter and the test double.
//! * `orchestrator`: the Turn state machine and crash recovery.
//! * `testchain`: an in-memory TEST DOUBLE of the port. Its receipts never count as Uniswap execution.
//! * `fixtures`: bounded real-Engine state builders used by the parity tests.
//!
//! The Anvil adapter uses IPv4 loopback. The Engine supplies the plan and the journal
//! quarantines differences between that plan and observed settlement.

pub mod canon;
pub mod chain;
pub mod core;
pub mod fixtures;
pub mod engine_start;
pub mod journal;
pub mod orchestrator;
pub mod port;
pub mod manifest;
pub mod shocks;
pub mod storage;
pub mod testchain;
