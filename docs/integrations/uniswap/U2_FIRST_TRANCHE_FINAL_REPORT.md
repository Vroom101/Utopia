# U2 First Tranche Final Report

**Verdict: U2_FIRST_TRANCHE_PASSED** (local Anvil, virtual assets, no public deployment, no real funds).
Markers retained: EXECUTION_NOT_VERIFIED, UNCALIBRATED, RANKED_NOT_AUTHORIZED. This is not a production-readiness claim.
Branch: `feat/uniswap-v4-engine`. Base checkpoint: `c3d9046` (U1). The U2 commit hash is recorded in U2_HANDOFF.md.

## 1. What U2 delivered
Rust Engine-driven Uniswap v4 settlement on a real local chain: the Engine plans deterministic transitions; fees and funding are validated natively; the operation is reserved and journaled durably; DeploymentAuthority and SettlementCustodian settle it through the unchanged U1 router against a real PoolManager; the real receipt is reconciled exactly (reserves, token balances, ERC-6909 claims, market GC backing, shared ordinal) before the Engine's authoritative state is applied. No native fallback, no simulated receipt can qualify as chain evidence.

## 2. Gates
| Gate | Status | Evidence |
| --- | --- | --- |
| Checkpoint 2 (authority, custody, V2 binding, F-1/F-2) | Passed | U2_CP2_REVIEWER_B_REPORT.md (PASS) |
| Checkpoint 3 (journal, recovery state machine) | Passed | U2_CP3_CORRECTION_REVIEW_REPORT.md |
| C4a (V2 interfaces, deployment script, checked widths, R1/R3/R4) | Passed (orchestrator-verified, fresh Anvil deploy, digest matches live `attempt()`) | handoff C4a section |
| C4b (real Anvil port, swaps, shocks, rejections, recovery, five-Turn fixture) | Passed | U2_INTEGRATION_PARITY_REPORT.md, evidence/U2_C4B_evidence/ |
| Checkpoint 5 integrated review | PASS_WITH_FINDINGS (0 material, 5 minor, 6 info); minors fixed | evidence/U2_CP5_REVIEWER_REPORT.md |
| Checkpoint 5b focused re-review of F1/F2 and corrections | PASS_WITH_FINDINGS (0 material, 1 minor, 5 info) | evidence/U2_CP5B_REREVIEW_REPORT.md |
| Required reports | Complete | U2_INTEGRATION_PARITY_REPORT.md, U2_SECURITY_REVIEW.md, U2_CHANGED_FILE_INVENTORY.md, this report, U2_FEE_AND_FUNDING_REPORT.md, U2_NEXT_STEPS_NOTES.md |
| Protected implementations intact | Yes | hashes below |
| No unresolved material defect | Yes | see sections 4 and 6 |

## 3. Final test results (orchestrator-executed, sequential, final source)
| Command | Exit | Result |
| --- | --- | --- |
| `forge fmt --check` | 0 | clean |
| `forge build` | 0 | clean |
| `forge test` | 0 | 252 passed, 0 failed, 26 suites (U1 118 + U2 134) |
| `cargo test --offline --locked` (identity-rs) | 0 | 24 passed |
| `cargo test --offline --locked` (market-settlement) | 0 | 234 passed, 0 failed, 0 warnings, includes 17 live Anvil tests |
| `verify-live.ps1` (live-EVM gate) | 0 | EXECUTED_AND_PASSED 17, EXPLICITLY_SKIPPED 0, ENVIRONMENT_UNAVAILABLE 0, FAILED 0 |
| Leftover anvil processes | n/a | 0 |
Contract runtime sizes (no override): DeploymentAuthority 21,656 (margin 2,920), SettlementCustodian 4,373, AttemptToken 2,766, hook 10,757, router 4,477.
Protected hashes unchanged: hook 849129c3, router 2b00d67a, OperationIdentity 3bbf814b, ControlledGameToken 07cdc6d9; journal.rs b0ce60b1; vectors: swap a4965ba9, arithmetic 54bb4c1e, sequence 7729e92e, shock e0ce8916, V1 239c3994 (superseded), V2 4b10ec2c, historical V1 a7d16bd1, historical swap v0 71c429ac. `crates/`, root Cargo.toml and Cargo.lock: no changes.
Earlier counts (U2 only): C4a 203, C4b-1 214, C4b-2 219, after Checkpoint 5 fixes 223, final 234; counts are not summed across rounds.

## 4. Real chain evidence (local Anvil, chain 31337)
Fresh deployment and admission (block 27, status 1, V2 digest f0c55a14... matching `attempt()`); real swaps (RAW/PART buy and sell, padded buy, min/max input, slippage boundary); RAW injection and drain (e.g. ordinals 4 and 7); zero-realized shock; shock then swap; non-default firstTurn with verified preceding history; native rejections send no transaction and keep the fee; recovery on the original chain and deployment across the seven interruption boundaries (mined-but-unrecorded and pending swaps applied once, unknown-outcome adoption with durable association); five-Turn stateful fixture (facility, production, manufacturing, online retail, NPC purchases, operating charges, six real swaps, two shocks) reconciled each Turn. Evidence: evidence/U2_C4B_evidence/run-* directories (an independent reviewer reproduced identical transaction-hash sets on a fresh chain).

## 5. Mutation evidence
Solidity 16/16 killed. Market-settlement/port (scratch copy): 23 executed by the Checkpoint 5 reviewer, 10 killed, 13 survived; after targeted negative tests 10 of those survivors plus M09, M14, M21 killed; 3 survivors (M01, M01b, M02) classified redundant defence and confirmed by source lines; Checkpoint 5b re-applied 8 mutants, all killed. M09, M10, M11, M21, M27 not re-applied by the 5b reviewer. No 100% score is claimed. Details: U2_SECURITY_REVIEW.md section 3 and evidence/U2_CP5_MUTATION_DISPOSITION.md.

## 6. N1 disposition
Original N1 (a once-failed live recovery assertion on a slowed machine) did NOT reproduce: full suite 234/234, live gate 5 of 5 (17/17 each), isolated test passed in 2 of 5 runs. The 3 failures of the 5 isolated runs, and a later full-regression failure (16 live tests), were caused by a separate harness fragility: all live tests share one forge broadcast/cache path, and an interrupted run (Windows `os error 1224`) left forge recovery state that made later deploying tests refuse to start ("previous broadcast has unfinished operations"). The stale generated files were moved aside intact; the rerun was green (234/234, gate 17/17). Not proven fixed; diagnostics are improved; the harness fix (per-test broadcast/cache directory or `--start-fresh`) is recorded follow-up work. The Codex run for this task was stopped by the provider's cybersecurity filter after a diagnostics-only edit; it was not retried and no other implementation tool was substituted.

## 7. Known limitations (actual)
- No on-chain schedule completeness (scenario membership is not completeness) and no on-chain Turn order (ordinal is not logical Turn order): enforced off-chain by the journal and gates G1-G3.
- Seat funding is journal-only; Seats hold no tokens on chain. Swap and shock operator keys are trusted. Admission does not check bytecode.
- Local-only assumptions: public Anvil mnemonic keys passed to `cast mktx` on the command line, loopback RPC, automine and one transaction per block, `LOCAL_INSTANT` confirmation. Sepolia or any public network needs the changes in U2_NEXT_STEPS_NOTES.md.
- Untested: Anvil process restart, public-chain reorganization, machine failure, public finality. The standard native verifier still reports EXECUTION_NOT_VERIFIED; no contract-backed verification exists (U3). No Match-runner integration (U4), no calibration, no ParticleCS or ENSv2 work.
- INFO items accepted: `contract_backed_gate` checks only the evidence type; `is_test_double()` is port-declared (evidence still refused); plain `cargo test` counts skipped live tests ok (only verify-live.ps1 distinguishes); a crash between signing and the SUBMITTED write during a retry quarantines (fails closed); the harness fragility in section 6.
- The Checkpoint 4/5 changes to market-settlement were independently reviewed (5 and 5b); mutants M09, M10, M11, M21, M27 were not re-applied by the final reviewer.
- Process incidents: one reviewer used `taskkill /F /IM python.exe` (not authorized; recorded); Codex interruptions are listed in U2_HANDOFF.md.

## 8. Shared interface information for U3 and U4
See U2_NEXT_STEPS_NOTES.md section A. Summary: ExecutionBindingV2 (27 fields, digest `keccak256(abi.encode(TYPEHASH, binding))`, identity-rs `binding::v2`); `admit`, `executeSwap(attemptId, bindingDigest, op)`, `executeShock(ShockOp)`; one shared per-attempt ordinal (`custodian.lastOrdinal`), inclusive `deadlineBlock`; events `Settled`, `ShockSettled`, `ShockOrdinalConsumed`; deployment manifest `script/u2-attempt.manifest*.json`; journal (`market-journal/v1`), per-op evidence JSON (logicalKey, payloadCommitment, ordinal, tx hash, receipt, events, pre/post reserves, balances, claims); real port `market-settlement/src/chain/anvil/`; live gate `market-settlement/verify-live.ps1`.
