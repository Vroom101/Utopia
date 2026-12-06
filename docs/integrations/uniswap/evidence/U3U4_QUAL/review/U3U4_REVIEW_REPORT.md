# U3/U4 focused independent review (Claude Opus, HIGH effort, read-only)

Date: 2026-12-06. Worktree: `C:/Users/avane/Desktop/Utopia_U3_U4` (branch feat/uniswap-game-integration; base da6b5df).
Scope: `git diff da6b5df` and the untracked successor files named in `prompts/review-u3u4-opus-high.md`. The review did not cover
Worker D (`match-integration` export_final.rs), Worker E (Utopia_Deployment tools), U1/U2 components that did not change, or `rpc_faults.rs`. For
`rpc_faults.rs` the review assessed only the production missing-receipt path. No file in the worktree was edited. Probes were
read-only. Their outputs are in `review/probes/`. The review contacted Anvil 8605 (PID 50976) only through read-only JSON-RPC.

## Verdict: **PASS_WITH_FINDINGS**

No CRITICAL or HIGH defect was found. The START gate, observation ordering, exactly-once shock settlement and application,
the independent verifier's chain and economic derivation, and the qual1 lifecycle hold on code inspection and on
reproduced evidence. One MEDIUM trust-anchor finding is a gap in tooling enforcement. The qual1 timeline does not show
it being exploited. The remaining findings are LOW or INFO (coverage, fidelity and fail-closed liveness).

## Findings

| # | Sev | Location | Finding | Concrete failure scenario |
|---|---|---|---|---|
| F1 | MEDIUM | `crates/verifier/src/market/anchor.rs:102-115,146-158`; `match-integration/src/run.rs:308-329,393-405,483` | **The tooling does not enforce the order "stage 2 before results".** `stage2` accepts an attempt that is already COMPLETED and only records `issuedBeforeCompletion`. `seal` drops that field and does not refuse a stage 2 issued after completion. The sealed expectation has no stage-2 digest. `play` checks only the format of the ack's `stage2Sha256`. It never opens the stage-2 file or binds it to the chain (genesis, binding digest). It also never confirms `issuedBeforeCompletion: true`. The verifier ignores `anchor/anchor-ack.json` and the `qualifying`/`anchored` fields in `settlement/turns.json`. | Anyone who can write files can write an ack from `admission/deployment-manifest.json` (attemptId plus authority). `play` then emits `anchored: true, qualifying: true`. Stage 2 can be issued after the Match and sealed. **Probe 3:** a stage 2 issued now against 8605 has `issuedBeforeCompletion:false` and status 3. Sealing it gives an expectation byte-identical to qual1's (sha256 `62b0cbc6…d440`). "Qualifying" therefore depends only on orchestrator custody and the manual check in TRUST_ANCHOR_PROCEDURE.md line 58. The tooling does not enforce it. Mitigations: the verifier's genesis-hash check pins the chain, and the native-policy Agents are deterministic. qual1 itself is consistent: stage1 11:07:12, admit 11:07:53, stage2 11:07:59 (`issuedBeforeCompletion:true`, head 27), ack 11:08:31, play 11:08:37–11:10:05. The ack's `stage2Sha256` equals sha256(stage2.json) = `bb1bddc8…4172`. |
| F2 | LOW | `match-integration/src/driver.rs:217-233` (`self.port.clone()`); `market-settlement/src/chain/anvil/mod.rs:44-52` (`tracked: Arc<Mutex<Tracked>>`) | **Live START recovery only partly models a host loss.** The resumed orchestrator gets a clone of the same `AnvilPort`, so it shares the in-memory tracked operations and submissions. Case a ("SUBMITTED, outcome unknown", AfterBroadcast) had in fact already mined: the head block was 34 before and after resume. No OUTCOME_UNKNOWN record exists, and both runs had 0 retries. | Two paths were never run on a live EVM: the true pending/OutcomeUnknown path (an OUTCOME_UNKNOWN record, then a bounded retry, then confirmation) and fresh-process port reconstruction. The evidence label says "same process". It does not say that the port's memory survives. |
| F3 | LOW | `market-settlement/src/orchestrator.rs:1394-1410` (START branch of `track_recovery_operation`) | **No test covers this branch.** Fixture tests skip it (`fixture_only`, line 1452). The live cases never reach `needs_plan`, because the shock was SUBMITTED with rawTx. | Scenario: a fresh process resumes a START shock that is RESERVED while the chain ordinal has advanced (torn SUBMITTED record). The branch rebuilds the shock from `turn-XXXXXX-start-input.json`. Any bug there is unexercised. The failure mode is quarantine (fail-closed), not double settlement. |
| F4 | LOW | `crates/verifier/src/market/reconcile.rs:428-472, 505-507`; `verifier/src/market/journal.rs` | **The verifier checks journal consistency only in part.** It checks the hash chain, that the head equals the AttemptCompleted digest, the ATTEMPT_OPEN binding, the per-Turn START rules and CONFIRMED_SUCCESS for every chain op. It does **not** check: TURN_COMMITTED per Turn, APPLIED per op, ATTEMPT_CLOSED `reasonCode == FINISHED`, the absence of QUARANTINED, RELEASED or OUTCOME_UNKNOWN states, or the spec §3 rules 6 and 7 as a model. `startPrevStateDiffersFromFrames` is skipped silently when FRAMES_SEALED lacks `prevStateDigest`. | A producer journal with a quarantined or released op, or with a missing TURN_COMMITTED, would pass journal consistency, as long as the chain and replay economics reconcile. The ordering claim is producer-recorded either way (disclosed). The economics stay chain- and replay-verified. My own Probe 4 shows that the qual1 journal meets all of these rules. |
| F5 | LOW | `orchestrator.rs:1596-1614`; `chain/anvil/mod.rs:283-289`; `chain/anvil/receipt.rs:35-37` | **Missing receipt.** In production, both "receipt null, tx pending" and "NotSeen right after broadcast" become `OutcomeUnknown(TIMEOUT)`. The driver then retries the same request with bounded backoff (`driver.rs:187-208`), and no Observation is built in the meantime. This agrees with the owner's statement. Two other cases end in `Lookup::Inconsistent` and then quarantine, a terminal fail-closed result, not OutcomeUnknown: a null receipt for a tx the node reports mined, and a null receipt for an op whose `consumed` flag is set and whose settlement log exists. | A transient null receipt from the RPC for a mined tx ends the attempt (quarantine) when a retry would have recovered it. This is safe but costs liveness. The `rpc_faults.rs:136-137` intermittency is a harness race: it calls `port.operation_evidence` directly after `broadcast` and bypasses the orchestrator's resolve/retry. It is not a production defect. |
| F6 | LOW | `crates/verifier/src/market.rs:224-263, 356-372` | **Custody of the capture file is trusted but not anchored.** `verify_contract_match` accepts any capture bytes. The expectation does not commit to the capture. "The verifier's own capture" holds only by procedure, and `trustedFacts` does not name this. | A forged `chain-capture.v1.json` handed to `--verify-contract-match` would be trusted. Mitigation: Probe 6 re-captured from 8605 and got a byte-identical file (sha256 `728940c5…dbb6`). |
| F7 | INFO | qual1 evidence; verifier tests | **Scenario coverage of qual1.** It had 0 rejected intents, no bankruptcy, no zero-realized shock, no OutcomeUnknown and no settlements sharing a block. The parity method compares every event, every Observation, the per-Turn state digests, the final state and the evidence bytes, so it would cover those dimensions if they occurred. The contract-backed qualifying run does not exercise them. The verifier's negatives use the non-gated smoke1 fixture. No committed positive START-gated fixture exists. | None for qual1. This is a regression-coverage note. |
| F8 | INFO | `orchestrator.rs:345-349` | `start_events` ends at the last `OBSERVATION_ISSUED`. If no Seat is ACTIVE, `startEvents` is empty and `startDigest` commits only to `postStart`. The shock op's id and JSON are still compared, so the residual risk is negligible. | n/a |
| F9 | INFO | `market.rs:165-178`, `reconcile.rs:21-23` | Observation timing is producer-recorded (disclosed: `ordering.observationTiming.chainProven: false`). Consider a producer that settles in the legacy order (shock after frames but before swaps), forges the journal order and commits that digest in `complete()`. The verifier would accept it. This limit is disclosed and inherent to TRUSTED_LOCAL_RPC. | Disclosed. |

## What I checked, per guarantee

**1. START-gate correctness: PASS.** `settle_start` (orchestrator.rs:733-874) runs these steps in order:
- Checks: mode, ended, identity, scenario range, EngineStart, dry shape (`is_dry_request`), Turn not yet framed or committed, continuity (fresh only), chain-view fence.
- Derives the dry plan. For the first Turn it also checks genesis.
- Checks that the dry pools equal the post-START pools.
- Fresh seal: `check_pre_start` (unconsumed slot, chain equals prior Engine pools) **before** START_SEALED (line 788 → 795). The dry input is written once.
- PREPARED (808), then `settle_op` (838).
- G1, plus "the shock log is the confirmed receipt" (847).
- Chain reserves equal the post-START pools (855-862).
- Ordinal is committed + 1 (865).
- Only then `StartSettled` (872).

The runner calls this before observations exist (see 2). `run_turn` with the gate refuses a Turn that lacks START_SEALED or whose shock is not confirmed (992-995, 926-962). The journal model enforces START ordering: journal.rs:541-566 (refused after FRAMES_SEALED or TURN_COMMITTED, the next-Turn rule, quarantine and fence), 578-587 (FRAMES_SEALED requires the named shock settled), 636-667 (only the named shock, as the Turn's first op, may be PREPARED under START_SEALED alone) and 483 (FINISHED refused while a START is open). An unresolved shock blocks observations: `settle_start` returns Err and `driver.start` returns Err (driver.rs:397-404). `play.rs:263-272` propagates it with `?` before line 275.

**2. Observation ordering: PASS.** In `play.rs:263-345`, `driver.start(turn, …)` runs right after the pure dry step. Observations are built at 275 and delivered at 309, only after `start` returns Ok. Retries on OutcomeUnknown happen inside `start` (`with_retry`, driver.rs:187-208), so nothing is published meanwhile. Budget exhaustion aborts the Match with no native fallback. The non-start-gate build is labeled `LEGACY_RUN_TURN_NOT_QUALIFYING`, and `qualifying` requires `START_GATED` (run.rs:483). Unit test `play_with_driver_error_aborts_without_fallback` confirms that no Seat receives an Observation after a refused START. qual1 `callOrder` (dev-recovery1) is `start:t, startOk:t, real:t` for every t.

**3. Exactly-once shock settlement: PASS** (see F2/F3 for coverage).
- START_SEALED precedes PREPARED, and every signature passes `require_ordinal`, `check_shocks_before_signing` and `check_unjournaled`.
- On recovery, `settle_op` returns immediately for CONFIRMED_SUCCESS (1255). RESERVED is adopted by lookup, and SUBMITTED is resolved by lookup or by a byte-identical rebroadcast.
- In `run_turn`, the confirmed START shock is excluded from the "untouched" check (1090-1095) and is not resubmitted.
- Fixture coverage: `a_crash_at_every_start_boundary_recovers_with_exactly_one_shock` covers BeforeReserve, AfterReserve, BeforeJournalSubmitted, BeforeBroadcast, AfterBroadcast and AfterMined.
- Live: dev-recovery1. Probe 4 shows exactly one SUBMITTED and one APPLIED for each of 45 ops in both qual1 and dev-recovery1.
- On chain: the qual1 producer readback and the verifier find one ShockApplied per slot and dense ordinals 1..45.

**4. Exactly-once economic application: PASS.** The dry step is a pure `economy_engine::step`. The runner's state advances only from `real["state"]` (play.rs:352). The real plan must reproduce `startDigest`, the shock op id and the shock JSON, or the attempt is quarantined (`check_real_against_start`). APPLIED is written once per op at `apply`. qual1 has 45 PREPARED, 45 CONFIRMED_SUCCESS and 45 APPLIED, and parity reports NO_DIFFERENCE. The pure-step replay of sealed inputs is IDENTICAL for all 60 Turns.

**5. Recovery boundaries: PASS with F3.** The writer, reload and `verify_journal_dir` share `Model::check` (the spec §3 rules are implemented as listed). A torn PREPARED of the START shock is re-registered (fixture `a_crash_between_start_sealed_and_the_shock_prepared_record_recovers`). Resume rebuilds an outstanding START shock from the start input. The code is correct by reading, but no test reaches it (F3).

**6. Independent verifier: PASS with F4/F6/F9.**
- A: the verifier's own retail replay (`replay::run`), which has no dependency on economy-engine or any producer crate (`dependencies.test.cjs` now forbids market-settlement, identity and match-integration). It also recomputes fills and shocks independently from the Ruleset and its own scenario draw (expect.rs).
- C: its own capture over RPC (capture.rs). Blocks, txs and receipts come from the chain from genesis to head, and state is read at points chosen by the verifier. It checks genesis, parent links, positions, emitters, signer vs operator, and the calldata, commitment and event joins.
- B: binds identities, keys and payloads recomputed by the verifier to the chain ops. It checks bijection, chain order equal to replay order, dense ordinals, N-1/N reserves, custody invariants, terminal books, and producer claims as cross-checks only.
- Negatives in `negatives.rs` cover the asked cases: missing START_SEALED (smoke1), shock after frames, reordered ops (OPERATION_ORDER_MISMATCH / SHOCK_AFTER_SWAP), forged or swapped receipts, test doubles, duplicate settlement, wrong genesis or reset node, unscheduled shock, rejected intent.
- The producer can still forge observation timing (F9, disclosed).

**7. Trust anchor: F1.** Stage 1 comes only from the issued manifest and the Ruleset (checks the Ruleset digest). Stage 2 comes from chain logs and `attempt()` state. Seal adds only the bundleSha256 (Probe 2/3 confirm this, and also confirm that it ignores `issuedBeforeCompletion`). The `play` barrier rests on an unauthenticated ack that is not bound to stage 2, and `play` trusts `ack.stage2Sha256`. Impact: "qualifying" rests on custody alone (F1).

**8. Receipt provenance: PASS.** `AnvilPort::lookup` derives confirmation from the hook's `consumed(opId)`, the settlement logs and `eth_getTransactionReceipt` with block, position and status checks (receipt.rs:33-47). Producer `operation_evidence` reads the chain. The verifier uses only its own capture: `NOT_CHAIN_EVIDENCE` for any claimed tx that is not in the captured blocks, and test-double markers are refused.

**9. Rotation, fencing, settlement after completion: PASS.** chain.rs:243-327: operators are tracked from `OperatorsRotated` and cross-checked with `attempt()` at each touching block (OPERATOR_STATE_MISMATCH, SIGNER_NOT_OPERATOR). A rotation after completion gives AUTHORITY_EFFECT_AFTER_COMPLETION. A FENCE call, an AttemptFenced log or a FENCED status gives ATTEMPT_NOT_COMPLETED. A settlement after completion gives SETTLEMENT_AFTER_COMPLETION (reconcile.rs:195-197). Negatives exist on real fork captures.

**10. Native parity: PASS (method complete; F7 coverage).** parity.rs compares every event, every Observation, every input and frame, the per-Turn state digests (rebuilt by pure step), final marks, terminal balances, the full final state, evidence bytes, chain books per Turn, and a pure-step replay of sealed inputs. Full state and event equality per Turn covers capital, inventory, reserves, fees, tool attempts, rejections, facilities, production, manufacturing, retail, NPC purchases, charges, bankruptcy and scores. qual1: 2805/2805 events, 360/360 observations, 513/513 inputs, 60/60 digests equal, 60/60 chain books equal, 60/60 sealed replays IDENTICAL.

**11. Lifecycle: PASS.**
- Journal (Probe 4): 60 START_SEALED, FRAMES_SEALED, PLAN_COMPUTED and TURN_COMMITTED; no OUTCOME_UNKNOWN, QUARANTINED or RELEASED; ATTEMPT_CLOSED `FINISHED`, lastTurn 60. The head `0x1fe10acd…4ec8` equals the AttemptCompleted data.
- Chain (Probe 1): head 0x49 (73), the completion block. Exactly one AttemptCompleted, receipt status 0x1, genesis `0xf7efc3db…f1d4`, nothing after completion.
- The verifier checks terminal books at the completion block and at the head.
- Re-verification reproduced `CONTRACT_BACKED_VERIFIED` byte-identically (Probe 5).

## Live START recovery cases: live EVM or fixture

| Case | Live EVM (dev-recovery1, Anvil 8603, one process, orchestrator dropped and resumed from journal, shared port memory) | Fixture (TestChain TEST DOUBLE, `tests/start_gate.rs`) | Live gate test `tests/anvil_live/start_gate.rs` |
|---|---|---|---|
| Shock submitted, outcome unknown | **Live**, Turn 9, crash at AfterBroadcast. The tx had in fact already mined (head 34 before and after resume). Resumed, then `settle_start` gave CONFIRMED_SUCCESS: ordinal 6→7, 1 ShockApplied, 1 SUBMITTED, books equal to post-START. A real pending/OUTCOME_UNKNOWN record and the retry were **not** exercised (F2). | `a_crash_at_every_start_boundary…` (AfterBroadcast plus 5 other points); `require_start_gate_refuses_run_turn…` (AfterReserve: `run_turn` refused) | Not covered (happy path only) |
| Shock confirmed before START_SEALED persisted | **Not possible by construction**: START_SEALED (795) is appended before PREPARED (808) and before any reserve, sign or broadcast. A slot already consumed without START_SEALED would be quarantined by `check_pre_start` → `check_unjournaled` (UnjournaledSubmission), and resume would refuse an ordinal ahead of the journal. **No live test, and no START-specific fixture test of an unjournaled START shock.** The nearest live case is case b (Turn 34, AfterMined: mined, CONFIRMED_SUCCESS not persisted). Recovered: ordinal 27→28, 1 log, 1 SUBMITTED. | AfterMined in `a_crash_at_every_start_boundary…`; PART drift before START in `settle_start_reconciles…` (ReserveDivergence) | Not covered |
| START_SEALED persisted before observations delivered | **Live**, Turn 36 (case c): `settle_start` OK, host loss, resume, `settle_start` again was idempotent (same result, same head and ordinal), then observations and `run_turn` committed. Chain books equal the Engine books at commit. | `a_crash_at_every_start_boundary…` second pass (`settle_start` again appends nothing, then `run_turn`); `an_unscheduled_turn…` (idempotence); `a_crash_between_start_sealed_and_the_shock_prepared_record_recovers` (torn PREPARED) | Not covered |

`tests/anvil_live/start_gate.rs` is live EVM, but it covers only the happy path: Turns 1/3 scheduled and Turn 2 unscheduled. It covers gate refusal, START before frames, one tx per shock, the dense shared ordinal and the shock mined before swaps. It has no crash or recovery. All recovery tests in `tests/start_gate.rs` are fixture (TestChain, `fixture_only`). dev-recovery1 completed 60 Turns (`allCasesExactlyOnceAndReconciled: true`, parity NO_DIFFERENCE, non-qualifying). Its first attempt failed at export (ATTEMPT1_NOTE.txt) and was kept as non-evidence.

## Probes run (outputs in `review/probes/`)

| # | Command | Exit | Result |
|---|---|---|---|
| 1 | `curl` JSON-RPC to 127.0.0.1:8605: `eth_blockNumber`, `eth_getBlockByNumber 0x0`, `eth_getLogs` AttemptCompleted, `eth_getTransactionReceipt` completion tx | 0 | head 0x49; genesis 0xf7efc3db…f1d4; 1 AttemptCompleted in block 0x49; status 0x1 |
| 2 | `verifier.exe --seal-expectation stage2-post-completion.json <qual1 bundle> sealed-post-completion.json` (qual1 stage 2 edited to `issuedBeforeCompletion:false`, status 3) | 0 | sha256 62b0cbc6…d440, identical to the qual1 expectation (F1) |
| 3 | `verifier.exe --issue-expectation-stage2 qual1/stage1.json 8605 0x8464…18bc stage2-now.json`, then `--seal-expectation` | 0 / 0 | stage 2 issued after completion (`false`, status 3); the seal is identical to the qual1 expectation (F1) |
| 4 | `python journal_probe.py <qual1 journal>` and `<dev-recovery1 journal>` (independent hash chain plus per-Turn START/shock/commit ordering plus one SUBMITTED and APPLIED per op) | 0 / 0 | hash chain OK; 0 violations; 45 ops; FINISHED |
| 5 | `verifier.exe --verify-contract-match <qual1 bundle> qual1/chain-capture.v1.json qual1/expectation.json` | 0 | report byte-equal to `qual1/report.json`; A/B/C PASS; CONTRACT_BACKED_VERIFIED |
| 6 | `verifier.exe --capture-contract-chain 8605 <qual1 bundle> qual1/expectation.json capture-now.json` | 0 | 74 blocks, 1808 RPC calls; sha256 728940c5…dbb6, identical to the qual1 capture |

The verifier binary used was `prep/target-a/debug/verifier.exe` (sha256 e0b38ee8…12f5, matching `authorization-digests.txt`). No cargo build was started, so the build lock was not taken.

## Not checked

- Worker D (`export_final.rs`) and Worker E (Utopia_Deployment tools), as instructed. `rpc_faults.rs` beyond the production missing-receipt path.
- No cargo test suites were run. I relied on the reported counts plus probes 2-6. No mutation testing.
- `crates/match-runner/src/replay/local.rs`, the `match-integration` modules `deploy.rs`, `fixture.rs`, `config.rs`, `node.rs`, `calibration.rs` and `bundle.rs`, and the verifier modules `abi.rs`, `identity.rs` and `model.rs` (encodings) were not reviewed line by line.
- The verifier's pre-existing retail `replay::run` and `retail_scenario` (treated as qualified prior art), Solidity and contract runtime code (NOT_CLAIMED case 6), U1/U2 settlement internals outside the diff (resolve, rebroadcast and after_failure semantics).
- `U3U4_SHARED_EVIDENCE_PROFILE.md` was not checked clause by clause against the code, and the viewer compatibility notes were not read.
- Fresh-process recovery against a live node, and a true pending-transaction OutcomeUnknown on a live node (not exercised by any evidence, F2/F3).

## Follow-up review (coordinator tasks 1-3, read-only)

### 1. Intermittent `rpc_faults.rs:137`: conclusion **TEST-ONLY timing assumption, not a production defect**

- **Evidence.**
  - `orch-c-live.log`:53-54 failed in the full live suite (241.7 s, 17/18) with `Rejected("no verified settlement receipt")` at 137:53.
  - `orch-diag-rf-1..5.log`: 5 of 5 isolated runs pass (5.5–14.9 s).
- **Mechanism.**
  - The harness Anvil runs with the default automine (`anvil_live.rs:84`: no `--block-time` and no `--no-mining`).
  - `AnvilPort::broadcast` (`chain/anvil/mod.rs:431-436`) returns as soon as `eth_sendRawTransaction` returns the hash.
  - Anvil seals the automined block asynchronously. Under suite load, the next read can still see `consumed == 0` with no logs, so `lookup` (`:438-444`) falls to `known_transactions`. That returns Pending (tx known, `blockHash` null) or NotSeen (`:283-302`).
  - `operation_evidence` (`:261`) then maps any non-Confirmed lookup to `Rejected("no verified settlement receipt")`. That is exactly the observed error.
- **Why production is unaffected.** The orchestrator never calls `operation_evidence` straight after a broadcast.
  - `settle_op` sets `just_broadcast`, and `resolve` maps Pending or NotSeen to `OutcomeUnknown(TIMEOUT)` (`orchestrator.rs:1612-1614`).
  - The driver retries the same request with bounded backoff and builds no Observation meanwhile (`driver.rs:187-208`).
  - `operation_evidence` is used in export only after commit (`run.rs:573`), when every op is CONFIRMED_SUCCESS.
  - qual1 and dev-recovery1 both completed 60 Turns with 0 retries. The U2 test `live_pending_transaction_is_outcome_unknown_and_keeps_the_ledger_uncommitted` covers the production pending path.
  - The F5 caveat stands: a null receipt for a mined or consumed op is quarantined (fail-closed). That case does not arise here.
- **Proposed correction (not applied):** `review/rpc_faults_proposed.diff`.
  - It is a test-only bounded wait (100 × 50 ms) on the port's own `lookup` that continues only on Pending or NotSeen and panics on anything else.
  - Every assertion is kept: M21 at :132, `operation_evidence`, txHash, receiptStatus, and all five relay faults. Receipt provenance is unchanged.
  - When the bound expires, line 137 fails as it does today.
  - No production change.

### 2. U3 boundary results
Source: `prep/logs-a/s4-test-1.log`, verifier lib suite `test result: ok. 122 passed; 0 failed` (plus market_routes 5 passed). Fork fixtures `crates/verifier/tests/fixtures/market/forks/capture-{rotation,fence,shared}.v1.json` are byte-identical (sha256 bc9c8e61…, 2db7321f…, 399760b7…) to `prep/a2/forks/`. They are real Anvil forks of the smoke1 node, recorded in `forks/provenance.json`.

| Boundary | Executed test | Result | Evidence type |
|---|---|---|---|
| Operator rotation (authorized) | `market::negatives::authorized_operator_rotation_on_a_real_chain_is_accepted` | PASSED (only smoke1's baseline START_GATE_VIOLATION remains; 1 reverted old-operator tx; 45 settlements) | REAL fork capture (rotation, blocks 72-75) |
| Unauthorized signer / hidden rotation | `market::negatives::unauthorized_signer_after_rotation` | PASSED (SIGNER_NOT_OPERATOR, OPERATOR_STATE_MISMATCH) | Real rotation capture **edited** (signer or state forged), so this is synthetic perturbation of real evidence |
| Deployment fencing | `market::negatives::fenced_attempt_on_a_real_chain_is_refused` | PASSED (ATTEMPT_NOT_COMPLETED; B NOT_EVALUATED; projection VERIFICATION_FAILED/INCOMPLETE) | REAL fork capture (fence, block 72 fence, block 73 replayed swap reverted NotAdmitted) |
| Settlement after completion | `market::negatives::settlement_after_completion` | PASSED (SETTLEMENT_AFTER_COMPLETION; onChain FAIL) | SYNTHETIC: smoke1 capture with completion repositioned before the Turn-58 swap. The real-chain analogue is the fence fork, where the post-terminal swap reverted |
| Authority effect after completion | `market::negatives::authority_rotation_after_completion` | PASSED (AUTHORITY_EFFECT_AFTER_COMPLETION, sole code) | SYNTHETIC chain view: a real rotation tx/receipt appended after AttemptCompleted (labeled SYNTHETIC in the test) |
| Case 6 (runtime code) | `market::negatives::runtime_code_missing_or_changed` | PASSED for the claimed part (RUNTIME_CODE_MISSING / RUNTIME_CODE_CHANGED). **NOT_CLAIMED** for an approved-build allowlist (a recompiled admitted hook is not detected) | Synthetic edits of smoke1 capture code hashes |
| Case 8 (PoolKey fee/currency) | `market::negatives::pool_key_with_changed_fee_or_currency` | PASSED (CALLDATA_BINDING_MISMATCH for fee, currency and unsorted key) | Synthetic consistent rewrite of smoke1 calldata and events |
| Case 19 (shared block) | `market::negatives::shared_block_settlements_on_a_real_chain_fail_closed` | PASSED as fail-closed (SHARED_BLOCK_STATE_UNAVAILABLE; shifted order gives OPERATION_ORDER_MISMATCH + ORDINAL_GAP). **NOT_CLAIMED** for intra-block reconstruction | REAL fork capture (shared, `--no-mining`, two swaps in block 71); the shifted variant is an edit |

Note: all fork negatives use the non-gated smoke1 bundle, so START_GATE_VIOLATION is always present as the baseline. The assertions check the specific boundary code. I did not re-run these tests; the results come from the recorded log.

### 3. Worker D export-final (`src/export_final.rs`, `tests/export_final.rs`, `main.rs`/`lib.rs`) and `prep/qual1-final`: **ACCEPTABLE, with notes**

- **Identity binding: PASS.**
  - `check_identities` (`:117-148`) re-derives logicalMatchId, attempt and attemptId from the manifest and binds the deployment manifest's authority, binding digest, scenario, domain, Ruleset and manifest digests to both the expectation and the report anchors.
  - `check_capture` (`:150-191`) decodes AttemptAdmitted from the capture and requires `binding == id.binding()` and the digest. It also checks AttemptCompleted topics and data against the journal digest and block hash.
- **Independent report only: PASS, with a limit.**
  - Report, viewer, capture and expectation must lie outside the bundle (`:84-88`).
  - The report must be the v1 contract report with CONTRACT_BACKED_VERIFIED, A/B/C PASS and no failed checks (`:99-110`).
  - The viewer must equal the exact projection of that report (`:193-209`).
  - The producer's own PENDING report is refused (test `producer_verification_is_refused`).
  - Limit: export does **not** re-run the verifier or authenticate the report (no signature or capture hash; stated in the module doc). A forged report that is internally consistent with the expectation, bundle and capture would be published. Provenance therefore rests on the release path, as with F1/F6.
- **Sealed bundle untouched: PASS.**
  - Indexed files are read with reparse/symlink refusal and hash-checked against `bundle.json` (`:47-82`), then re-checked after writing (`:315-317`). Output inside the bundle is refused.
  - Verified: `diff -r qual1/out/contract-match-v1 qual1-final/contract-match-v1` shows no difference.
  - The verified replay files are written at the publication root (`replay/…`). The bundle's own producer `replay/` files are kept unchanged inside the copy.
- **No fabricated calibration: PASS.** It requires the indexed calibration report `overallResult == NOT_CALIBRATED` and uses its typed digest (`:280-284`). qual1-final `calibration-report.json` is NOT_CALIBRATED.
- **Status labels: PASS.**
  - `publication-manifest.json`: profile TRUSTED_LOCAL_RPC, verificationStatus CONTRACT_BACKED_VERIFIED, labels EXECUTION_NOT_VERIFIED / UNCALIBRATED / RANKED_NOT_AUTHORIZED.
  - The replay viewer input carries EXHIBITION, NOT_CALIBRATED and TRACE_VERIFIED, and no longer carries CONTRACT_VERIFICATION_PENDING.
- **Reproducibility: PASS.**
  - `diff -r qual1-final qual1-final-repro` shows no difference.
  - All 29 manifest rows hash-match, with no unlisted and no missing files.
  - report, viewer, capture and expectation are byte-identical to `prep/qual1/`, and the report equals my Probe 5 re-verification.
  - Publication manifest sha256 dc723b71…b4.
- **Notes (LOW).**
  - The `qualifying` gate (`:246`) reads the producer's self-asserted `settlement/turns.json` flag (see F1). It is not evidence of anchoring.
  - `check_capture` checks only the admission and completion events in the capture and otherwise relies on the report.
  - The test list covers valid publication, missing or altered report, wrong match/attempt/chain/genesis/deployment, altered bundle, wrong index anchor, unverified or producer report, wrong projection, smoke1 refused, reproducibility and the sealed bundle unchanged. I did not run these tests.

### Worker E `Utopia_Deployment/tools/deployment/evidence.py` smoke classification: **PASS**
- Smoke is now identified by `SMOKE_INDEX_SHA256 = aba64696…` (bundle index digest), with the binding digest and `SMOKE_GENESIS 0xa80833da…` confirmed (`:18-20, 271-275`). attemptId is no longer used, which fixes the qual1 KNOWN_SMOKE misclassification.
- The binding digest `0x5b53155f…` is shared with qual1 because it is deterministic. That is harmless, because the gate keys on the index digest.
- A re-indexed smoke bundle escapes the smoke branch but cannot pass `completed`. That branch requires a CONTRACT_BACKED_VERIFIED report, a fully projected replay and completed provenance (`:298-302`), so it fails closed.
- Not run. The `Utopia_Deployment` tree is untracked (no git baseline to diff against).

## Re-review (F1/recovery/qual2) — verdict **PASS_WITH_FINDINGS** (F1 closed; no CRITICAL, HIGH or MEDIUM remains)

### 1. F1 enforcement (Worker F): CLOSED
- **Signed acknowledgement.** `anchor_wire` (`verifier/src/market/acknowledgement.rs`) defines `utopia-contract-anchor-ack/v2`.
  - `verify` requires canonical ack bytes, and `sha(stage1) == pin`, where the pin is the external stage-1 digest.
  - The signer is pinned by `stage1.ackSigner` and covered by the pin.
  - It requires `ack.stage2Sha256 == sha(stage2)`. It rebuilds the payload from stage1+stage2+executables and requires it to equal the ack.
  - The signature is checked with `cast wallet verify --address <pinned signer>`.
  - Legacy v1 or unsigned acks are refused (`LEGACY_UNSIGNED`, `ANCHOR_ACK_UNSIGNED`).
- **Stage 2 refuses completed or advanced attempts.** `stage2` requires `STATUS_ADMITTED`, a zero journal digest and the admitted operators (`anchor.rs:103-108`). `read_admission`/`require_unplayed` require `lastOrdinal == 0` at admission and at head, `head == admission block` and a stable head (`:168-204`). `payload` also re-checks `issuedBeforeCompletion`, status 1, ordinal 0 and head equal to admission.
- **Seal.** The old `--seal-expectation` (stage2 only) now always fails with `ANCHOR_ACK_MISSING` (`anchor.rs:234-237`).
  - `seal_signed_expectation` verifies the ack.
  - It requires the bundle's `anchor/stage1|stage2|anchor-ack.json` to be byte-equal to the files supplied.
  - It re-reads the admission over RPC (it must equal stage 2), requires COMPLETED with head past admission, and requires the completion `journalDigest` to equal the authority state (`anchor.rs:271-292`; `trust.rs:101-115`).
- **`play` checks before any Agent spawns** (`run.rs:376-425`), in this order:
  1. Verify the ack (signature plus pin).
  2. Check its own executable sha and the native-policy sha against the signed executables.
  3. Check the Match identities, the admission record vs the signed fields, and the admission genesis.
  4. Check that the trusted `cast` equals the configured Foundry `cast`.
  5. Check the RPC genesis and that head equals the signed admission block.
  6. `attach`, then `check_live` (authority, binding, admission tx/block/blockHash, operators, ordinal 0, head).
  7. Only then `seat_identities` and `settle_and_export`.
  `run` (recovery exercise) goes through the same barrier.
- **The verifier no longer trusts the producer's `qualifying` flag.** There is no reference to it in `crates/verifier`. `verify_authorized_contract_match` (`trust.rs:152-180`) sets `overall: REJECTED` unless the anchor checks pass. Those checks are:
  - the external pin;
  - signature verification;
  - signed fields equal the expectation;
  - the signed `verifierSha256` equals the running verifier;
  - the manifest seed and every Seat `artifactSha256` equal the signed values;
  - the deployment manifest equals the signed fields;
  - the capture's admission block, blockHash, binding, operators, ADMITTED status and ordinal 0 equal the signed fields (`anchor.rs:294-316`).
- **Producer substitution.** A producer with its own key and its own stage1/stage2/ack produces a stage-1 digest that differs from the external pin, so the verifier returns `ANCHOR_STAGE1_DIGEST`. Without a pin it returns `ANCHOR_STAGE1_PIN_REQUIRED`. Probe on qual2: wrong pin gives REJECTED/`ANCHOR_STAGE1_DIGEST`; no pin gives REJECTED/`ANCHOR_STAGE1_PIN_REQUIRED`.
- **Capture digest.** `report.captureSha256` is computed from the exact bytes checked. Export requires it (`export_final.rs:265`) together with `anchor.ackVerified/status/signer/stage1/stage2` (`:280-282`), and writes `captureSha256` into the publication manifest (`:320`).
- **Residual: can a file-writing producer without the orchestrator key and the pin still get a qualifying verification?** Not found. Residuals (all LOW):
  - (a) The signature check runs an external `cast` taken from `UTOPIA_ANCHOR_CAST` or the first `cast` on PATH. It is not pinned by digest. Someone able to write a `cast` into the verifier host's PATH or environment could make the check always pass. Mitigation: the orchestrator controls the host. Pinning the cast sha in the ack, or verifying secp256k1 in-process, would close this.
  - (b) The verifier cannot tell a recovery-exercise bundle (`recoveryTest:true`, `qualifying:false`) from a qualifying one, because both carry a valid signed ack. The orchestrator's decision to sign is the control.
  - (c) The ordering of signing relative to play rests on the orchestrator's wall clock and node control. This is disclosed in `trustedFacts`.
  - (d) `agentcapitalMatchSha256` is self-checked by `play`. The verifier checks only `verifierSha256` and the native-policy sha (via Seat artifacts).
- **qual1** is now LEGACY: with no anchor files and no pin it is REJECTED. This is by design.

### 2. Worker G START recovery (`tests/anvil_live/start_recovery.rs`, spec §2 Recovery)
- **Invariant (orchestrator.rs).** The steps run in this order:
  1. `check_pre_start` (`track_operation` + `check_unjournaled`, reserves equal prior) at 788.
  2. Write the dry input once, then append START_SEALED at 795.
  3. PREPARED at 808, then `settle_op` at 838 (`reserve`, then `submit`, which persists SUBMITTED with rawTx before broadcast).
  4. CONFIRMED_SUCCESS after the receipt is verified.
  Recovery case 2 ("shock confirmed before START_SEALED persisted") therefore cannot be reached through `settle_start`: no sign or broadcast happens before START_SEALED is durable. A slot consumed externally before the seal is refused at step 1.
- **The quarantine test is meaningful.** In `live_quarantines_shock_sent_outside_start_without_a_seal`:
  - It sends the real `executeShock` calldata from the real shock operator on live Anvil, with `consumed == true` and ordinal 1.
  - A checkpoint panics if reservation is ever reached.
  - `settle_start` returns `Quarantined{UnjournaledSubmission, op}` and the attempt is FENCED, with no START_SEALED and no op registered. The journal is ATTEMPT_OPEN plus ATTEMPT_CLOSED `UNJOURNALED_SUBMISSION`.
  - A fresh port with resume refuses both `settle_start` and `run_turn`. The chain is unchanged (1 shock log).
- **Recovery tests.**
  - `live_reopens_pending_start_before_observations`: automine off, crash at AfterBroadcast, the tx pending in the mempool.
    - The original orchestrator and every clone of its port are dropped. A **fresh `AnvilPort`** (`node.reconnect`) and `Orchestrator::resume` follow.
    - `settle_start` returns OutcomeUnknown, and `run_turn` is refused as not confirmed. No frames and no observations exist.
    - After mining, it confirms with 1 submission. History is PREPARED, RESERVED, SUBMITTED, OUTCOME_UNKNOWN, CONFIRMED_SUCCESS, APPLIED.
    - It covers the real pending path that F2 said was missing.
  - `live_reopens_confirmed_start_before_observations`: idempotent reopen with the same `StartSettled` and the journal unchanged.
  - Both tests assert ordinals and books.
- **Label.** This is durable-state reconstruction in the same test process: a new orchestrator and a new port on the same live Anvil. It is **FRESH_PROCESS_RECOVERY_NOT_TESTED**, which is correct.
- **F2:** partly addressed. The fresh port and the true pending path are now covered.
- **F3 stays open (LOW).** Neither test reaches the START branch of `track_recovery_operation` (orchestrator.rs:1394-1410). In both, the chain ordinal equals the confirmed count at resume, so `needs_plan` is not reached.

### 3. Applied `rpc_faults.rs` change: PASS
`git diff da6b5df` on `tests/anvil_live/rpc_faults.rs` gives +11/-0 and matches `review/rpc_faults_applied.diff`:
- a bounded wait (100 × 50 ms) on `port.lookup`;
- it continues only on Pending or NotSeen, and anything else panics;
- an explicit `assert!(confirmed, …)` is added.
No line was deleted and no assertion was weakened. This is stricter than my proposed diff, because of the explicit assert. No production change.

### 4. qual2 evidence: PASS
- **Trust anchor.**
  - Stage 1 sha `4905ca4a…bc3` has ackSigner `0x6acd4094…4b20`.
  - Stage 2: `issuedBeforeCompletion:true`, status 1, `lastOrdinalAtIssue` 0, `headBlockAtIssue` 27 = `admissionBlock`, genesis `0x9720e3b7…29b9`.
  - Ack: v2, signer as in stage 1, `verifierSha256` 7e05e663… equals `prep/target-f/debug/verifier.exe`.
- **Report.** CONTRACT_BACKED_VERIFIED, A/B/C PASS, `failedChecks` [], `anchor.ackVerified: true`, status VERIFIED, `captureSha256` 2e706ed1….
- **Probes** (read-only RPC on 8606; outputs in `review/probes/qual2-*`):
  - Head is 0x49.
  - A fresh `--capture-contract-chain 8606` gives sha **2e706ed18bae…b430**, identical to `prep/qual2/chain-capture.v1.json`.
  - Re-verify with the pin gives a report byte-equal to `prep/qual2/report.json`.
  - No pin gives REJECTED (`ANCHOR_STAGE1_PIN_REQUIRED`). The qual1 stage-1 pin gives REJECTED (`ANCHOR_STAGE1_DIGEST`).
- **Publication `qual2-final`.**
  - The bundle copy is identical to `runs/qual2/out/contract-match-v1`.
  - report, viewer, capture and expectation are byte-equal to `prep/qual2/`.
  - All 31 manifest rows hash-match. The manifest carries `captureSha256`, TRUSTED_LOCAL_RPC, CONTRACT_BACKED_VERIFIED, EXECUTION_NOT_VERIFIED, UNCALIBRATED and RANKED_NOT_AUTHORIZED.
  - Bundle: `startGate` ORCHESTRATOR_START_GATE_BEFORE_OBSERVATIONS, `qualifying` true, `recoveryTest` false.
- **Not inspected beyond listing:** `qual2-packaged`. Cargo tests were not re-run, and the Worker G tests were not re-run.

### Remaining minor findings (all LOW)
- F1 residuals (a) an unpinned `cast` used for signature verification, and (b) recovery bundles cannot be told apart from qualifying ones by the verifier.
- F3: the fresh-process START reconstruction branch is untested.
- F4: the verifier's journal checks are partial.
- F5: a null receipt for a mined or consumed op quarantines the attempt.
- F7: scenario coverage.
