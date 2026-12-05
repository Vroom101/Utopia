<!-- Final report of the Workstream A independent reviewer (Claude Opus, HIGH, read-only, not an author of F-A..F-E), transcribed verbatim by the orchestrator from the reviewer's hand-back message on 2026-12-05. The reviewer's own file write was refused by its tool policy, and its transcript file is empty. Reviewed source identity: scratchpad/review-a/snapshot.sha256 (sha256 a4afc4647ef64da5..., 34 files); the snapshot's market-settlement was byte-identical to the live repository at review time (reviewer diff -rq). Probes and logs: U2_WORKSTREAM_A_probes/. -->

# Worker A: independent re-review of F-A..F-E (market-settlement `src/journal.rs`)

**Verdict: FAIL.** F-B, F-C, F-D and F-E are closed and their regressions are strong. F-A is only partly closed: one material finding (A-1) and two minor ones (A-2, A-3).

**REPORT.md was not written.** The Write tool refused it: "Subagents should return findings as text, not write report files". I did not work around that refusal. This message is the full report. The probes and logs are saved in `C:/Users/avane/AppData/Local/Temp/claude/s/575402367444/scratchpad/review-a/probes/`:
- `probe_a.rs`, `probe_a.log`
- `mutate.ps1`, `mutate2.ps1`, `mutations.log`, `mutations2.log`
- `baseline.log`

In this report, `review-a/` means `C:/Users/avane/AppData/Local/Temp/claude/s/575402367444/scratchpad/review-a/`.

## 1. Snapshot check and test counts
- **Manifest:** `sha256sum -c snapshot.sha256`, run from `snapshot/`, passed all 34 entries at the start and again at the end. `snapshot/` was never modified.
- **Same as the real repo:** `diff -rq` against `C:/Users/avane/Desktop/Utopia/contracts/uniswap-v4/market-settlement` shows only that repo's `target/` folder. The source files are identical.
- **Work copy needed extra files:** the snapshot has no `schemas/` folder, and `crates/canonical-codec` reads `../../../schemas/*.schema.json` at compile time. The first build failed with 47 "couldn't read schemas/..." errors. I copied `schemas/`, the root `Cargo.lock` and `rust-toolchain.toml` from the real repo (read only) into `work/`. The build used `CARGO_TARGET_DIR=review-a/target` and ran from PowerShell.
- **Full suite:** `cargo test --offline --locked --no-fail-fast` gave **188 passed, 1 failed, 189 total**.
  - The one failure is `guard::crates_economy_engine_is_byte_identical_to_checkpoint_c3d9046` ("Could not access 'c3d9046'"). It needs a git checkout, as expected.
  - `review_r3c` passed 6/6.
- **My probes:** `tests/probe_a.rs`, 10 tests, run with `cargo test --offline --locked --test probe_a -- --nocapture --test-threads=1`. All 10 pass; they print what they observe rather than assert it.
- **Restore check:** `src/journal.rs` was back at its original hash (59a0aaee…ac06) after all mutation runs.

## 2. Each item
**How the mutation checks were run:** each change was applied alone to the work copy of `journal.rs`, then `cargo test --offline --locked --test review_r3c` ran, then the file was restored.

### F-A — checks before an attempt can close as FINISHED: PARTIALLY CLOSED
- **The four listed conditions hold on all three paths.** `Model::check_finished` is called from `Model::check`. That runs on append (`Journal::write`), on reload (`open_mode`) and in the strict verifier (`verify_journal_dir`).
- **Probe `pa3b`:** for each shape below, the append is refused, and the same FINISHED record forged on disk is refused by both the verifier and reload:
  - sealed and planned, never committed
  - commit, then Turn 3 sealed only
  - commit, then Turn 3 with a PREPARED operation
  - an operation RELEASED
  - an operation in CONFIRMED_FAILURE class B
- **Probe `pa3`:** a valid FINISHED is accepted, and any record after it is refused with `AttemptClosed`.
- **Fence marker on disk:** a FINISHED append is refused. `pa2a` shows `Err(Quarantined)`, with 9 record files before and 9 after.
- **Not closed:** see A-1 (missing checkpoint publication) and A-2 (the marker check covers only FINISHED).
- **Regression strength:** strong.
  - Ignoring the result of `check_finished` (M1) fails `fa_finished_requires_commits_and_terminal_operations`.
  - Making the verifier skip the ATTEMPT_CLOSED check (M3) fails it. Making reload skip it (M4) also fails it, so both stored-state paths are really tested.
  - Removing the "at least one commit" clause (M1b), the "no open Turn" clause (M1c) or the "every operation terminal" clause (M1d) each fails it.
  - Removing the live marker check (M2) fails `fa_finished_refuses_a_live_fence_marker`.
  - Removing the "quarantined or fenced" clause (M1a) still passes. That is an equivalent mutant: a quarantined operation is never APPLIED or RELEASED, and a non-FINISHED close already sets `closed`. The clause is redundant protection, not a test gap.

### F-B — only the next Turn can be sealed, planned or prepared: CLOSED
- **Probe `pb`, 14 cases.** Each append is refused and leaves no file behind. The same record forged on disk is refused by both the verifier and reload:

  | Case | Error |
  |---|---|
  | Seal Turn N+2 | `TurnOutOfOrder{4,2}` |
  | Seal 3 while Turn 2 is open | `FirstTurnMismatch{3,2}` |
  | Seal 3 while Turn 2 is sealed only | `FirstTurnMismatch{3,2}` |
  | Seal a committed Turn again | `DuplicateTurnRecord` |
  | Seal with turn null | `MissingField turn` |
  | Seal before firstTurn | `FirstTurnMismatch{1,2}` |
  | Plan an unsealed Turn | `MissingTurnRecord FRAMES_SEALED` |
  | Plan a Turn before its seal | `MissingTurnRecord FRAMES_SEALED` |
  | Plan a committed Turn again | `DuplicateTurnRecord PLAN_COMPUTED` |
  | Commit without a plan | `MissingTurnRecord PLAN_COMPUTED` |
  | Commit an unsealed Turn | `MissingTurnRecord FRAMES_SEALED` |
  | PREPARED for a sealed but unplanned Turn | `MissingTurnRecord PLAN_COMPUTED` |
  | PREPARED for the next, unsealed Turn | `MissingTurnRecord FRAMES_SEALED` |
  | PREPARED for a committed Turn | `IllegalTransition` |

- **Header without firstTurn** (older journals, journal level only): the first seal can be any Turn (`seal 7` accepted), and a second open Turn is refused. This is documented behaviour.
- **Regression strength:** removing the next-Turn check (M5), the open-Turn check (M6) or the "plan needs a seal" check (M7) each fails `fb_only_the_next_turn_can_open`.
  - When firstTurn is declared, the next-Turn check already blocks a second open Turn. So M6 is caught only through the test's "parallel" scenario, which uses a header without firstTurn. That coverage is correct.

### F-C — create refuses a directory that still holds attempt files: CLOSED
- **Refused, nothing written** (`AlreadyExists`, record files already deleted):
  - an evidence file
  - a quarantine file
  - `attempt.fenced` as a file, and as a directory
  - `turn/000002-app.checkpoint`
  - a stray `0000000005.rec`
- **Allowed:**
  - empty `turn/`, `evidence/` and `quarantine/` folders (correct)
  - `turn/notes.txt`, `turn/txn-1-2`, and a directory named like a checkpoint
  - files nested in subfolders of `evidence/` or `turn/`
  - a stray `other.json` at the root

  The code never writes any of the allowed shapes. Its only writers are `evidence/turn-NNNNNN-input.json` (orchestrator.rs:620), `turn/NNNNNN-<app>.checkpoint` (orchestrator.rs:1189), `quarantine/<seq>.rec` (journal.rs:919) and `attempt.fenced` (journal.rs:986). This matches the spec wording, so it is not a defect.
- **Regression strength:** making `has_attempt_artifacts` always return false (M8), or removing only the marker detection (M8m), fails `fc_create_refuses_each_surviving_attempt_artifact`.

### F-D — firstTurn must be a canonical decimal: CLOSED
- **Probe `pd`.** The verifier returns `Corrupt("ATTEMPT_OPEN firstTurn must be a canonical decimal u32 string")` and reload returns `Corrupt(...another firstTurn...)` for each of:
  - `"+2"`, `"02"`, `"-0"`, `" 2"`, `"2 "`, `"2.0"`, `"4294967296"`
  - fullwidth `"２"`, Arabic-Indic `"٢"`
  - `""`, `"0x2"`, the number `2`, `null`, `"2\u0000"`

  The controls `"2"` and `"0"` are accepted.
- **Regression strength:** removing the canonical check (M9) fails `fd_first_turn_requires_canonical_decimal`.

### F-E — checked turn conversion and canonical file bytes: CLOSED
- **Probe `pe`,** run with the edited record both as the last record and as an earlier one. The verifier and reload both return `Corrupt`:
  - "not a canonical record" for: reordered keys, pretty-printed JSON, trailing LF, trailing CRLF, a duplicate `turn` key (same value, and 3 then 2), an extra top-level field with the hash recomputed, and an escaped `\u0046` in kind.
  - "invalid record envelope" for: turn as a string, turn -1, turn 2.0, raw `2e0`, turn 2^32+2 with the hash recomputed, and seq as a string.
- **BOM or uppercase recordHash:** these take the existing torn-record path. As the last record, reload moves the file to `quarantine/` and the verifier refuses the directory. As an earlier record, both return `Corrupt`. This is the existing rule, not an F-E problem.
- **Remaining `as u32`:** `Model::commit` still narrows `body.op.turn` with `as u32` (journal.rs:617). It is safe, because `check` already validated that value with `u32::try_from` (journal.rs:564).
- **Regression strength:** restoring the narrowing cast (M10), or removing the byte comparison (M11), fails `fe_record_files_require_a_canonical_envelope`.

## 3. New findings

### A-1 — FINISHED is accepted on append and on reload while a committed Turn's checkpoint is missing — MATERIAL under the review's rubric
**Probes:** `pa1_journal_finished_over_unpublished_zero_op_commit` and `pa1b_orchestrator_completed_then_zero_op_checkpoint_lost`, using the probe command in section 1.

**Observed:**
```
PA1 [no checkpointSha256] commit_append=Ok(()) finished_append=Ok(()) unpublished_turn=Some(2)
PA1 [no checkpointSha256] verify=Err(Corrupt("Turn 2 is committed but its checkpoint publication is missing or differs from TURN_COMMITTED"))
PA1 [no checkpointSha256] reload=Ok("records=5 closed=true fenced=false last=Some(AttemptClosed)")
PA1 [checkpointSha256 of a file that does not exist] commit_append=Ok(()) finished_append=Ok(()) ... verify=Err(Corrupt(...)) reload=Ok("records=5 closed=true fenced=false ...")
PA1b turn=2 ops=0
PA1b finish=Ok(2) status=Completed
PA1b verify before deletion=Ok(5)
PA1b verify after deletion=Err(Corrupt("Turn 2 is committed but its checkpoint publication is missing or differs from TURN_COMMITTED"))
PA1b resume=Ok status=Completed unpublished_turn=Some(2)
```

**What this shows:**
- **Direct journal API:** a TURN_COMMITTED record for a zero-operation Turn is accepted with no `checkpointSha256` at all, or with the digest of a file that does not exist. A FINISHED close is then accepted on that handle.
- **Three paths disagree:** reload accepts that closed journal, but the strict verifier refuses it.
- **Orchestrator path:** `finish()` correctly refuses an unpublished Turn. But if the zero-operation checkpoint is lost after the attempt completes, `Orchestrator::resume` reports `Completed` while the verifier reports `Corrupt`.
- **Why the reload exemption fails here:** reload skips zero-operation Turns (journal.rs:652-655) on the grounds that the Turn can be replayed. A FINISHED journal is closed, so `run_turn` and `resume_turn` stop at `refuse_if_ended` and the replay can never happen.
- **Inconsistent with itself:** the same deletion on a Turn with an APPLIED operation makes reload return `Corrupt`.

**Caveats:**
- Nothing is applied twice, so this is not an exactly-once violation.
- The spec's F-A row lists only the four conditions, and the spec's reload rule checks only Turns with APPLIED operations. So the behaviour matches the spec; it is the spec's reason (replay) that no longer holds once the attempt is FINISHED.
- It counts as MATERIAL under the brief's rubric: reload accepts stored state that the strict verifier refuses, and the direct API offers a path to finish an attempt the verifier calls invalid.

**Smallest suggested fix (not applied):**
- In `Journal::write`, refuse FINISHED while `first_unpublished(&self.dir, &self.model)` is `Some`.
- In `open_mode`, use `Publications::Committed` when the journal is closed and not fenced.
- Optionally, require TURN_COMMITTED `checkpointSha256` to be a string in `Model::check`.

### A-2 — a fenced open handle still accepts every non-FINISHED record, including TURN_COMMITTED and APPLIED — MINOR
**Probes:** `pa2a_external_marker_then_economic_appends` and `pa2b_failed_fencing_record_then_same_handle_applies`.

**Observed:**
```
PA2a is_fenced=true ; plan/prepared/reserved/submitted/confirmed/turn_committed/applied all Ok(())
PA2a finished=Err(Quarantined) rec_files_before=9 after=9
PA2a verify(before reload)=Err(Corrupt("attempt.fenced exists but the journal does not record the fence"))
PA2a reload=Ok("records=10 closed=true fenced=true ...") ; verify(after reload)=Ok(10)
PA2b quarantine_append=Err(Io("Cannot create a file when that file already exists. (os error 183)")) marker_exists=true is_fenced=true is_quarantined=false
PA2b confirmed=Ok(()) turn_committed=Ok(()) applied=Ok(()) seal next turn=Ok(())
PA2b reload=Ok("records=11 closed=true fenced=true last=Some(AttemptClosed)") ; verify(after reload)=Ok(11)
PA2b op history after reload=["PREPARED","RESERVED","SUBMITTED","CONFIRMED_SUCCESS","APPLIED"]
```

**What this shows:**
- In `pa2b` the handle publishes the fence marker in order to quarantine an operation, then the QUARANTINED record fails to write. I forced the failure by putting a directory at the record's path.
- `is_fenced()` is then true, yet the same handle accepts CONFIRMED_SUCCESS, TURN_COMMITTED and APPLIED for that same operation, and a seal for the next Turn.
- Reload restores the fence, and the verifier accepts the result: an operation APPLIED inside a fenced attempt.

**Why MINOR:**
- The spec's F-A row limits "append also refuses a fence marker already on disk" to FINISHED.
- The orchestrator path is guarded. All 45 `self.quarantine(` calls are in `return Err(...)` position (checked with grep), and the next `run_turn` or `finish` stops at `refuse_if_ended`, which checks `is_fenced()`.
- The status ends as Fenced, never Completed, and nothing is applied twice.

**Open question:** the relayed wording, "An open handle must also check the fence marker before appending", can be read as covering every append. If that was the intent, F-A is open on this point too.

**Smallest suggested fix (not applied):** in `Journal::write`, while `self.is_fenced()` is true, refuse every record that is not itself a fencing record (`fence_body(...)` is `None`).

### A-3 — envelope fields that do not belong to a record's kind are not required to be null — MINOR
**Probe:** `pe`, variants `opId on FRAMES_SEALED` and `to on FRAMES_SEALED` (as the last record).

**Observed:** `verify=Ok(2)` and `reload=Ok("records=2 ... last=Some(FramesSealed)")`.

**What this shows:**
- A forged, correctly hashed and chained FRAMES_SEALED record carrying `opId`, or `from`/`to: "APPLIED"`, passes both the verifier and reload.
- Some code scans `records()` by `to` without checking the kind: `spendable_backing` (orchestrator.rs:515) and the open-operation scan in `finish` (orchestrator.rs:1250). The economic effect of such a record there was not tested.

**Smallest suggested fix (not applied):** in `Model::check`:
- require `op_id`, `from` and `to` to be null on every kind except OP_TRANSITION;
- require `turn` to be null on OP_TRANSITION, ATTEMPT_OPEN and ATTEMPT_CLOSED.

## 4. Tested and found correct
- **Refused appends leave nothing behind:**
  - all 14 `pb` cases write no file;
  - in `pa3` a refused FINISHED leaves the files unchanged and writes no marker;
  - in `pa2a` the count is 9 files before and 9 after.

  Validation happens before the marker is written (journal.rs:980-992).
- **No duplicate application after a refusal (`pa3`):**
  - a second TURN_COMMITTED is refused (`DuplicateTurnRecord`);
  - APPLIED with a different applicationId is refused (`IllegalTransition`);
  - a second APPLIED is refused (terminal state);
  - any record after FINISHED is refused (`AttemptClosed`).
- **Marker beside a valid FINISHED close (the N-1 shape):** the verifier refuses it ("attempt.fenced exists but the journal does not record the fence") and reload reports `closed=true fenced=true`. A race between the `is_fenced()` check and the FINISHED write would leave this same state.
- **Strict check of a replayable zero-operation Turn:** the verifier refuses the missing checkpoint (`pa1b`).
- **Regressions:** `review_r3c` fails under every non-equivalent revert I tried (M1, M1b-d, M2-M11, M8m).

## 5. Untested or limited
- I did not reproduce a real marker race, since there is no hook for it; I reasoned its end state is the N-1 shape above.
- Everything ran on Windows only. The Unix file publication path (`hard_link`, directory fsync) was not run.
- A-3's effect on `spendable_backing` and `finish` was not run.
- A-2's orchestrator-level safety is from reading the code (grep), not fault injection inside the orchestrator.
- The `guard` test was not checked here; it needs git.
- Whether a Turn can commit with fewer PREPARED operations than its plan is an orchestrator question outside F-A..F-E, and was not reviewed.

## 6. Overall verdict: FAIL
- F-B, F-C, F-D and F-E: CLOSED, with strong regressions.
- F-A: PARTIALLY CLOSED.
  - A-1 (MATERIAL under the rubric): FINISHED is accepted on append and on reload over an unpublished committed zero-operation Turn, and resume reports Completed while the strict verifier refuses.
  - A-2 (MINOR): a fenced open handle still accepts economic records.
  - A-3 (MINOR): loose envelope fields.

If you accept the spec's rule that reload checks only Turns with APPLIED operations, even for closed journals, A-1 drops to MINOR and the verdict becomes PASS_WITH_FINDINGS.
