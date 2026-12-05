# market-settlement (U2 Checkpoint 3)

Standalone Rust crate (own empty `[workspace]`). It plans Turns with the UNCHANGED Economy Engine,
derives market operations from the Engine's own events, settles them through a `SettlementPort`,
journals every step, and commits the Engine output exactly once.

## Run

```
cd contracts/uniswap-v4/market-settlement
cargo test --offline --locked
```

Test binaries (Checkpoint 3 qualification run): lib unit 4 (`chain::tests`), `core_ops` 12, `followup` 8,
`gate_and_funding` 8, `guard` 2, `journal` 16, `orchestrator` 22, `parity` 18, `qualification` 14,
`recovery` 18, `review_r2` 20, `shocks` 8, doctests 4 (all `compile_fail` type-level guards). 154 in total. The parity and
recovery suites take about a minute.

## Layout

- `chain`: `ChainProvenance`. Private fields and a module-private constructor: only code inside `crate::chain`
  can mint chain provenance. The Checkpoint 4 adapter must be a submodule of `chain`.
- `core`: operation identity (identity-rs compatible), `TurnPlan`, `derive_operations`, provenance and receipts.
- `journal`: hash-chained write-once per-record files, transition table, torn-write detection.
- `shocks`: shock schedule and gates G1/G2/G3.
- `orchestrator`: Turn state machine, failure classes A/B/C/D, seven interruption checkpoints.
- `port`: the `SettlementPort` trait. `testchain`: in-memory TEST DOUBLE of it.
- `fixtures`: bounded real-Engine states.

## What is proved

- Planning/commit plumbing, NOT Uniswap execution: for the parity fixtures (RAW/PART buy and sell,
  NO_FEE_CASH, INSUFFICIENT_BALANCE, rejected swap with retained fee, repeated swaps, padded target buy,
  inject, drain, zero-realized shock, shock then swap, duplicate operation, multi-turn) the committed
  output is byte-identical to the native `step`, with one chain transaction per planned operation.
- Rejection precedence is never re-implemented: class A decisions come from the Engine; rejected actions
  never reach the port.
- Local crash recovery at the seven journal boundaries against the TEST DOUBLE: a single chain swap, a
  single ledger application, one event sequence, and no release on an unknown outcome.
- Only `Provenance::Chain` receipts can become a `ConfirmedReceipt`, and only `crate::chain` can mint the
  `ChainProvenance` they carry (compile_fail doctests), so `TestChain`, the integration tests and downstream
  crates cannot make TEST DOUBLE evidence pass `contract_backed_gate`.
- A chain receipt must carry this deployment's chain id and hook and the journaled submission's chain view;
  the chain view is re-checked at commit. Receipts with another op id, payload, stale pre-state or a
  changed event are quarantined and nothing is published (`tests/qualification.rs`).
- Turn continuity (`SettleError::Continuity`, nothing journaled): a new Turn is refused while an earlier Turn
  is open, when a Turn is skipped, when its prior state is not the state the last checkpoint committed, when
  its `lastEventSequence` is not the committed event cursor, or when the previous Turn's checkpoint file is
  missing or differs from TURN_COMMITTED (for a Turn without operations, replaying it republishes the file;
  for a Turn with an APPLIED operation the journal itself is refused, see below). The ruleset is bound by the
  Engine itself (schema constants and `prevState.rulesetSha256`). A committed Turn replays read-only.
- Chain-view fence: the attempt's chain view is fixed by its first FRAMES_SEALED (or first SUBMITTED). Every
  run, resume, class B retry, sign and rebroadcast first requires the port's view to equal it; a different
  view quarantines (`CHAIN_VIEW_MISMATCH`) before anything is signed, sent or committed. After signing, and
  before the SUBMITTED write, the port's view is read again and the signed transaction must carry it: a
  node replaced while signing, or a signer on another view, is quarantined with nothing journaled or
  broadcast. Every SUBMITTED record (signed, rebroadcast or adopted by lookup) is on the attempt's view, and
  `evidence()` checks each submission's view against the attempt's view again at commit.
- `finish` refuses (`SettleError::Unfinished`, nothing written) while a Turn is sealed but uncommitted or any
  operation is not terminal; G3 never closes over an open shock slot. `finish` runs the chain-view fence
  (before and after reading the shock logs): a different view quarantines and the attempt is Fenced, never
  Completed; an unreachable port is class B and writes nothing. Before commit the slot's shock log must be
  the confirmed shock receipt (same Turn, direction, magnitude, requested/realized/previous/new quantity and
  log position), and G2 then requires that position strictly before the Turn's first swap. G3 requires
  strictly increasing shock log positions. A request whose Turn cannot be represented is an Engine-invalid error, not a panic.
- APPLIED needs its Turn's publication: the journal refuses an APPLIED transition unless the Turn's
  TURN_COMMITTED is journaled with the same `applicationId` and checkpoint digest, and on reload and in
  `verify_journal_dir` every Turn with an APPLIED operation must have its checkpoint file with the digest
  TURN_COMMITTED recorded (missing or different: `JournalError::Corrupt`, the journal is refused).
  Boundary 7 (checkpoint published, TURN_COMMITTED and APPLIED not yet written) still recovers.
- An attempt closed by a quarantine reports `AttemptStatus::Fenced`; only a FINISHED close is `Completed`.
- Review R3: `Orchestrator::create` (new attempt, refuses an existing journal) and `Orchestrator::resume`
  (refuses a missing journal); `new` keeps create-or-open, and a journal without a committed Turn accepts only
  `Config::first_turn`. `finish` reads shock logs over the whole horizon, refuses a log after the last
  committed Turn, checks the chain reserves against the last committed checkpoint, and requires the
  publication of every committed Turn. A fence survives a torn tail (`attempt.fenced` marker). TURN_COMMITTED
  needs FRAMES_SEALED, every operation of the Turn settled and Turn = last committed + 1. A class B retry
  looks the slot up and re-checks the pre-state before re-signing. Operations are derived before sealing.
  u64 receipt and submission fields are decimal strings (numbers from earlier builds are still read).
- The match domain must be `MatchDomainV1(chainId, attemptId, scenarioId, rulesetSha256)`, which binds the
  attempt id into every operation id.
- Guard: `crates/economy-engine` is unchanged since `c3d9046` and the six vector files keep their SHA-256.

## Known behavior

- Boundary 7 with the port offline: the Turn checkpoint is published but TURN_COMMITTED and APPLIED are not
  yet written; recovery reads the chain (view fence, receipts) before completing them, so while the port is
  unreachable recovery returns class B (`Infrastructure`) and changes nothing. It completes once the port is
  back. The next Turn is refused (continuity) until then.
- Node replaced between the last view check and the broadcast: the view is checked after signing, but the
  broadcast itself is a separate call, so a node replaced in that gap can receive the transaction. This is
  detected (the view check of `resolve` and of `evidence()`), quarantined as `CHAIN_VIEW_MISMATCH`, and
  nothing is committed. The race is inherent to the check-to-broadcast gap and cannot be closed client-side.
- An excessive `lastEventSequence` (for example `u64::MAX`) is refused by the Engine (`ARITHMETIC_OVERFLOW`)
  before anything is sealed, signed or published.
- A checkpoint file of a Turn with an APPLIED operation that is deleted or altered makes the journal
  unopenable (fail closed); restoring the original file restores the journal.

## What is NOT proved

- Nothing here executes on Uniswap v4. `TestChain` is a TEST DOUBLE that mirrors the plan; the real
  chain adapter (anvil) is Checkpoint 4.
- No public-chain finality, reorg handling or RPC-fault realism. `finality_ref` is reserved and null.
- Custody and funding are journal-only (`fundingRef = journal-only:...`); no token movement is checked.
  Fenced-backing isolation holds by construction (no funding path exists; `fund_replacement` always refuses).
- `deploymentRecordDigest` is opaque here: it is journaled and hash-chained but not checked against the
  Solidity `ExecutionBindingV1` digest (Checkpoint 4 must read it from the authority and compare).
- The RELEASED (abort) path is not implemented: no code path releases an encumbrance.
- `EXECUTION_NOT_VERIFIED` is unchanged.
- Single-plan mode: the StartSettled and ObservationsDelivered phases are host-owned and not entered.
- clippy and rustfmt are not installed for this toolchain, so neither was run; the build has no warnings.
