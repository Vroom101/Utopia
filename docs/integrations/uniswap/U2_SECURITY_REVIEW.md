# U2 Security Review (first tranche)

Status: FINAL for the first tranche. N1 disposition recorded in section 5; verdict in U2_FIRST_TRANCHE_FINAL_REPORT.md. Markers retained: EXECUTION_NOT_VERIFIED, UNCALIBRATED, RANKED_NOT_AUTHORIZED.
Scope: local Anvil (chain 31337), virtual assets, no public deployment. Nothing here is a production-readiness claim.

## 1. Review history (all independent reviews were Claude Opus HIGH, none by an implementation author)

| Review | Subject | Verdict | Report |
| --- | --- | --- | --- |
| Checkpoint 2 | DeploymentAuthority, SettlementCustodian, AttemptToken | PASS_WITH_FINDINGS (F-1 material, F-2 limitation); F-1 re-review PASS | handoff, U2_CP2_REVIEWER_B_REPORT.md (final) |
| Checkpoint 2 final (Reviewer B) | F-2 atomic shock execution, ExecutionBindingV2, explicit genesis, firstTurn, shared ordinal | PASS, no material or minor; 20/20 own probes | evidence/U2_CP2_REVIEWER_B_REPORT.md |
| Checkpoint 3 | market-settlement journal and orchestrator | PASS_WITH_FINDINGS (R-1..R-9, two material), all fixed; re-review N-1..N-4 fixed; F-A..F-E fixed | handoff |
| Checkpoint 3 correction review | A-1..A-3 journal corrections | PASS_WITH_FINDINGS (CP3C-1 minor, resolved in spec) | evidence/U2_CP3_CORRECTION_REVIEW_REPORT.md |
| Checkpoint 5 | Integrated Anvil execution path | PASS_WITH_FINDINGS (0 material, 5 minor, 6 info) | evidence/U2_CP5_REVIEWER_REPORT.md |
| Checkpoint 5b | F1-F5 corrections, mutation dispositions | PASS_WITH_FINDINGS (0 material, 1 minor, 5 info) | evidence/U2_CP5B_REREVIEW_REPORT.md |

Earlier Codex review attempts were cut off by the provider content filter; no Codex review is relied on.

## 2. Findings register (actual)
Solidity: F-1 (per-pool genesis reserves not bound at admission) fixed, V2 binding with explicit genesis; F-2 (shock application lacked on-chain pre-state, deadline, ordinal) fixed by atomic `executeShock` with pre/post-state, inclusive deadline and shared ordinal, reviewed PASS; I-1 informational (Settled event lacked an ordinal) addressed by the new Settled topic.
Rust journal and orchestrator: F1-F7, G1-G5, R-1..R-9, N-1..N-4, F-A..F-E, A-1..A-3 all fixed with regressions; CP3C-1 documentation residual.
Checkpoint 5 (all fixed and re-reviewed in 5b):
- F1 chain provenance was not bound to the journaled submission: now bound to logical key, payload commitment, ordinal, attemptId and binding digest; other-op, other-Turn and other-attempt hashes refused with no checkpoint; unknown-outcome recovery adopts a hash only after receipt reconciliation and durable association; 5b attack matrix all refused.
- F2 start-state verification was optional outside the chain-required policy: now mandatory for every constructor and policy on a chain-capable port; 16 combinations refused in 5b.
- F3 live tests passed silently without Anvil: `verify-live.ps1` reports EXECUTED_AND_PASSED / EXPLICITLY_SKIPPED / ENVIRONMENT_UNAVAILABLE / FAILED and exits non-zero unless all live tests executed and passed.
- F4 late/out-of-order live refusal was mis-attributed: asserts the real reason (mined calldata or signer mismatch) and, for pre-signing refusals, unchanged block and custodian ordinal.
- F5 documentation damage: corrected.
Checkpoint 5b open items: N1 MINOR (see section 5); N2-N6 INFO accepted (section 6).

## 3. Mutation evidence (actual, not a score)
- Solidity authority/custody: 16 mutants (M01-M16), 16 killed.
- Checkpoint 5 reviewer (market-settlement and Anvil port, scratch copy): 23 executed, 10 killed, 13 survived; M09, M14, M21 not run at that time.
- Post-fix targeted negative tests (U2_CP5_MUTATION_DISPOSITION.md): 10 of the 13 survivors and M09, M14, M21 killed; 3 survivors (M01, M01b, M02) classified redundant defence, confirmed by source lines by the 5b reviewer (chain/anvil/mod.rs:140-142 and 182-190, DeploymentAuthority.sol:182-203, 491-508). 5b re-applied 8 mutants (M04, M08, M12, M13, M14, M15, M19, M20), all killed; M09, M10, M11, M21, M27 were not re-applied by the reviewer.
- Earlier journal rounds: F-A..F-E mutants killed except M1a (equivalent); reviewer-added M4b, M4c, M5c..M5e killed, M6 killed by the full suite. Totals across rounds are not summed because labels are reused.
No 100% score is claimed.

## 4. Properties established (with evidence)
- Actual Uniswap v4 PoolManager swaps and scenario shocks driven by the Rust orchestrator on local Anvil; evidence directories under evidence/U2_C4B_evidence/ (reviewer reproduced identical transaction-hash sets on a fresh chain).
- V2 binding independently reconstructed in Rust and compared with the chain and the authorized identity; fenced, altered, missing or unauthorized bindings refused live.
- Shared ordinal across swaps and shocks; inclusive deadline; expiry retry reuses the same ordinal.
- Native fee and rejection semantics preserved (fees Engine-owned; rejected intents send no transaction); chain-vs-Engine checks cover reserves, token balances, ERC-6909 claims, market GC backing and ordinal delta.
- Exactly-once economic application across the seven interruption boundaries on the original chain and deployment; no release while unresolved.
- Missing, early, late, duplicate and out-of-order shock handling and unexplained chain progress fail closed; more than one shock per Turn rejected; firstTurn range and start-state verification enforced.
- Protected U1 contracts, six original vectors, V1/V2/historical vectors, journal.rs and crates/ unchanged; contract sizes within normal limits (DeploymentAuthority runtime 21,656, margin 2,920).

## 5. N1 disposition (MINOR): not reproduced; separate harness fragility found
- Original N1: `c4b2::live_recovery_reopens_every_interruption_boundary_without_resettling` failed once (case after-application-before-journal) on a slowed machine, assertion printed only the case name. A partial diagnostics-only edit (the assertions now print the actual `run_turn` result; none weakened) was made by the Codex worker before it was stopped by the provider's cybersecurity filter. The orchestrator then ran: full suite 234/234; live gate 5 of 5 runs 17/17 executed and passed; the single test in isolation 5 times: 2 passed, 3 failed for a different reason (below). The original failure did NOT recur. Disposition: not reproduced, not proven fixed; the improved diagnostics remain.
- New finding (harness fragility, not a settlement defect): all live tests share one forge broadcast/cache path (`contracts/uniswap-v4/broadcast/DeployU2Attempt.s.sol/31337/` and `cache/DeployU2Attempt.s.sol/31337/`). iso-3 hit Windows `os error 1224` writing `run-latest.json`; the interrupted run left forge recovery state (`cache/.../run-latest.json`, `.recovery.json`, `.recovery.lock`), after which iso-4, iso-5 and the next full regression (16 live tests, live gate 1 executed / 16 failed) refused with "previous broadcast has unfinished operations". The stale files were moved aside intact (not deleted) and the suite and gate were rerun green (234/234; 17/17). Follow-up (not implemented; Codex blocked and no other tool substituted): give each live test its own broadcast/cache directory or pass `--start-fresh`.
- Consequence: the live gate is reliable when run from a clean forge cache; an interrupted run requires clearing that state.

## 6. Accepted INFO and residual limitations
- N2 `contract_backed_gate` checks only the evidence type and `CommittedTurn` fields are public; nothing downstream consumes it yet. N3 `is_test_double()` is port-declared; evidence is still refused. N4 plain `cargo test` counts skipped live tests ok; only the gate distinguishes. N5 crash between signing and the SUBMITTED write during a retry quarantines (fails closed, costs liveness). N6 fee report header markers.
- No on-chain schedule completeness (scenario membership is not completeness) and no on-chain Turn order (ordinal is not logical Turn order); off-chain journal and G1-G3 enforce them.
- Seat funding is journal-only (Seats hold no tokens on chain). Swap and shock operator keys are trusted; admission does not check bytecode.
- Operator keys are the public Anvil mnemonic and are passed on the `cast mktx` command line: acceptable for local Anvil only, not for any public network.
- Anvil process restart, public-chain reorganization, machine failure and public finality are untested. Live Agent delivery and the Match runner are not integrated (U4).
- Several guards are defence in depth without negative tests of their own (documented in the mutation disposition).
- The standard Anvil keys, loopback-only RPC and automine assumptions must change for Sepolia (see U2_NEXT_STEPS_NOTES.md).

## 7. Process incidents
- A reviewer ran `taskkill /F /IM python.exe` (about 17:07 on 2026-12-05) to stop a mutation batch; this is not authorized process management and could have ended unrelated Python processes. Recorded; later workers and reviewers were told to terminate only their own processes by PID. The Checkpoint 5b reviewer and the CP5 fix worker complied (process ledger: 44 Anvil launches, no kill by name).
- Codex worker interruptions: original C4a run stopped without a report; first resume came up read-only (no edits made); later runs completed. The N1 diagnosis run was stopped by the provider's cybersecurity filter after a diagnostics-only edit; not retried and no other implementation tool substituted.
