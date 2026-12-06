# U3/U4 shared contract-backed evidence profile — `utopia-contract-match/v1`

Status: orchestrator-owned interface (Session 2). Both workers build against this document. Changes need the orchestrator's agreement.
Base: the qualified U2 commit (to be recorded in `U3U4_PROGRESS.md`). Until that commit exists, this is preparation.

Detail lives in the existing briefs (`U3_IMPLEMENTATION_BRIEF.md`, `U4_MATCH_INTEGRATION_BRIEF.md`, `U2_NEXT_STEPS_NOTES.md`). Where those briefs describe V1 bindings or swaps-only ordinals, the U2 handoff (V2, shared swap/shock ordinal) wins. This profile narrows the briefs to a first qualifiable local profile. It does not change frozen schemas, P20, B0 or V7.

## 1. Decisions that narrow the briefs

| # | Decision | Reason |
|---|---|---|
| P1 | **Chain assurance profile `TRUSTED_LOCAL_RPC`.** The verifier obtains chain facts itself, over loopback JSON-RPC, from the node that executed the Match. It checks parent-hash linkage, block membership of each transaction, receipt status, and logs, and it reads state through `eth_call` at explicit block numbers. It does **not** recompute block hashes, transaction or receipt roots, or re-execute the EVM. | The master directive allows this if it is labeled. The full offline re-execution profile in the U3 brief (§3) stays future work and is never claimed. |
| P2 | **The verifier captures its own chain data.** `verifier --capture-contract-chain` writes `chain-capture.v1.json` itself. Producer RPC JSON (`operation_evidence`, receipts in `operations.json`) is a claim that gets cross-checked. It is never a source for result B or C. | Separates independently obtained chain data from producer-provided evidence. |
| P3 | **Complete-window scan.** The capture covers every block from the admission block to the completion block, inclusive. It records every transaction whose `to` or emitting log address is an admitted contract. | Lets the verifier detect extra, duplicate and missing settlements, not just check the ones the producer listed. |
| P4 | **U4 reuses `Orchestrator::run_turn` unchanged.** It also uses `AnvilPort`, the journal and recovery as qualified in U2. In `play_checked`, the existing real `step(...)` call is routed through the settlement driver. The dry step, observation build and delivery, and the Engine stay unchanged. | No second simulator and no second journal. Qualified U2 code is not rewritten. |
| P5 | **START gate (REVISED 2026-12-05 23:20 per owner; supersedes the earlier "settle inside run_turn after observations").** Per Turn: (1) the Engine dry step computes native START; (2) START_SEALED is journaled; (3) the scheduled shock is executed on chain (`executeShock`) through the existing `settle_op`; (4) the chain is reconciled (receipt, logs, G1, post-START RAW/PART reserves = dry plan); (5) ONLY THEN are observations built and delivered; (6) Agent actions are collected; (7) `run_turn`: FRAMES_SEALED, PLAN_COMPUTED (the real plan must derive the identical shock op), swaps, G2, checkpoint, TURN_COMMITTED, APPLIED (the authoritative application). This is the smallest coordinated change to qualified U2 code: a new journal record START_SEALED, `Orchestrator::settle_start` and `require_start_gate`. Worker C implements it with targeted regression and the live gate, and a focused independent review follows. Spec: `U4_START_GATE_SPEC.md`. | Owner: Agents must not decide on unresolved required settlement, and the original specification puts START shocks before observations. |
| P6 | **Native control = the same Match through `match_runner::play`** with no driver, using the same manifest, seeds, Seat commands and runtime limits. Parity compares per-Turn state digests, every event, final marks and terminal balances. It also compares chain reserves with Engine pools at every committed Turn. | Directive §21. Shows the first divergent Turn and operation if there is one. |
| P7 | **No new crate dependencies in the root workspace.** `match-runner` gains only a trait seam. All settlement wiring is in a new standalone crate `contracts/uniswap-v4/match-integration` with its own `[workspace]` and `Cargo.lock`, like `market-settlement`. `verifier` gains no dependencies; it uses std TCP for loopback RPC and `alloy-primitives` keccak. | Root `Cargo.toml` and `Cargo.lock` stay unchanged. The verifier stays independent of the producer: it never depends on Engine, match-runner, market-settlement or identity-rs, including in tests. |
| P8 | **Integrity pins.** `play.rs`, `match-runner/src/lib.rs` and the `verifier/src/*` files are pinned in `INTEGRITY_MANIFEST_V6.json`. No test enforces them, and the owner deferred the refresh. The changes are listed in the changed-file inventory as "successor pin required". | Same treatment as recorded in the U4 brief. |

| P9 | **Chain lifetime.** The Match CLI connects to an externally started loopback Anvil and never stops it. The chain stays up until the U3 capture has read every block, receipt, log and state point it needs; the orchestrator then stops it by recorded PID. | Owner: the verifier obtains chain evidence itself; producer assertions are no substitute. |
| P10 | **Integrity manifests.** V6 (`interfaces/INTEGRITY_MANIFEST_V6.json`) and B0 (`docs/normative/B0_FREEZE_HASHES.txt`) are historical and stay byte-identical. No planned edit touches a B0-frozen path; this was checked: B0 covers canonical-codec, shared-schema, fixtures/golden, retail schemas, two interfaces files and listed `tests/` files, and `tests/verifier/dependencies.test.cjs` is not among them. The successor manifest `INTEGRITY_MANIFEST_V7.json` (decision D2 in `U2_ENGINE_INTEGRATION_DESIGN.md`) is generated at the end with the same tool family and records the old (V6) and new hash of every changed pinned file. | Owner: no silent disregard of pins. |

Identity verification (owner item 1, 23:20): the corrected `scenarioId` is the V1 typed hash from `OPERATION_IDENTITY.md`, as required by the qualified `EngineStart::verify`. For the acceptance seed it equals `0x0f612c9d…3e52`, the qualified U2 fixture value. `seasonId` is an opaque bytes32 in every identity source (vectors use `0x77..77`, `0x99..99`, `0x00..00`; the U2 fixture uses an arbitrary hash). No canonical manifest-to-bytes32 mapping existed. The adopted 32-byte big-endian word equals `abi.encode(uint64 seasonId)` of `TournamentRegistry`'s `uint64 seasonId`, so it does not conflict with any existing format. U4 (producer, via identity-rs) and U3 (verifier, its own implementation) both compute these, and U3 tests reproduce `identity-rs/vectors.json` and `binding_v2_vectors.json`.

## 2. Identity (one encoding, no competitors)

All identities use the existing V1 operation and Match identity domains and the authoritative **ExecutionBindingV2** (27 fields, `keccak256(abi.encode(TYPEHASH, b))`), exactly as in `contracts/uniswap-v4/OPERATION_IDENTITY.md`, `src/lib/ExecutionBindingV2.sol` and `identity-rs/src/binding.rs`.

- Producer side: `agent-capital-identity` (identity-rs).
- Verifier side: an independent re-implementation in `crates/verifier/src/market/identity.rs`. It must reproduce `identity-rs/vectors.json` and `test/vectors/binding_v2_vectors.json` byte for byte. The tests read these files at test time and copy no code.

| Field | Source of truth | Notes |
|---|---|---|
| `logicalMatchId` | V1 `logical_match_id(seasonId, stage, matchIndex)` with `seasonId` = **the big-endian uint256 word of the manifest's decimal `seasonId`** (`"1"` -> `0x00…01`), `stage` = manifest.stage (uint8), `matchIndex` = manifest.matchIndex (uint32) | All come from the retail Match manifest. Corrected 2026-12-05 23:05 (the encoding was previously unspecified) |
| `attempt` / `attemptId` | `manifest.attempt - 1` (dense zero-based authority attempt) / V1 `attempt_id` | Manifest attempt `"1"` maps to authority attempt `0`. The mapping is explicit and recorded in `deployment/authorization.json` |
| `scenarioId` | `keccak256(abi.encode(SCENARIO_TYPEHASH_V1, scenarioSeedCommitment))` with **`scenarioSeedCommitment` = the raw 32-byte `manifest.scenarioSeed`** (= `prevState.scenarioSeed`) | **CORRECTED 2026-12-05 23:05.** The earlier SHA-256 rule was wrong. It contradicts `OPERATION_IDENTITY.md` and the qualified `EngineStart::verify` (`engine_start.rs`), which requires `identity::scenario_id(typehashes, prevState.scenarioSeed)`. Worker B found this. Acceptance seed `b66f297a…6ae` -> `0x0f612c9d…3e52` (= the qualified U2 fixture value) |
| `rulesetSha256` | `manifest.rulesetSha256` (32-byte word) | The binding's `rulesetSha256` must equal it |
| shock schedule | `RetailScenario::draw(t)["rawShock"]` for t = 1..60, from a cursor separate from the playing scenario | At most one shock per Turn (R3). The verifier derives it with its own `retail_scenario.rs` |
| `matchDomain` | derived (chainId, attemptId, scenarioId, rulesetSha256) | `match_domain_is_derived()` |
| `bindingDigest` | ExecutionBindingV2 digest | Read back from `authority.attempt(attemptId)` |
| `logicalKey` | V1 swap key (chain, hook, domain, scenario, Turn, Seat, intentIndex, type) / shock key (Turn, RAW pool) | `OperationId` in `core.rs` |
| `payloadCommitment` | V1 payload commitment | — |
| `ordinal` | custodian `lastOrdinal + 1`, **one sequence shared by swaps and shocks** | A reverted op consumes none. A zero-realized shock consumes one |
| `applicationId` | `CommittedTurn.application_id` | One per committed Turn |

## 3. Producer bundle layout (U4 writes, U3 reads)

Root `<out>/contract-match-v1/`. All JSON is UTF-8 with lowercase hex and decimal strings for integers. `bundle.json` lists every other file with its SHA-256 and byte length. Files not listed are not evidence.

```
bundle.json                  {format:"utopia-contract-match/v1", mode:"CONTRACT_BACKED_LOCAL", profile:"TRUSTED_LOCAL_RPC",
                              chainId:"31337", files:[{path, sha256, bytes}], labels:{execution:"EXECUTION_NOT_VERIFIED",
                              calibration:"UNCALIBRATED", ranked:"RANKED_NOT_AUTHORIZED"}}
match/match-manifest.json    retail 0.9 Match manifest (frozen schema)
match/ruleset.json           P20 0.9 Ruleset bytes as used
match/trace.jsonl            existing trace writer (header, hash-chained events, TRACE_END + terminalBalances)
match/agent-inputs.json      existing writers: inputs, observations, byte-counter frames
match/observations.json
match/byte-counters.json
match/seats.json             per Seat: policy selector, executable SHA-256, pid, accepted frames, exit code, final status
deployment/input.json        deployment input given to the deploy script (port-parameterized)
deployment/manifest.json     U2 manifest format (binding, bindingDigest, pools, deployment tx hashes, admission tx)
deployment/authorization.json AttemptAuthorization (seasonId, stage, matchIndex, attempt, scenarioId, rulesetSha256, firstTurn, authorizationRef)
schedule.json                60 slots: {turn, scheduled, inject, magnitudePercent, leaf, proof[]}, root
settlement/journal.jsonl     Journal::export_jsonl (market-journal/v1)
settlement/operations.json   ordered list: {kind:"SWAP"|"SHOCK", turn, seat?, intentIndex?, pool, logicalKey,
                              payloadCommitment, ordinal, deadlineBlock, zeroForOne?, amountIn, expectedOut|realized,
                              minOut?, pre:{qty,mgc}, post:{qty,mgc}, txHash, blockNumber, txIndex, gasUsed}   (CLAIMS)
settlement/turns.json        per Turn: {turn, stateDigest, planDigest, applicationId, opIds[], chainReservesAtCommit{RAW,PART}}
settlement/completion.json   {journalDigest, completeTxHash, blockNumber, status, finishReport}
runtime/timings.json         wall-clock per phase (deploy, admission, spawn, per-Turn dry/agent/settle/commit, completion, export)
runtime/gas.json             gasUsed per tx class (deploy, admit, swap by pool/direction, shock by direction/realization, complete)
parity/native-comparison.json produced by the U4 parity run (first divergent Turn/op or "NO_DIFFERENCE")
replay/replay-viewer-input.json  retail replay-viewer-input (frozen schema) built from this Match
replay/contract-evidence-ref.json {bundleSha256, attemptId, bindingDigest, txHashes per Turn, verification report path}
```

The producer never writes a field that claims result A, B or C. `bundle.json.labels` are fixed strings, not results.

## 4. Verifier interface (U3)

**Capture** (needs the live local node):
`verifier --capture-contract-chain <rpcPort> <bundleDir> <expectation.json> <outFile>`

Writes `chain-capture.v1.json` with `{format:"utopia-chain-capture/v1", profile:"TRUSTED_LOCAL_RPC", chainId, genesisHash, fromBlock, toBlock, blocks:[{number, hash, parentHash, txs:[{hash, from, to, input, nonce, index}]}], receipts:{txHash: {status, blockNumber, transactionIndex, gasUsed, logs}}, state:{"<block>": {RAW:{qty,mgc}, PART:{qty,mgc}, lastOrdinal, claims, balances}}, rpcCalls:<count>}`. The verifier chooses which state points to read: the block before the admission block (or the admission block for genesis), and block N-1 and block N for every transaction it finds that touches an admitted contract. It does not take that list from the producer.

**Verify** (offline):
`verifier --verify-contract-match <bundleDir> <chainCapture> <expectation.json>`. The library entry point is `verify_contract_match(bundle: &EvidenceFiles, capture: &[u8], expectation: &Value) -> Value`. Stdin dispatch also gets a new op, `verifyContractBackedMatch`, in schema 0.9. The legacy ops are unchanged.

**Expectation (external trust anchor, supplied by the caller rather than read from the bundle):** `{format:"utopia-contract-expectation/v1", mode:"CONTRACT_BACKED_LOCAL", profile:"TRUSTED_LOCAL_RPC", chainId:"31337", genesisHash, authority, logicalMatchId, attempt, attemptId, bindingDigest, rulesetSha256, matchManifestSha256, bundleSha256}`. For the local demo the orchestrator writes it from the run configuration and its own readback. This trust step is documented.

**Report `utopia-contract-verification-report/v1`:**
```
{format, profile:"TRUSTED_LOCAL_RPC",
 results:{A_nativeReplay, B_contractReconciliation, C_chainEvidence}: "PASS"|"FAIL"|"NOT_EVALUATED",
 overall:"CONTRACT_BACKED_VERIFIED"|"REJECTED",
 execution:"EXECUTION_NOT_VERIFIED", calibration:"UNCALIBRATED", ranked:"RANKED_NOT_AUTHORIZED",
 failedChecks:[{code, locator}], anchors:{...identities...},
 counts:{turns, swaps, shocks, zeroRealizedShocks, rejectedIntents, txsInWindow, blocks},
 trustedFacts:[ "Chain data obtained from a trusted local RPC; no block-hash, root or re-execution verification", ...existing legacy trusted facts... ]}
```
`overall` is `CONTRACT_BACKED_VERIFIED` only if A, B and C all pass. B is evaluated only after A passes. C can pass while B fails.

**Fail-closed rules:**
- The legacy `verifyEvidence` / `verifyOfflineCalibration` reject any bundle that contains `bundle.json` with format `utopia-contract-match/v1`. The code is `CONTRACT_EVIDENCE_REQUIRES_CONTRACT_VERIFIER`.
- An unknown format, profile or mode gets `UNSUPPORTED_PROFILE`.
- A missing capture, or a capture whose window does not cover admission through completion, gets `INCOMPLETE_CHAIN_WINDOW`.
- An operation that is self-declared test-double or simulated, or whose receipt has no matching transaction in the captured blocks, gets `NOT_CHAIN_EVIDENCE`.

## 5. What each result checks (minimum for U3_PASSED)

- **A, native replay:**
  - Trace hash chain bound to the manifest.
  - Independent retail replay over the recorded inputs, using the verifier's own `replay`, `retail_scenario` and `settlement` code.
  - Per-Turn state digests, terminal balances and final marks.
  - From the replay, the expected operation list: accepted swaps with Turn, Seat, intent index, pool, direction, amountIn, out and minOut; native rejections with their fees; scheduled shocks for all 60 slots.
- **C, chain evidence:**
  - Capture window contiguity by parentHash.
  - Genesis hash equals the expectation.
  - Every claimed tx is present in the captured blocks.
  - Receipt status, emitter set limited to the admitted authority, custodian, hook and PoolManager, and decoding of `AttemptAdmitted`, `Settled`, `ShockSettled`, `ShockOrdinalConsumed`, the hook's `ShockApplied` and `OperationSettled`, and `AttemptCompleted`.
  - Signer equals the role operator for each op.
- **B, reconciliation:**
  - The admitted binding digest is recomputed independently and equals the expectation and the `AttemptAdmitted` log.
  - The expected and observed operation sets are in bijection, matched by recomputed logical key and payload commitment.
  - Shared ordinals are dense from 1, and the shock in a Turn comes before that Turn's swaps.
  - No settlement for rejected or fee-only intents, and no extra settlement in the window.
  - Pre and post reserves at N-1 and N equal the replay.
  - Every scheduled slot has exactly one success, including zero-realized shocks. Unscheduled slots have none. RAW backing moves; GC and PART do not move on a shock.
  - Terminal pool books equal the Engine terminal pools, and ERC-6909 claims plus manager balances equal the reserves.
  - Native fees and rejections come from the replay and have no chain effect.
  - `AttemptCompleted` digest equals `completion.json`. No settlement after completion.

## 6. Negative cases (targeted; no padding)

Each case gets one test that mutates a real captured bundle and recomputes the dependent hashes, so the test reaches the named check:

- Wrong binding digest.
- Wrong Match.
- Wrong attempt.
- Wrong scenario.
- Wrong logical key.
- Wrong payload commitment.
- Receipt swapped from another op.
- Tx missing from the window.
- Missing settlement.
- Duplicate settlement.
- Ordinal gap or swap.
- One-unit reserve error.
- Wrong fee.
- Missing shock.
- Shock after a swap in its Turn.
- Wrong terminal state.
- Test-double receipt.
- Stripped `bundle.json` on the contract route.
- Contract bundle on the legacy route.

This covers U3 brief cases 1, 3, 4, 9, 10, 12, 13, 14, 16, 17, 18, 20, 21, 22 and 24 at the TRUSTED_LOCAL_RPC level. Cases that need P1's stronger profile (6, 8 and the full form of 19) are listed as NOT_EVALUATED, with the reason.

## 7. Runner seam (U4) — the only change in the root workspace

```rust
// crates/match-runner/src/play.rs
pub trait RealStep {
    /// Run the authoritative real step for `turn`. The native implementation is `economy_engine::step(request)`.
    fn real_step(&mut self, turn: u16, request: &Value) -> Result<Value>;
}
pub fn play_with(setup: MatchSetup<'_>, driver: &mut dyn RealStep) -> Result<Played>; // validates like `play`
```
- `play` and `play_offline` keep calling `economy_engine::step` directly, so native evidence bytes do not change.
- `play_with` uses the same loop and replaces only the real step.
- The request JSON passed to the driver is byte-identical to the native one.
- The driver must return the exact Engine output (`CommittedTurn.output`). A driver error aborts the Match; there is no native fallback.

Local replay export (corrected 23:05): `pub fn to_replay_local(bundle_dir, report, calibration_report_sha256)` takes the frozen-format retail verification report from the CALLER. The producer-time export passes an explicitly NOT-verified report: evidence INCOMPLETE, commitment COMMITMENT_UNVERIFIED, transitions VERIFICATION_FAILED, failedChecks ["CONTRACT_VERIFICATION_PENDING"]. The final export passes the frozen-format projection produced by the U3 verifier (`verifier --project-viewer-report`), which maps to TRACE_VERIFIED / COMMITMENT_VERIFIED / COMPLETE only when `overall == CONTRACT_BACKED_VERIFIED`. `calibrationReportSha256` = the digest of the synthetic NOT_CALIBRATED Exhibition calibration report built exactly as `season.rs` builds it; it is named in `contract-evidence-ref.json`. Original text: add `pub fn to_replay_local(...)` in a new `crates/match-runner/src/replay/local.rs`. It reuses `financial_updates` and the retail viewer-input builder and binds to the bundle digest. It does not require a Season bundle.
