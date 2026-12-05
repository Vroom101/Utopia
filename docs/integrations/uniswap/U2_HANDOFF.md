
### Checkpoint 3 correction review (2026-12-05): PASS_WITH_FINDINGS
Independent Claude Opus HIGH reviewer (not the fixer, not the Workstream A reviewer). Reviewed source: `scratchpad/review-a2/snapshot.sha256` (ff3ba548..., 37 files), `journal.rs` b0ce60b1.... Report: `evidence/U2_CP3_CORRECTION_REVIEW_REPORT.md`; probes and logs: `evidence/U2_CP3_CORRECTION_REVIEW_probes/`.
- A-1, A-2, A-3: CLOSED on append, reload, the strict verifier and the direct API.
- The fixer's RED (6/6 on 59a0aaee), GREEN and mutation kill sets all reproduce. The reviewer added mutants M4b, M4c and M5c..M5e (all killed); M6 is killed by the full suite. The original F-A..F-E mutants are still killed, except the equivalent M1a. Suite in the copy: 194 passed, plus the git-only guard test.
- CP3C-1 (MINOR; the reviewer called it "N-1", renamed to avoid clashing with the earlier N-1): the replay rationale for the Applied reload scope is wrong for FENCED journals (they never replay). It fails closed: status Fenced, never Completed, spendable 0. Resolution: the spec Publications row now states the real reason. The `open_mode` code comment is left unchanged so the reviewed source stays byte-identical (documentation residual).
- Remaining residuals (accepted, fail closed): forged records after the fence point are not distinguishable on reload (the marker has no sequence number); the check-then-write marker gap; Unix publication paths untested; real concurrent marker race untested.
- **Checkpoint 3 independent review gate: SATISFIED for `market-settlement` at journal.rs b0ce60b1 / snapshot ff3ba548.** This verdict does not carry forward: the Checkpoint 4 changes to `market-settlement` (V2 identity, unified ordinal, deadline, ShockOp, receipts, Anvil port) need their own independent review.

### Worker B stop and continuation (2026-12-05)
The user stopped Worker B during its mutation run. It left mutant M09 (`rawGenesisMgc` check disabled, line 332) in `src/DeploymentAuthority.sol`. The orchestrator restored the file from Worker B's saved original (`scratchpad/workerB/mut/orig`, sha256 3ddc3802...; custodian 3c52f693... unchanged), verified both hashes, and confirmed the protected sources are unchanged. Mutants M01..M08 had all been killed. The stopped agent could not be resumed. At the user's request, a new Claude Opus HIGH worker (B2) is finishing the remaining mutants (one per command, with a restore and hash check after each), the final verification and Worker B's report. Worker B's last full run (11:42): forge 252 passed, 0 failed, 26 suites.

### Owner continuation instruction (2026-12-05): reconciliation against current state
The owner instructed: keep the existing Opus HIGH workers, do not duplicate implementation workers, make A-1..A-3 mandatory, inspect the `review_r3.rs` change, qualify F-2 and V2, coordinate builds, and run two fresh independent reviewers (A: journal; B: F-2, V2, firstTurn, authority and custody) on stable snapshots before Checkpoint 4. Status against each point:
- **Workers.** The A-1..A-3 fixer had already finished. Worker B had been stopped by the user and could not be resumed; at the user's explicit request one replacement (B2, Opus HIGH) is finishing B's remaining verification. It is the only implementation worker now running; no duplicate was launched.
- **A-1** (consistent completion semantics): append refuses FINISHED over an unpublished committed Turn; reload of a FINISHED journal checks every committed Turn; resume of such an attempt fails `Corrupt`; the verifier was already strict. A committed zero-op Turn cannot escape its checkpoint once the attempt is FINISHED. For an OPEN journal the replay exemption stays, by design (`finish` and the verifier still require the checkpoint). For a FENCED journal see CP3C-1 (fails closed). Tests: `review_r3d::a1_*` (3 tests).
- **A-2** (durable fence on every append): `Journal::write` stats `attempt.fenced` on every non-fencing append, so a handle opened BEFORE the fence also sees a marker published later (`a2_a_marker_on_disk_refuses_every_non_fencing_append`), and a handle whose own fencing record failed to write stays fenced (`a2_a_failed_fencing_record_leaves_the_handle_fenced`). No new economic record is accepted after fencing. **Permitted records after fencing (explicit, spec "Fence marker" row): only an operation `QUARANTINED` transition and `ATTEMPT_CLOSED` with a reason other than `FINISHED` (including the close that reload restores from the marker, `restoredFrom: "attempt.fenced"`); a failed fencing record may be retried. Every other kind (economic transitions including RELEASED, TURN_COMMITTED, APPLIED, FRAMES_SEALED, PLAN_COMPUTED, FINISHED) is refused with nothing written.**
- **A-3** (kind-specific fields): `opId`/`from`/`to` only on OP_TRANSITION; `turn` only on FRAMES_SEALED, PLAN_COMPUTED, TURN_COMMITTED. Enforced in `Model::check`, which runs on append, reload and the strict verifier. Reviewer probe Q2 found 0 violations across 32 orchestrator-written records in 7 shapes.
- **RED logs inspected** (orchestrator): `evidence/U2_A1A3_red_before_fix.log.txt` shows 6/6 behavioral panics on journal.rs 59a0aaee (`FINISHED over an unpublished Turn: Ok(4)`; `status Completed`; `left: Ok(3)` vs MissingField; `CONFIRMED_SUCCESS left: Ok(6)`; `APPLIED left: Ok(8)`; `opId on FRAMES_SEALED: verifier`). No compile failures. The independent reviewer reproduced them.
- **`tests/review_r3.rs` change (inspected):** the only change is in `r4_turn_committed_needs_the_sealed_frames_and_the_next_turn_number`, whose `commit` closure gains `"checkpointSha256": d`. Why: this test appends successful TURN_COMMITTED records as setup for its Turn-order assertions, and a TURN_COMMITTED without a digest is exactly the A-1 defect shape, which append now refuses. No assertion was removed or weakened and no expectation changed. The asserted errors (`MissingTurnRecord`, `TurnOutOfOrder`, `UnsettledTurn`) come from checks that run before the new digest check (confirmed by the independent reviewer). Other tests that commit without a digest (review_r3.rs:221/235, review_r3b.rs:252) already expected refusal and are unchanged. Original preserved: `evidence/U2_review_r3.rs.before_A1A3.txt` (sha256 32748bbf...).
- **Reviewer A is already complete.** The Checkpoint 3 correction review above was a fresh independent Opus HIGH review of A-1..A-3 and affected journal behavior, run on a stable snapshot (ff3ba548...) after the fixer finished: PASS_WITH_FINDINGS (CP3C-1 minor, resolved in the spec). The orchestrator treats this as the owner's Reviewer A. A dependency changed after the review only in `identity-rs` (Worker B's V2 additions, which `market-settlement` does not yet use). The final regression run after B2 covers it; the journal is not re-reviewed without a concrete new finding.
- **Reviewer B:** dispatched after B2 reports and the orchestrator re-verifies, on a stable snapshot.

### Build timing and coordination (actual observations)
- Fixer RED build of `market-settlement` (fresh `target`, includes `economy-engine` and `identity-rs`): **16 m 33 s** compile. The log has no cargo "Blocking waiting for file lock" line; each crate uses its own `target/`. The cause is CPU and memory contention with Worker B's concurrent via_ir Foundry builds (one `solc` process held about 1.5 GB), not lock contention.
- The fixer's **stall** (600 s watchdog) happened while it waited in the foreground on that long compile. It is a worker stall caused by the build, not a code or lock fault; no source had been changed (verified).
- Incremental rebuilds after that: GREEN run 17.7 s compile; orchestrator re-run 27.9 s compile.
- Worker B Foundry full runs: 95.5 s (`test1.log`, 248 passed / 4 failed, later fixed) and 86.4 s (`test2.log`, 252 / 0) for test execution, plus about 2 min of via_ir compile each.
- From now on: final regression evidence and reviewer snapshots are taken only when no worker is editing `identity-rs` or Solidity. B2 is the only writer; the orchestrator's final runs follow its report. No test is skipped to save time.

### Owner acceptance and final gate closure instruction (2026-12-05)
- Accepted: the A-1..A-3 corrections; Reviewer A's PASS_WITH_FINDINGS (subject to the final stable-source regression); the `tests/review_r3.rs` fixture change; the compilation-contention and watchdog explanation.
- B2 is the only implementation worker. It completes the F-2 mutation checks, V2 verification, firstTurn and shared-ordinal qualification, cross-language vectors, documentation and its report. No duplicate workers.
- After B2: the orchestrator inspects the source changes and runs, sequentially on a stable source: `forge fmt --check`, `forge build`, the full Foundry suite, `market-settlement` and `identity-rs` offline and locked. It verifies the protected and six original vector hashes, the historical V1 evidence and independent V2 digest derivation, and records sizes and gas.
- Reviewer B: Claude Opus HIGH, scoped to F-2 atomic shock execution, ExecutionBindingV2, explicit genesis reserves, firstTurn, the shared ordinal, pre-state and post-state, deadline, binding validation, and authority and custody interactions. New findings need reproducible evidence. Reviewer A's verdict stands unless the final regression or a changed dependency invalidates it.
- Checkpoint 4 is pre-authorized once both gates pass and the interfaces reconcile: actual Anvil-backed Engine settlement with the full original scope (real PoolManager transactions, Engine-driven swaps and shocks, independently verified V2 binding, native fee and rejection semantics, durable evidence, exact reconciliation, exactly-once application, actual local-EVM recovery, stateful multi-Turn production and retail). No simulated receipts, no native fallback, no reduced scope. Then Checkpoint 5 under the original authorization.
- **Worker tooling decision (user, 2026-12-05):** "if any remaining work is left then use /codex-subagent". Remaining implementation work after B2 (Checkpoint 4 onward) is dispatched through the codex-subagent skill (Codex, medium effort for coding). Reviewer B is Claude Opus HIGH as the owner text specifies. Independent reviews stay Claude Opus HIGH, because earlier Codex reviews of this code were terminated by the provider content filter. If a Codex implementation run is cut off by that filter, the orchestrator records it and reports it instead of silently switching tools.

### Worker B2 report and orchestrator final prerequisite verification (2026-12-05)
**B2 (Claude Opus HIGH)** verified Worker B's code without changing any source, test, vector or doc.
- Mutation: 16/16 killed (M01..M08 by B, M09..M16 by B2, one command each with a restore check). The mutants cover: pre-state, post-state, shock deadline, shock ordinal, shock/swap binding digest, RAW pool, each of the five genesis fields, firstTurn on the shock and swap paths, firstTurn != 0, and BadShockKey.
- Defects found: none.
- Full report: in the orchestrator conversation. Key content below.

**Authoritative interfaces after F-2 and V2:**
- V2 type string: `AgentCapitalExecutionBindingV2(bytes32 logicalMatchId,uint32 attempt,bytes32 attemptId,bytes32 scenarioId,bytes32 rulesetSha256,uint256 chainId,bytes32 matchDomain,uint32 firstTurn,address poolManager,address hook,address router,address gc,address raw,address part,address vault,address controller,address authority,address swapOperator,address shockOperator,bytes32 shockScheduleRoot,bytes32 seatsHash,bytes32 routesHash,uint256 rawGenesisQty,uint256 rawGenesisMgc,uint256 partGenesisQty,uint256 partGenesisMgc,uint256 gcSupply)`. The digest is `keccak256(abi.encode(TYPEHASH, b))`. Aggregate GC backing is derived (rawGenesisMgc + partGenesisMgc).
- V2 is AUTHORITATIVE. `ExecutionBindingV1.sol` and `test/vectors/binding_vectors.json` (239c3994) are SUPERSEDED / NON-AUTHORITATIVE (V1 intermediate with the changed F-1 meaning). The original pre-F-1 V1 vectors are preserved at `test/vectors/historical/binding_vectors.v1_original_pre_f1.json` (a7d16bd1).
- `admit(ExecutionBindingV2.Binding, AuthRef)` (V2 only; firstTurn != 0; each genesis field compared to the live state).
- `executeSwap(bytes32 attemptId, bytes32 bindingDigest, CustodianOp)`.
- `executeShock(ShockOp)`, with `ShockOp {attemptId, bindingDigest, logicalKey, turn, key, inject, magnitudePercent, expectedPrevQty, expectedPrevMgc, expectedNextQty, ordinal, deadlineBlock, proof}`. The authority's `applyRawShock` is REMOVED.
- Custodian: authorizer-only `consumeShockOrdinal(ordinal, deadlineBlock, logicalKey)`.
- Events: `Settled(bytes32 indexed logicalKey, bytes32 indexed payloadCommitment, uint64 indexed ordinal, uint8 seat, address tokenIn, uint256 amountIn, address tokenOut, uint256 amountOut)` (new topic0); `ShockSettled(bytes32 indexed attemptId, uint64 indexed ordinal, bytes32 indexed logicalKey, uint32 turn, bool inject, uint256 magnitudePercent, uint256 prevQty, uint256 prevMgc, uint256 nextQty)`; `ShockOrdinalConsumed(uint64 indexed ordinal, bytes32 indexed logicalKey)`.
- `attempt()` view: `Attempt` gains `uint32 firstTurn` (after `attempt`) and `bytes32 rawPoolId` (after `bindingDigest`).
- New errors: BindingMismatch, WrongPool, BadShockKey, TurnBeforeFirstTurn, StaleState, ShockMismatch.
- Ordinal: one per-attempt sequence (`custodian.lastOrdinal`, starting at 0) shared by swaps and shocks. Each op carries `lastOrdinal + 1`. A zero-realized shock consumes one; a reverted op consumes none. The inclusive `deadlineBlock` applies to both.
- Residual (SECURITY_NOTES): a compromised shock operator can still submit a self-consistent op for a scheduled, unconsumed slot at the next ordinal. Full logical Turn order is enforced off-chain by the journal and G3.

**Orchestrator verification on the stable source** (no worker editing; run sequentially; logs `scratchpad/final-prereq/`):
- `forge fmt --check` 0; `forge build` 0.
- `forge test`: 252 passed, 0 failed, 26 suites. U1 118; U2 134 (BindingVector 3, AttemptReplay 26, LegacyAttack 1, Bypass 6, Custody 16, BindingV2Admission 11, BindingV2Vector 4, Gas 11, ShockOp 19, ShockVectorsThroughAuthority 4, Qualification 19, VectorsThroughAuthority 14).
- `identity-rs`: 24 passed (23 lib + 1 regen).
- `market-settlement`: 195 passed, 0 warnings.
- Protected sources unchanged: hook 849129c3, router 2b00d67a, OperationIdentity 3bbf814b, ControlledGameToken 07cdc6d9.
- Six original vectors unchanged. `binding_vectors.json` 239c3994; `binding_v2_vectors.json` 4b10ec2c; historical V1 a7d16bd1.
- `crates/`, root `Cargo.toml` and `Cargo.lock` clean.
- The orchestrator read `executeShock`, `consumeShockOrdinal` and `executeSwap`. Check order: operator, digest, hook, RAW pool, firstTurn, recomputed key, pre-state, custodian deadline and ordinal, hook shock, post-state (qty == expected, mGC unchanged), event. All in one transaction.
- Sizes (runtime / initcode): DeploymentAuthority 21,656 / 21,866 (runtime margin 2,920); SettlementCustodian 4,373 / 4,594; AttemptToken 2,766 / 3,732; hook 10,757 / 12,281; router 4,477 / 4,785. No size override.
- Gas: admit 1,601,968..1,602,001; executeSwap 303,069..303,193; executeShock 122,600 (zero-realized) / 182,375 (drain) / 185,322 (inject); fence 58,539; complete 58,429; rotateOperators 135,398.
- Reviewer A's verdict (journal b0ce60b1) is unaffected: `journal.rs` is unchanged since the review, and the only changed dependency (`identity-rs`, V2 additions) is not used by `market-settlement`. The 195/195 run passed on it.

**Reviewer B dispatched** (Claude Opus HIGH, independent): frozen snapshot `scratchpad/review-b/snapshot.sha256` (52 files, bf933e61...), scoped to F-2, V2, firstTurn, ordinal, pre-state and post-state, deadline, binding validation, and authority and custody interactions. The Checkpoint 2 gate stays open until it reports.

**Checkpoint 4 interface changes to make in `market-settlement`** (from B2, orchestrator-confirmed):
1. V2 binding digest (`identity-rs::binding::v2`).
2. Unified ordinal: read `custodian.lastOrdinal` on recovery.
3. Shock `deadlineBlock`.
4. Build the full `ShockOp` and call `executeShock`.
5. `executeSwap` takes the binding digest.
6. Decode the new `Settled` topic, `ShockSettled`, `ShockOrdinalConsumed` and the hook's `ShockApplied`.
7. New `attempt()` layout.
8. `Config::first_turn` must equal the binding's `firstTurn`; G1/G3 slot completeness starts at `first_turn`.

### Owner acceptance of final prerequisite verification (2026-12-05)
- Accepted: Foundry 252/252 (U1 118, U2 134); market-settlement 195/195; identity-rs 24/24; 16/16 mutants detected; fmt and build PASS; protected sources and vectors unchanged; normal EVM size limits. B2's implementation qualification and Reviewer A's Checkpoint 3 verdict (with the final regression against the completed identity-rs) are accepted.
- Reviewer B continues; no second reviewer. Checkpoint 2 stays gated on its verdict. Confirmed material findings are resolved; unrelated qualified components are not reopened without concrete evidence.
- **Shock-ordering limitation, preserved distinction:**
  - (a) On-chain authorization and the shared ordinal: the authority, custodian and ordinal enforce operator, binding, pool, pre-state, post-state, deadline and ordinal sequencing.
  - (b) Off-chain logical Turn ordering: the journal and the G1/G2 gates.
  - (c) Scenario membership: the on-chain Merkle proof.
  - (d) Scenario completeness: the off-chain G3 gate.
  
  Full on-chain schedule enforcement is NOT claimed. Checkpoint 4 must show the actual orchestrator rejecting missing, early, late, duplicate and incorrectly ordered shocks, and must show that unexpected chain progress causes reconciliation or fail-closed behavior.
- Checkpoint 4 split approved:
  - C4a: interface reconciliation (V2, firstTurn, ordinal, deadlines, pre-state and post-state, complete ShockOp, receipt decoding) plus the actual local deployment script.
  - C4b: real Anvil port, Engine-generated operations, real PoolManager swaps, scenario shocks, receipt and reserve reconciliation, native fee and rejection semantics, exactly-once, local-EVM recovery, stateful multi-Turn fixture.
  
  C4a alone does not establish Checkpoint 4. C4a is dispatched immediately after both gates pass. C4b follows C4a's interface qualification. Checkpoint 5 uses an independent Claude Opus HIGH reviewer.
- **Codex permissions:** `/codex-subagent` at MEDIUM effort with narrowly scoped permissions. Safety controls are not disabled, and prompt text is not treated as a sandbox boundary. The orchestrator therefore does NOT use the bypass mode it had planned: Codex runs with `--sandbox workspace-write` (writes limited to the workspace roots) plus `sandbox_workspace_write.network_access=true`, so it can reach the local Anvil node. If a sandbox, permission or provider restriction blocks execution, the exact blocker is reported and the blocked operation is not retried repeatedly.
- **ParticleCS forward compatibility:** DeploymentAuthority's runtime margin is 2,920 bytes. Future Bloxchain integration uses a separate governed market adapter; DeploymentAuthority is not expanded for speculative sponsor functionality. The mentor-approved governance architecture in `PARTICLECS_INTEGRATION_BRIEF.md` is preserved.

### Reviewer B verdict: PASS. Checkpoints 2 and 3 passed (2026-12-05)
- Reviewer B (independent Claude Opus HIGH, frozen snapshot bf933e61..., which matches the live repo byte for byte): **PASS**, with no MATERIAL or MINOR findings. Results:
  - 252/252 Foundry.
  - 24/24 identity-rs.
  - 20/20 of the reviewer's own adversarial probes.
  - Rust/Solidity V2 encoding agrees at u32::MAX, u64::MAX and u128::MAX edges.
- Report: `evidence/U2_CP2_REVIEWER_B_REPORT.md`.
- Residuals R1-R4 are not defects:
  - R1 (Checkpoint 4 item): G1/G3 and the schedule derivation must start at `first_turn`, and genesis reserves must equal the Engine state at the start of firstTurn.
  - R2: no on-chain Turn order; it is off-chain by design.
  - R3: the operator chooses among multiple leaves for one Turn; off-chain G1 checks the scheduled direction and magnitude.
  - R4: no upper bound on firstTurn (owner-chosen).
- **U2_CHECKPOINT_2_PASSED.** The F-1 closure was reviewed earlier. The F-2 closure, ExecutionBindingV2 with explicit genesis reserves, and the firstTurn anchor now pass independent review, and the final stable-source regression is green (252/252).
- **U2_CHECKPOINT_3_PASSED.** The Rust journal (journal.rs b0ce60b1) passed independent review (Reviewer A, PASS_WITH_FINDINGS, minor CP3C-1 resolved in the spec). The regression against the completed identity-rs dependency is green (195/195).
- These verdicts cover the reviewed sources only. Checkpoint 4 changes to market-settlement need their own independent review and do not inherit these verdicts.
- Checkpoint 4 phase C4a is dispatched now through `/codex-subagent` (MEDIUM effort, `--sandbox workspace-write` plus local network access only). Reviewer B's R1 and width notes are added to the C4a prompt.

### Owner acceptance of Checkpoints 2 and 3, residual dispositions, and mentor feedback (2026-12-05)
- Accepted: **U2_CHECKPOINT_2_PASSED** and **U2_CHECKPOINT_3_PASSED** for the reviewed source (Foundry 252/252, market-settlement 195/195, identity-rs 24/24, Reviewer B 20/20 probes, no open material or minor findings, protected hashes unchanged). The C4a Codex session continues; no restart and no duplicate worker.
- **Reviewer B residual dispositions:**
  - **R1:** mandatory Checkpoint 4 correction. Shock planning and completeness validation start at the admitted firstTurn. Genesis reserves must match the authorized Engine state at the start of firstTurn, which requires valid initialization or a verified preceding history.
  - **R2:** the distinction between on-chain settlement ordering and off-chain logical Turn ordering is accepted. Complete on-chain schedule enforcement is NOT claimed.
  - **R3:** accepted under the single-shock-per-Turn rules. The orchestrator must reject unsupported schedules with more than one shock per Turn. No Ruleset amendment.
  - **R4:** the orchestrator validates firstTurn against the authorized scenario and execution range. No arbitrary starting Turn.
  
  R3 and R4 arrived after C4a was dispatched, and C4a's prompt already covers R1 and the integer width checks. R3 and R4, and anything C4a does not complete, are queued for the C4b resume and verified at C4a interface qualification. Queue: `scratchpad/cp4/c4b_requirements_queue.md`.
- **Checkpoint 4 required scope (unchanged, restated):**
  - real Anvil deployment; real PoolManager; Engine-generated swaps; real scenario shocks;
  - independently verified V2 binding; integer-width validation; native fee and rejection semantics;
  - exact economic reconciliation; durable settlement evidence; exactly-once; real local-EVM recovery;
  - stateful multi-Turn production and retail;
  - missing, early, late, duplicate and out-of-order shock rejection;
  - fail-closed behaviour on unexpected chain progress.
  
  No simulated receipts, no native fallback, no scope reduction. Codex MEDIUM implements; independent Claude Opus HIGH reviews. Codex keeps the workspace-write sandbox with local Anvil connectivity.
- **Execution order:**
  1. C4a interface qualification.
  2. C4b.
  3. Checkpoint 5 independent integrated review.
  4. Full U2 regression.
  5. U2 final report and owner acceptance.
- **General mentor feedback recorded in the forward briefs** (no implementation, Checkpoint 4 not interrupted):
  - New `COMPETITIVE_INTEGRITY_AND_ONLINE_ARCHITECTURE_BRIEF.md`:
    - mentor feedback;
    - recovered calibration specifications (CALIBRATION_SPECIFICATION v0.8, project spec, the offline calibration harness and fixtures);
    - the fairness requirements table with existing sources and gaps, for example the absence of a market-concentration gate;
    - a descriptive strategy-competitiveness investigation (not calibration);
    - online models A, B and C with their additional requirements, marked as proposed engineering considerations rather than quotes.
  - `PARTICLECS_INTEGRATION_BRIEF.md`: the mentor feedback, the mandatory-financial-authority / no-bypass rule, the four typed buy/sell operations, and the eight-point future qualification.
  - `SPONSOR_INTEGRATION_FORWARD_PLAN.md`: a new forward-workstreams section.
  - `ENSV2_INTEGRATION_BRIEF.md`: the mentor note.
  
  UNCALIBRATED and RANKED_NOT_AUTHORIZED preserved. No P20 or frozen-rule change, no formal calibration.

### Fresh-session recovery (2026-12-05 ~14:45 IST)
- Identity verified: `C:/Users/avane/Desktop/Utopia`, branch `feat/uniswap-v4-engine`, HEAD `c3d9046b`. Working tree uncommitted as before. Protected U1 sources unchanged (hook 849129c3, router 2b00d67a, OperationIdentity 3bbf814b, ControlledGameToken 07cdc6d9). `crates/`, root Cargo files clean.
- Previous C4a Codex worker (session `01a24525-011b-7b22-81d6-35d6beb8ce0a`, rollout `~/.codex/sessions/2026/12/05/rollout-...13-09-44-01a24525...jsonl`, Codex 0.171.0, medium, workspace-write + network) STOPPED at ~13:21 with no final report (`c4a_final.md` empty). It left edits in `market-settlement/src/*`, `market-settlement/tests/*` and a new `script/DeployU2Attempt.s.sol`. The running `codex.exe` seen in the process list is the VS Code app-server, not that worker. Anvil was not running.
- Actual C4a state: **PARTIALLY_IMPLEMENTED.** Measured: `cargo test --offline --locked` (market-settlement) library compiles; test targets `journal`, `qualification`, `review_r3` fail to COMPILE (E0616 private `DeploymentIdentity` fields, E0061 arity 6 vs 7). These are compile errors, not behavioral regressions. Deploy script never executed.
- Action: the same Codex session was resumed (one worker, no duplicate) with the compile fixes, the remaining C4a scope and R1/R3/R4/integer-width requirements. Interruption recorded; no sandbox block reported so far.
- Next: inspect the diff, run the sequential C4a qualification, then C4b.

### C4a result: C4A_PASSED (orchestrator-verified, 2026-12-05 ~15:30 IST)
- Worker: Codex session `01a24525-011b-7b22-81d6-35d6beb8ce0a`. Interruptions recorded: (1) original run stopped ~13:21 without a report; (2) first resume came up `sandbox: read-only`, effort high, edited nothing; (3) second resume with `-c sandbox_mode="workspace-write" -c sandbox_workspace_write.network_access=true -c model_reasoning_effort="medium"` completed (exit 0). No provider/safety-filter block. Worker's `forge build` exit 1 was a sandbox `cache_dir` error; the orchestrator's own `forge build` exits 0.
- Orchestrator runs (sequential, stable source): forge fmt --check 0; forge build 0; forge test 252/252 (26 suites); market-settlement 203/203 (195 + 8 new `tests/c4a.rs`, no tests removed; 0 warnings); identity-rs 24/24.
- Protected hook/router/OperationIdentity/ControlledGameToken, journal.rs b0ce60b1, all vector files (swap a4965ba9, arithmetic 54bb4c1e, sequence 7729e92e, shock e0ce8916, V1 239c3994, V2 4b10ec2c, historical V1 a7d16bd1 and swap v0 71c429ac): unchanged. crates/ and root Cargo: clean.
- Independent deployment: fresh Anvil, chain 31337, `script/Deploy-U2Attempt.ps1` (run via `powershell -File`, not with `2>&1`) -> admission tx `0xf7727008e23eefca691cec67416a2d4429ae40cf993ee49b95b393e46e6e93ba`, block 27, receipt status 0x1; attemptId `0x6b4aae54...e2fb`; V2 digest `0xf0c55a14...9676` (matches `cast call attempt()`); firstTurn 1; custodian lastOrdinal 0; RAW 4000/40,000,000, PART 1500/43,200,000. Addresses (deterministic on a fresh chain): authority 0x8464135c8F25Da09e49BC8782676a84730C318bC, PoolManager 0x71C95911E9a5D330f4D621842EC243EE1343292e, controller 0x0B6d0f74d36f91ba9475c39aA573ecfe6213f6e6, custodian 0x1678bd471DD05f6cdd3bADe3A7Fea5d0DD3F4211, router 0xC63750AbDB74939eDaa821FBF45Df02322cC08Cf, hook 0xDE980Fcaf15E36bC58151B3f55A42F2aaBd22A88, GC 0x860dAa77F11997CaD7cdF4a9f8d8F7AfB6CA542c, RAW 0xAd47001892CE865b4aECC4376c4D5C2B82b3Eb96, PART 0x2525bF9Eb347904aDCc79BCE500f808508Fb1B52. Manifests: `script/u2-attempt.manifest.json` (worker), `script/u2-attempt.manifest.qual.json` (orchestrator). The Anvil I started was stopped.
- Gap carried into C4b: explicit named regressions for R3 (>1 shock in the same Turn rejected before admission) and for integer-width rejection (amounts > u128, chain id > u64, Turn/ordinal/deadline widths) are not present; C4b task 0 adds them. Scenario-membership vs completeness distinction (R2) stays as documented.
- C4b status: dispatching now (same Codex session).

### C4b-1 result: QUALIFIED (orchestrator-verified, 2026-12-05 ~15:50 IST)
- Same Codex session `01a24525-...`, workspace-write + local network, medium; exit 0. New: real Anvil port `market-settlement/src/chain/anvil/mod.rs` (loopback JSON-RPC, Cast signing with anvil operator keys, no new Cargo deps), `tests/anvil_live.rs` (9 live tests), R3/width/R4 regressions, evidence in `evidence/U2_C4B_evidence/run-46968/`.
- Orchestrator run: `cargo test --offline --locked` (market-settlement) exit 0, **214 passed, 0 failed**, 0 warnings, 3m22s; all 9 live tests ran (not skipped); no stray anvil process. identity-rs 24/24 (worker). Protected hashes and journal.rs b0ce60b1 intact (worker, same hashes as C4a).
- Real chain evidence (spot-verified in evidence JSON): RAW buy ordinal 1 tx 0x0bad3213...eaacd5; RAW injection ordinal 4 tx 0xf6ac014b...361bad (RAW 3989->4387, block 0x1f); RAW drain ordinal 7 tx 0x04699d1b...f4d6cc (4392->3953); slippage rejection: no tx, block and ordinal unchanged, fee retained.
- Remaining for C4b: recovery interruption demonstrations on real Anvil, stateful multi-Turn fixture, parity report evidence (C4b-2, dispatching).

### C4b-2 result and final regression (orchestrator-verified, 2026-12-05 ~16:05 IST)
- Codex session `01a24525-...` finished C4b-2 (exit 0). Added: recovery on the original Anvil/deployment (7 boundaries, fresh orchestrator+port on reopen), 5-Turn stateful fixture with real swaps and 2 authorized shocks reconciled per Turn, `U2_INTEGRATION_PARITY_REPORT.md`, evidence `evidence/U2_C4B_evidence/run-53080`. Recovery txs: mined single swap 0x461cd243...5e1 (block 28, ordinal 1 unchanged); pending swap 0xc7a8e520...f952 (ordinal 1, applied once).
- Orchestrator sequential final run (stable source): forge fmt --check 0; forge build 0; forge test 252/252 (26 suites); identity-rs 24/24; market-settlement **219/219** (14 live Anvil tests; 20 live/recovery/stateful tests ok); protected sources, all vectors incl. V1/V2/historical, journal.rs b0ce60b1 unchanged; crates/ and root Cargo clean. Sizes unchanged (DeploymentAuthority runtime 21,656, margin 2,920; custodian 4,373; hook 10,757; router 4,477; AttemptToken 2,766).
- Untested/out of scope (stated in parity report): anvil process restart, public-chain reorg, machine failure.
- **U2_CHECKPOINT_4_PASSED** (C4a + C4b qualified by orchestrator). Awaiting Checkpoint 5 independent review. Snapshot: scratchpad `cp5_snapshot.sha256`.

### Owner closure instruction for Checkpoint 5 findings (2026-12-05 ~19:15 IST)
- Accepted: Checkpoint 5 PASS_WITH_FINDINGS (0 material, 5 minor, 6 informational). First tranche stays IN_PROGRESS.
- Process incident: the reviewer used `taskkill /F /IM python.exe` (about 17:07), which is NOT authorized process management (it could end unrelated processes). Recorded here. Rule for all future workers: track own PIDs, terminate only own processes, never by executable name.
- The fix worker (Codex session `01a24525-...`, running since ~19:09) continues; the stricter F1 (exact op + attempt binding, durable association on unknown-outcome recovery), F3 (four outcome states, missing Anvil fails the live gate), F4 (specific refusal and no unintended tx), mutation disposition (23 executed: 10 killed, 13 survived, M09/M14/M21 NOT_RUN, individual classification with evidence, targeted negative tests) and PID-only process rules are queued as a follow-up to the SAME session (no duplicate worker). After it reports: orchestrator regression, focused Opus HIGH re-review of F1/F2, review of other corrections and mutation dispositions, then U2_SECURITY_REVIEW.md, U2_CHANGED_FILE_INVENTORY.md, U2_FIRST_TRANCHE_FINAL_REPORT.md.

### CP5 fix pass 2 result and orchestrator regression (2026-12-05 ~20:40 IST)
- Worker (Codex session `01a24525-...`, exit 0): F1 now binds tx hash to logical key + payload commitment + ordinal + attemptId + binding digest (other-op/other-Turn/other-attempt RED/GREEN; live recovery adopts hash `0x1ad6cd1a...fff3` at ordinal 1, durably associated before application, reused after reopen); F3 `verify-live.ps1` four-state gate; F4 specific refusals + unchanged block/ordinal; mutation disposition `evidence/U2_CP5_MUTATION_DISPOSITION.md` (reviewer's 10 killed / 13 survived; targeted tests killed 10 of the 13 survivors and M09, M14, M21; 3 original survivors documented as redundant defences); evidence `evidence/U2_CP5_OWNER_EVIDENCE/` and `U2_CP5_FIX_EVIDENCE/`; process ledger records 44 Anvil child launches, no leftover process, no kill-by-name.
- Orchestrator sequential run on stable source: fmt 0; build 0; Foundry 252/252 (26 suites); identity-rs 24/24; market-settlement **234/234**, 0 warnings; `verify-live.ps1` exit 0: EXECUTED_AND_PASSED=17, SKIPPED 0, UNAVAILABLE 0, FAILED 0; no leftover anvil; protected sources, all vectors, journal.rs b0ce60b1 unchanged; crates/ and root Cargo clean; sizes unchanged (DeploymentAuthority margin 2,920).
- Next: focused independent Opus HIGH re-review of F1 and F2 plus other corrections and mutation dispositions (snapshot `scratchpad/cp5b_snapshot.sha256`), then the three final reports.

### Checkpoint 5b focused re-review: PASS_WITH_FINDINGS (2026-12-05 ~21:35 IST)
- Independent Opus HIGH (snapshot bb5410fb..., 90 files, no drift): F1-F5 corrections verified; 0 material, 1 MINOR (N1: `c4b2::live_recovery_reopens_every_interruption_boundary_without_resettling` failed once, case `after-application-before-journal`, on a slowed machine; passed in the gate and two reruns; assertion prints only the case name; cause undetermined), 5 INFO (N2 contract_backed_gate checks only the evidence type; N3 self-declared is_test_double; N4 skip counted ok by plain cargo; N5 crash between sign and SUBMITTED write quarantines; N6 fee report header lacks markers). 8 mutants re-applied and killed; the 3 redundant-defence survivors (M01, M01b, M02) confirmed by source lines. Report: `evidence/U2_CP5B_REREVIEW_REPORT.md`.
- Mandatory disposition pending: diagnose N1 (print the run_turn result in the assertion, rerun the live gate several times). N2-N6 accepted as INFO.
- Closure docs worker (docs-only: inventory, next-steps notes) dispatched to the same Codex session at ~21:35 IST.

### N1 worker interruption (2026-12-05 ~21:47 IST) - provider cybersecurity filter
- The Codex N1 run (session `01a24525-...`) was stopped by the provider's automated filter ("This content was flagged for possible cybersecurity risk"; exit 1, final message empty). Not retried, not rephrased to evade, implementation tool not silently switched.
- Preserved: the only source change is a diagnostics-only edit to `market-settlement/tests/anvil_live/c4b2.rs` (the recovery test's assertions now print the actual `run_turn` result via a `context()` closure; no assertion removed or weakened; verified by diff against the 5b reviewer's copy). Also created `evidence/U2_N1_EVIDENCE/` (runner script `run_n1.py`, partial logs; no run completed). Its runner PIDs 13048 and 22688 had exited; no stray Anvil/python process found.
- Remaining N1 work is verification (compile check, repeated live-gate runs, isolated runs). Orchestrator executes it. If a real defect surfaces, it is reported to the owner and corrected only through an authorized worker.

### FINAL: U2_FIRST_TRANCHE_PASSED (2026-12-05 ~22:55 IST)
- Final sequential orchestrator regression on the final source: forge fmt --check 0; forge build 0; forge test 252/252 (26 suites); identity-rs 24/24; market-settlement 234/234 (0 warnings, includes 17 live Anvil tests); `verify-live.ps1` exit 0 with EXECUTED_AND_PASSED 17, SKIPPED 0, UNAVAILABLE 0, FAILED 0; no leftover anvil; protected U1 sources, journal.rs b0ce60b1 and all vector hashes unchanged (hook 849129c3, router 2b00d67a, OperationIdentity 3bbf814b, ControlledGameToken 07cdc6d9); crates/ and root Cargo clean.
- N1: original failure not reproduced (not proven fixed). Separate harness fragility found: shared forge broadcast/cache path; an interrupted run (Windows os error 1224) left forge recovery state under `cache/DeployU2Attempt.s.sol/31337/` that made later deploying tests fail ("previous broadcast has unfinished operations"); stale files moved aside intact, reruns green. Follow-up (unimplemented): per-test broadcast/cache directory or `--start-fresh`. If a live run dies, clear that cache state before rerunning.
- Codex N1 run stopped by the provider cybersecurity filter after a diagnostics-only edit to `tests/anvil_live/c4b2.rs`; not retried; no other implementation tool substituted. No Codex worker is running. No stray processes.
- Reports complete: U2_INTEGRATION_PARITY_REPORT.md, U2_SECURITY_REVIEW.md, U2_CHANGED_FILE_INVENTORY.md, U2_FIRST_TRANCHE_FINAL_REPORT.md, U2_FEE_AND_FUNDING_REPORT.md, U2_NEXT_STEPS_NOTES.md.
- Local checkpoint commit authorized by the owner (conditional on PASSED): no pushes, no remote changes, no merge, no AI trailers. Evidence committed: U2_C4B_evidence run-46968, run-53080, run-32144, run-43800 plus all other evidence files; the other raw `run-*` directories (29) under `evidence/U2_C4B_evidence/` are excluded from the commit and kept untouched in the working tree. `contracts/uniswap-v4/broadcast/` (generated forge logs, about 160 MB, untracked, not git-ignored) is excluded. Commit hash recorded below.
- Division of work: U3 and U4 are owned by a separate Claude session. Not started here. Shared interfaces: U2_NEXT_STEPS_NOTES.md section A and U2_FIRST_TRANCHE_FINAL_REPORT.md section 8.

**U2 local checkpoint commit: `da6b5df58d245bdf66402d5e47da7205d74fd9df`** on branch `feat/uniswap-v4-engine` (parent `c3d9046b7d6211221e45ac12a3eee329159da41f`), 923 files, no AI trailers, not pushed, no remote changes, not merged. Excluded and left untouched in the working tree: `contracts/uniswap-v4/broadcast/` and the 29 raw `evidence/U2_C4B_evidence/run-*` directories not cited by the qualification documents. A follow-up docs-only commit records this hash.
