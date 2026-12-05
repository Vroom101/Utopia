<!-- Checkpoint 2 independent review of F-2 closure, ExecutionBindingV2 and firstTurn. Independent Claude Opus HIGH reviewer ("Reviewer B"); not an author of the reviewed code. Recorded by the orchestrator on 2026-12-05 from the reviewer's hand-back message, with every verdict, count, hash and observed result as reported. Probes and logs: C:/Users/avane/AppData/Local/Temp/claude/s/575402367444/scratchpad/review-b/probes/ (session scratchpad; not durable). Reviewed source identity: scratchpad/review-b/snapshot.sha256 (52 files, manifest sha256 bf933e61b5b6510593de1a821dda98740083b1c10c015353babaf865fa633b67). The reviewer confirmed that the live repository matched the manifest byte for byte. -->

# Checkpoint 2 review: F-2 shock boundary, ExecutionBindingV2, firstTurn

**Verdict: PASS.** No MATERIAL or MINOR defects. Four residual notes (R1-R4), none a defect in this change. R1 is a mandatory Checkpoint 4 integration item.

## 1. Source identity and suites
- Key files: DeploymentAuthority 3ddc3802, SettlementCustodian 3c52f693, ExecutionBindingV2 a0095602, binding.rs d6c2f2d8, binding_v2_vectors.json 4b10ec2c.
- The U1 contracts are byte-identical: hook 849129c3, router 2b00d67a, OperationIdentity 3bbf814b, ControlledGameToken 07cdc6d9.
- Work-copy `src/` hashes are unchanged after all probes.
- Foundry: 252 passed, 0 failed, 26 suites.
  - A first run had 31 failures, all caused by `vm.writeFile` into a `test-results/` directory missing from the reviewer's copy. These were not code faults; that log is kept.
- identity-rs (`--offline --locked`): 24 passed (23 lib + regen).
- `crates/`, `docs/normative`, the root `Cargo.toml` and `Cargo.lock` are clean.
- Reviewer probes: 20/20 passed (`ReviewBProbes.t.sol`, `probes_run3.log`). Two earlier probe compile failures were in the reviewer's own probe file (via_ir stack too deep). The reviewer fixed them by splitting functions; no assertion was removed.

## 2. Verdicts
- **F-2: PASS (verified in code).** `executeShock` checks, in order:
  1. shock operator;
  2. admitted V2 digest;
  3. hook and exact RAW pool id;
  4. `turn >= firstTurn`;
  5. recomputed logical key;
  6. live pre-state qty and mGC;
  7. custodian inclusive deadline and next ordinal;
  8. hook magnitude, Merkle leaf and DuplicateShock;
  9. post-state (qty == plan, mGC unchanged).

  Other F-2 properties:
  - All checks run in one transaction under `nonReentrant`.
  - `applyRawShock` is absent from the authority ABI. The hook's `shockController` is immutable and is checked at admission. The custodian's `consumeShockOrdinal` and `settleSwap` are authorizer-only, and `bind` is one-shot.
  - Only the hook applies the shock formula.
  - The ordinal is shared by swaps and shocks.
  - The Turn is separate from the block deadline. No wall-clock time is used.
- **V2: PASS.**
  - New 27-field type string; aggregate backing is derived.
  - Each genesis field and gcSupply is compared to live state individually.
  - A V1 or foreign digest is refused on both execution paths.
  - Rust `binding::v2` encodes independently. The generator calls `binding_digest_v2`, the Solidity tests recompute every row, and the regen test is byte-exact.
  - `binding_vectors.json` 239c3994 is unchanged and marked superseded in the docs, the library comments and the V2 JSON status.
  - The historical file a7d16bd1 differs only in its genesisHash/expected values.
- **firstTurn: PASS.**
  - It is in the digest, stored at admission, and has no setter.
  - Both paths enforce it.
  - It cannot be bypassed through the swap turn field: the router forwards `op.swap.turn` and the hook recomputes the key (P12).
  - It is distinct from the ordinal and the deadline.

## 3. Findings
None MATERIAL or MINOR. Residuals (NOT A DEFECT / INHERENT, each probe-confirmed):
- **R1 (Checkpoint 4 integration item):** scheduled leaves before firstTurn are valid Merkle leaves but are refused on chain (P10: Turns 1-4 with firstTurn 5). market-settlement currently derives the schedule and G3 from Turn 1, so it would fail closed when firstTurn > 1. G1/G3 must start at `first_turn`. Genesis reserves must equal the Engine state at the start of firstTurn; nothing on chain links these, so it is the owner's admission responsibility.
- **R2:** Turn order is not enforced on chain (documented). Shocks for Turn 7, then 3, then a swap for Turn 9, then a shock for Turn 2 all settle at consecutive ordinals (P14). Off chain, the journal, the verifier and G3 enforce order.
- **R3:** the operator can pick among several leaves for one Turn, because the logical key excludes direction and magnitude. The remaining leaves then fail with DuplicateShock (P15). This is harmless with at most one leaf per Turn; off chain, G1 checks the scheduled direction and magnitude.
- **R4:** firstTurn has no upper limit. u32::MAX is admitted, and then only Turn u32::MAX can run (P08c). This is an owner-chosen value.

## 4. Verified correct (probes)
- **P01:** a RAW key with currencies reversed, fee 500, tickSpacing 60, or the PART pool gives WrongPool. A foreign hook gives WrongHook.
- **P02:** `expectedNextQty` equal to the pre-state, off by ±1, or the opposite direction's result gives ShockMismatch.
- **P03:** a zero-realized shock consumes its key and ordinal; the same Turn is refused in either direction afterward.
- **P04:** failures inside the hook revert after `consumeShockOrdinal`, and the ordinal stays at 0.
- **P05:** a deadline equal to `block.number` is accepted. `block.number + 1` and 0 give Expired.
- **P06:** five ops in one block take ordinals 1-5. Reused or skipped ordinals give BadOrdinal on both paths, and conservation holds.
- **P07/P07b:** another attempt's digest, a zero digest, a fenced attempt's digest, and the right digest with another attempt id are all refused.
- **P08a/b:** gcSupply ±1 or a token supply mismatch gives BadGenesis. firstTurn 0 gives BadIdentity.
- **P09:** after `rotateOperators`, the old keys are Unauthorized and the new key runs the same op with the same digest.
- **P11:** 8 unauthorized callers are refused on `consumeShockOrdinal`, the hook's `applyRawShock`, and `settleSwap`.
- **P13:** a look-alike custodian that re-enters is blocked (ReentrancyGuardReentrantCall). The real contracts have no callback path.
- **P16:** an mGC-only stale pre-state gives StaleState.
- **E01:** Rust/Solidity encoding edge case at u32::MAX, u64::MAX chainId, u128::MAX amounts and all-ones addresses. Digest f65bf759... is identical in both languages, and the GC genesis hash matches.
- **Mutation:** B2's 16/16 kills stand. Each mutant the reviewer prepared is already killed by an existing test. Removing the post-state mGC check is an equivalent mutant (defence in depth).

## 5. Untested and assumptions
- Admission does not check deployed bytecode, so the trusted owner could admit a look-alike contract. This is documented.
- The provenance of the historical V1 file cannot be checked in git (untracked).
- Values of 2^128 or more cannot be represented in the Rust u128 type. They are unreachable within native bounds; untested.
- Not reviewed: Anvil mempool concurrency and the Rust market-settlement port.

## 6. Interface notes for Checkpoint 4
- Use `binding::v2::binding_digest_v2` for both `executeSwap` and `ShockOp.bindingDigest`.
- The ordinal is `custodian.lastOrdinal() + 1`; read it on recovery.
- ShockOp uses the exact RAW key (fee 0, tickSpacing 1, sorted currencies). `expectedNextQty` comes from the Engine shock rule, with mGC unchanged.
- Decode the new `Settled` topic0, `ShockSettled`, `ShockOrdinalConsumed` and `ShockApplied`.
- `attempt()` layout: firstTurn follows attempt; rawPoolId follows bindingDigest.
- `Config::first_turn` equals the binding's firstTurn, and G1/G3 start at `first_turn` (R1).
- Reject amounts wider than u128 and chain ids wider than u64 before admission.

## 7. Overall: PASS
