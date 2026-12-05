<!-- Checkpoint 3 gate review of the A-1..A-3 correction. Independent Claude Opus HIGH reviewer (not the fixer, not the Workstream A reviewer, not an F-A..F-E author). Recorded by the orchestrator on 2026-12-05 from the reviewer's hand-back message. Sections 1, 2 and 6 and the finding are reproduced in substance, with every verdict, count, hash and observed output as reported; the full raw logs and probe sources are in U2_CP3_CORRECTION_REVIEW_probes/. Reviewed source identity: scratchpad/review-a2/snapshot.sha256 (sha256 ff3ba548eca1248a20c22687b417d008be1359def4c9e8f2131eaef88c843d37, 37 entries, sha256sum -c passed at start and end); src/journal.rs b0ce60b17d0f1823b76d052c71a3c257d51aa88622514af7a09c15cde162889a; previous journal.rs 59a0aaee82efc9e2fa50b62c80ef3c97b416426bed8d2b6a670d736b9362ac06. Reviewer note: crates/economy-engine (a dependency) is in the snapshot but not covered by the manifest. -->

# Checkpoint 3 gate review: A-1..A-3 correction (market-settlement `src/journal.rs`)

**Verdict: PASS_WITH_FINDINGS.** A-1, A-2 and A-3 are CLOSED. One MINOR finding, no MATERIAL finding. The fixer's RED, GREEN and mutation claims reproduce.

## 1. Source identity and suite
- Diff against the previous snapshot: only `src/journal.rs`, `tests/review_r3.rs` (one closure gains `checkpointSha256`) and the new `tests/review_r3d.rs` (6 tests).
- `cargo test --offline --locked --no-fail-fast` in the work copy: 194 passed, 1 failed, 195 total. The failure is the git-dependent guard test. Log: `full_suite.log`.

## 2. Verdicts (original reviewer probes `probe_a.rs` re-run unchanged, plus new probes `probe_a2.rs`; logs `probes.log`, `probes_q1c.log`)
- **A-1 CLOSED** on append, reload, the strict verifier and the direct API:
  - pa1 with no digest: `commit_append=Err(MissingField{TURN_COMMITTED, checkpointSha256})`.
  - pa1 with the digest of a missing file: `finished_append=Err(Corrupt("Turn 2 is committed but its checkpoint publication is missing..."))`. verify=Err. Reload of the OPEN journal is Ok (documented replay exemption).
  - pa1b: `resume=Err(Journal(Corrupt(...)))`; before the fix it returned `Ok status=Completed`.
  - Q3 (multi-Turn): verify and resume fail closed after the checkpoint is lost.
  - Q6: a non-string digest gives MissingField. A non-digest string is accepted on append, but FINISHED and the verifier then refuse it.
- **A-2 CLOSED:**
  - pa2a: `plan=Err(Quarantined)`, nothing written.
  - pa2b: `confirmed=Err(Quarantined)`; TURN_COMMITTED, APPLIED and the next seal are refused. The op history after reload is `[PREPARED, RESERVED, SUBMITTED]`; before the fix it ended `..., APPLIED`.
- **A-3 CLOSED:**
  - The pe tail variants now give Corrupt on verify and reload; before the fix they returned Ok(2).
  - The Q5 variants (opId or `to` on ATTEMPT_CLOSED, `from` on PLAN_COMPUTED, `turn` on OP_TRANSITION, `turn` on ATTEMPT_OPEN) all give Corrupt. The controls give Ok.
- **RED reproduced:** `review_r3d` on journal.rs 59a0aaee fails all 6 tests at lines 104, 172, 130, 264, 200 and 307 (`red_and_m5.log`). One earlier run was invalid because a stale mtime meant no rebuild; it is kept as `red_and_m5.INVALID_stale_mtime.log`.
- **Mutation (reviewer's own, `mutations_r3d.log`):**
  - KILLED: M1 (FINISHED unpublished check off), M2 (reload scope always Applied), M3 (digest string rule off), M4 (A-2 FINISHED-only), M4b (A-2 uses `model.fenced` only), M4c (A-2 ignores the disk stat), M5a–M5e (each A-3 sub-rule).
  - M6 (reload scope always Committed) survives r3d alone but is killed by the full suite: `f6_...`, `r9_...` and `n3_...` (`mutations_M6_fullsuite.log`).
  - The kill sets match the fixer's log.
  - The original F-A..F-E mutants re-run against r3c and r3d are all KILLED except the equivalent M1a (`mutations_orig_r3c_r3d.log`).

## 3. Finding
- **MINOR (reviewer's label "N-1"; recorded as CP3C-1 to avoid clashing with the earlier N-1):** the comment and the spec justify the Applied reload scope for FENCED closed journals with "replay", but a fenced attempt can never replay. Probe Q3f observed: `verify=Err(Corrupt("Turn 2 is committed but its checkpoint publication is missing…")) resume=Ok(status=Fenced spendable=0)`.
  - Why MINOR: it fails closed (Fenced, never Completed, spendable 0), nothing is applied twice, and the orchestrator writes the checkpoint before TURN_COMMITTED.
  - Suggested fix: state the real reason (keep the fence observable) in the comment and spec, or use Committed for all closed journals.
- **Not defects:**
  - `open_for_tests` over a marker with no records now returns Quarantined; production `create` and `open_existing` are unaffected.
  - The digest format is checked only as a string, per the spec.
  - Pre-existing wrong error label (AttemptClosed) after a failed fencing close; the refusal itself is correct.
  - Both end states of the marker race fail closed (Q4a, Q4b).

## 4. Verified correct
- Legitimate post-fence writes work (Q1, Q1b, Q1c, Q1c2, Q1c3).
- The A-3 rule matches every writer call site. Q2: 32 records in 7 envelope shapes, 0 violations.
- The digest rule breaks no orchestrator journal, including zero-op Turns and replays.
- Committed scope does not break resume of a legitimately FINISHED attempt.
- The extra stat fails closed (a directory marker counts as fenced).
- Exactly-once checks (review_r2/r3/r3b/r3c, recovery, followup) pass.
- The review_r3 test change keeps its meaning.
- The spec matches the code, except for the CP3C-1 rationale.

## 5. Untested
- A real concurrent marker race.
- Stat errors other than NotFound or a directory.
- Unix publication paths.
- The guard test (needs git).
- The full suite under each A-2 and A-3 mutant (only M6 was run on the full suite).

## 6. Overall: PASS_WITH_FINDINGS
