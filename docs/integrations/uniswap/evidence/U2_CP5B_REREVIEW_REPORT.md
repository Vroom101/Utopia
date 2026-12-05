# Checkpoint 5b focused re-review (Claude Opus HIGH, independent)

Saved by the orchestrator from the reviewer's final message (2026-12-05). Scope: F1-F5 corrections and mutation dispositions after Checkpoint 5. Frozen snapshot `scratchpad/cp5b_snapshot.sha256` (90 files, verified 90/90 at start, middle and end; no drift). Reviewer modified no repository file; probes, mutants and live runs ran in a scratch copy (`scratchpad/cp5b_review/ws/`).

**Verdict: PASS_WITH_FINDINGS. No MATERIAL finding. 1 MINOR, 5 INFO. All seven scope items covered.**

Protected hashes unchanged: hook 849129c3, router 2b00d67a, OperationIdentity 3bbf814b, ControlledGameToken 07cdc6d9, journal.rs b0ce60b1. No new `run-*` evidence directory appeared in the repo.

Process conduct: terminated only its own background tasks by task ID (a slow `du` and a duplicate wait loop); no kill by executable name; tests started and stopped their own Anvil processes; no anvil.exe left. Warning recorded by the reviewer: the scratch `ws/contracts/uniswap-v4/lib` is a directory junction to the repo's `lib`; remove it with `cmd /c rmdir <path>`, never `rm -rf` through it.

## 1. F1 receipt provenance: verified, no defect
Probe module in a scratch `src/chain.rs` (the only place provenance can be minted), each case run both confirmed-immediately and pending -> outcome unknown -> mined. Result per attack (all refused with 0 checkpoints except the control): legitimate adoption commits with op2's real hash; another op's journaled hash (also covers cross-Turn replay) -> `ReceiptDivergence` "belongs to another operation's journaled submission"; same ordinal other payload, other ordinal -> `ReceiptDivergence`; other attempt -> `ReceiptDivergence` "differs from the authorized attempt, binding, chain or hook"; hash switched after durable adoption then reopen -> `ChainViewInconsistent`; hash switched after reopen with confirmation record deleted -> `ReceiptDivergence` "is not a journaled submission"; race at BeforeApply -> `ChainViewInconsistent`; Clone provenance + `Receipt::new` onto another op -> `verify_receipt` Err. External public-API forging fails to compile (E0451 struct literals of Receipt/VerifiedReceipt/ConfirmedReceipt, E0616 writing `provenance`, E0277 no Default/Deserialize on ChainProvenance; doctests cover `attest` E0624). A test-double port cannot claim chain provenance. Unknown-outcome recovery works (`AnvilPort::checked_receipt` receipt.rs:33-131; `record_adopted_submission` orchestrator.rs:1033-1059 before `confirm`; reuse after reopen `check_receipt_provenance` orchestrator.rs:1392-1421); live test `live_unknown_outcome_adopts_original_hash_before_economic_application` passed on real Anvil.

## 2. F2 first-Turn start state: verified, no defect
Probe over 16 combinations (port {real-labelled, test double} x {RequireChain, AllowTestDouble} x {create, new_for_tests} x {with, without EngineStart}) with a forged Seat 0/Seat 1 cash swap: none produced chain-claiming evidence; with EngineStart all refused ("first Turn does not start at the verified Engine state" or fixture/port mismatch); real-labelled without EngineStart refused ("verified Engine start is required"); test-double fixtures without a start refused by the Engine ("genesis Seat must be fresh"). Live test `live_later_first_turn_requires_verified_engine_start_for_every_constructor_and_policy` passed. Code: orchestrator.rs:469-479, 1364-1378, 1520-1528; engine_start.rs:63-89; retail.rs `validate_genesis`.

## 3. F3 live gate: verified
Missing tool path: script exit 1, ENVIRONMENT_UNAVAILABLE=17 (cargo 0 passed / 17 failed, "NON-PASS"). Plus `U2_ALLOW_SKIP_LIVE=1`: exit 1, EXPLICITLY_SKIPPED=17 (raw cargo says 17 passed in 0.02 s, the gate still refuses). Normal: exit 0, EXECUTED_AND_PASSED=17 (652 s on the slowed machine). A broken forge deploy was correctly reported FAILED=17, exit 1. All 17 gated tests start Anvil through `Node::start`; the only early return is the skip path with a marker.

## 4. F4: assertions are real
Late/out-of-order asserts `ChainViewInconsistent` with "mined calldata or signer differs" (anvil_live.rs:572-574), head and ordinal unchanged read from real Anvil (head 29, ordinal 2). Early shock asserts `ShockGateFailed` with `Unscheduled { turn: 17 }`, head 28 and ordinal 1 unchanged, no transaction. G3 `OutOfOrder` is checked directly on live logs. Parity report lines 57 and 60 attribute the reason correctly.

## 5. Mutation dispositions
Eight mutants re-applied one at a time in the scratch copy, restored and SHA-checked: M04 (c4a.rs:347), M12 (c4a.rs:361), M13 (c4a.rs:394), M14 (c4a.rs:430), M15 (core_ops.rs:258), M19 (recovery.rs:383), M20 (c4a.rs:377), M08 live (rpc_faults.rs:159): all killed, exit 101 at the cited assertion. Not re-run: M09, M10, M11, M21, M27 (8 of 16 spot-checked). Three redundant-defence survivors confirmed by code: M01 (`live_attempt` compares stored `binding_digest`, chain/anvil/mod.rs:182-190; event digest recomputed mod.rs:140-141; stored at DeploymentAuthority.sol:182-203); M01b (startup comparison mod.rs:141-142; `bindingDigest` never rewritten after `admit`, DeploymentAuthority.sol:491-508); M02 (`active != attemptId` check mod.rs:182; active id set at DeploymentAuthority.sol:202, cleared at :496 and :506). No mutant remains in the repo.

## 6. Documentation: resolved
Parity report has no literal `?`; line 60 reads "Scenario membership is not equal to completeness" and "Ordinal is not equal to logical Turn order". Fee report says "STATUS: PARTIAL RESULTS RECORDED" with an executed-cases section; seat funding stated as journal-only. `EXECUTION_NOT_VERIFIED` still hard-coded at crates/verifier/src/lib.rs:78.

## 7. Regression (scratch copy identical to repo)
market-settlement 234 total: non-live 211 passed (the git guard fails only because the copy has no `.git`; its conditions checked by hand in the repo: `git diff --quiet c3d9046 -- crates/economy-engine` exit 0, no untracked files, six vector hashes match); doctests 4 passed; anvil_live 18 tests, 17 passed and 1 failed in the full run (N1). identity-rs 24/24. crates/, root Cargo.toml and Cargo.lock clean.

## New findings
- **N1 MINOR (live-test reliability):** `c4b2::live_recovery_reopens_every_interruption_boundary_without_resettling` failed once at tests/anvil_live/c4b2.rs:77, case `after-application-before-journal`, in the full `cargo test --offline --locked` run on the slowed machine; it passed in the verify-live run and two standalone reruns (204 s, 171 s). Cause not determined (assertion prints only the case name; plausible unconfirmed cause: 10 s RPC timeout chain/anvil/rpc.rs:9 under load). Impact: the gate can intermittently report FAILED (fail-closed direction); a real race at that boundary cannot be ruled out without the error value. Fix: print the `run_turn` result in the assertion; rerun the gate several times.
- **N2 INFO:** `contract_backed_gate` (orchestrator.rs:160-167) checks only the evidence type; `ExecutionEvidence::UniswapChain` and all `CommittedTurn` fields (orchestrator.rs:203-212) are public, so in-process code could attach another Turn's receipts after commit and pass the gate. The orchestrator never does; nothing downstream consumes the gate today. Suggestion: check receipts' op ids against `CommittedTurn.op_ids`.
- **N3 INFO:** `is_test_double()` is self-declared by the port; a fixture orchestrator over a lying wrapper around AnvilPort signs and broadcasts real transactions from an unverified start, but evidence is still refused (`ProvenanceRejected`). No added capability (`AnvilPort::sign`/`broadcast` are already public).
- **N4 INFO:** with `U2_ALLOW_SKIP_LIVE=1` plain `cargo test` counts the 17 skipped live tests as ok; only `verify-live.ps1` distinguishes them; the gate enumerates only tests whose names contain `live_`.
- **N5 INFO:** a crash between signing and the SUBMITTED write during a class-B retry quarantines (orchestrator.rs:1355-1358) instead of adopting: fails closed, costs liveness not safety.
- **N6 INFO:** the fee report header does not repeat the three status markers (not an overclaim).

## Not verified
M09, M10, M11, M21, M27 not re-applied; forge build/test and fmt not re-run; Solidity read only for the redundant-defence lines; Anvil restart, reorgs, concurrent mempool and public finality out of scope.

## Residual limitations accepted by the reviewer
No on-chain schedule completeness and no on-chain Turn order; seat funding journal-only; the orchestrator trusts the in-process holder of AnvilPort (N3); the EngineStart authorized range is supplied by the caller; N1 should be diagnosed before the live gate's results are used as final qualification evidence.
