# U2-D Settlement journal specification

Phase U2-D, branch `feat/uniswap-v4-engine`. **SPECIFICATION ONLY. Nothing here is implemented, executed or tested.** Every test, checkpoint and assertion below is a requirement, status UNEXECUTED. Labels: VERIFIED = read in source at the cited location; INFERENCE = reasoned; UNVERIFIED = not established. Built on the accepted design C in `U2_ENGINE_INTEGRATION_DESIGN.md` (traits `SettlementPort`, `MarketJournal`, `TurnSettlement`; Turn state machine, sections 6-7). The first tranche drives `economy_engine::step` directly; `match-runner` is not edited. Status labels unchanged: P20 UNCALIBRATED, `EXECUTION_NOT_VERIFIED`, `RANKED_NOT_AUTHORIZED`. Companion: `U2_FEE_AND_FUNDING_REPORT.md`.

Scope: local disposable EVM crash recovery only. No public-chain recovery, finality or reorg claim is made (section 9).

## 1. Terms and what the chain can show (VERIFIED in `AgentCapitalMarketHook.sol`)

| Term | Definition |
| --- | --- |
| Operation id (`opId`) | The logical key of `OPERATION_IDENTITY.md` (`logicalSwapKey` or `logicalShockKey`, 32 bytes). Journal key is `(attemptId, opId)`. |
| Payload commitment | `swapPayload` / `shockPayload` hash. Binds pool, direction, amount, minOut, payer, recipient (swap) or direction and magnitude (shock). |
| Plan | The unmodified Engine's output for the Turn (`TurnPlan`): ordered events, output state digest. The single decision point for economics. |
| Application | The one atomic durable replacement of the Turn state by the plan output (section 6). Under design C this happens once per Turn, not once per op. |

Observable on chain by operation id:

| Observable | Source | Meaning |
| --- | --- | --- |
| `consumed(logicalKey)` | public mapping, hook line 114 | `true` only if a swap or shock **succeeded** in a canonical block (the consumption is written in `_consumeSwap` line 350 and `applyRawShock` line 231 and rolls back with any revert). Shock consumes even at realized 0. |
| `OperationSettled(logicalKey idx, payloadCommitment idx, turn idx, seat, intentIndex, amountIn, amountOut)` | emitted in `_beforeSwap`, after `reserves[id]` write | Success evidence for a swap: filter by topic1 = opId. Carries no pre-reserves. |
| `CustomSwap(pool, buy, amountIn, amountOut, qty, mgc)` | same tx | Post-swap reserves. Pre-reserves are derived by reading `reserves(poolId)` at the parent block hash, or from the previous settled op. |
| `ShockApplied(poolId, logicalKey, payloadCommitment, turn, inject, magnitudePercent, requestedQty, realizedQty, previousQty, newQty)` | `applyRawShock` | Success evidence for a shock: logicalKey is topic2. Carries previous and new qty. |
| `reserves(poolId)` | public mapping | Current `(qty, mgc)`. There is no revision counter on chain (D3 of the design would add one). |

Not observable: a reverted, dropped, pending or never-sent submission (no state, no log; all look like `consumed == false`), the submitter, the pre-reserves of a swap from the event alone. Distinguishing these needs the journal's recorded transaction hashes, `eth_getTransactionReceipt`, and the executor account nonce.

## 2. States

| State | Meaning | Durable evidence required |
| --- | --- | --- |
| `PREPARED` | Op derived from the plan and its commitments computed. Nothing encumbered or signed. | opId, payload commitment, plan digest, plan op index. |
| `RESERVED` | Input encumbered (U2-B `fund`, idempotent by opId) and the authorization outbox entry exists. No executable artifact has left the process. | amount reserved, asset, expected pre-state, authorization ref. |
| `SUBMITTED` | A signed transaction exists and its identity and raw bytes were journaled **before** any broadcast. The tx may or may not have been broadcast. | signer, nonce, tx hash, raw tx bytes, gas params, submission seq. |
| `OUTCOME_UNKNOWN` | Outcome of every recorded tx cannot be established now (restart, timeout, RPC error, node loss). Fenced. | reason code, last lookup result, tx set. |
| `CONFIRMED_SUCCESS` | A receipt was verified equal to the plan op (section 5.2). | the settlement receipt. |
| `CONFIRMED_FAILURE` | Proven not executed and not executable (section 5.3), classified B (infrastructure) or D (contract rejection). | failure class, evidence, fence proof. |
| `APPLIED` | The Turn checkpoint containing this op's economic effect was durably published. | application id, new state digest. |
| `RELEASED` | Encumbrance freed with proof of no success and no executable authorization. Terminal. | release proof. |
| `QUARANTINED` | Integrity failure. Terminal for the attempt (design section 7). Never converts to a rejection, never falls back to native. | reason code, evidence. |

Distinction preserved from the custody design: `RELEASED` is only about funds. A native-valid op that cannot settle is never an ordinary game rejection; it ends in `QUARANTINED` or in a retry of the identical op.

## 3. Transition table

Rows are exhaustive. Any pair not listed is **forbidden** and the journal writer rejects it (`ILLEGAL_TRANSITION`).

| From | To | Allowed when | Notes |
| --- | --- | --- | --- |
| (none) | `PREPARED` | Plan computed and its digest journaled (`FRAMES_SEALED` and `PLAN_COMPUTED` of the op's Turn exist); the Turn is not committed. | One record per planned op, in plan order. |
| `PREPARED` | `RESERVED` | Previous op in the attempt is `CONFIRMED_SUCCESS` or the op is first; funding encumbrance succeeded. | One outstanding op per attempt. |
| `PREPARED`, `RESERVED` | `RELEASED` | No `SUBMITTED` record exists for the op; attempt aborted cleanly. | Frees encumbrance only. |
| `PREPARED`, `RESERVED` | `QUARANTINED` | Preflight reverts on a native-valid op, or chain shows the slot consumed. | Class D, or unjournaled submission. |
| `RESERVED` | `SUBMITTED` | Preflight (optional) agrees with plan; tx signed; record fsynced. | Write-ahead: broadcast only after this record is durable. |
| `SUBMITTED` | `SUBMITTED` | New record with new `submission seq`: rebroadcast of identical signed bytes, or a replacement tx for the same op (gas bump, same nonce). | Rules in section 7. |
| `SUBMITTED` | `OUTCOME_UNKNOWN` | Broadcast error, timeout, restart with no terminal tx knowledge, node loss. | Recovery always enters here first if state is `SUBMITTED` with no verdict. |
| `SUBMITTED`, `OUTCOME_UNKNOWN` | `CONFIRMED_SUCCESS` | Lookup finds `consumed == true` and the verified receipt (5.2). | Direct from `SUBMITTED` is allowed (chain shows success while journal says submitted). |
| `SUBMITTED`, `OUTCOME_UNKNOWN` | `CONFIRMED_FAILURE` | 5.3 proof satisfied. | Class B or D. |
| `OUTCOME_UNKNOWN` | `OUTCOME_UNKNOWN` | Lookup repeated, still undecided. | Record only when the reason or evidence changes. |
| `OUTCOME_UNKNOWN` | `SUBMITTED` | Fresh lookup at head shows `consumed == false`, no tx pending or mined-success, then identical op re-signed or rebroadcast. | Section 7. |
| `CONFIRMED_FAILURE` (class B) | `SUBMITTED` | Retry budget not exhausted (default 3 per op) and identical op. | Never for class D. |
| `CONFIRMED_FAILURE` (class B) | `RELEASED` | Attempt is being voided and fence proof recorded. | Terminal. |
| `CONFIRMED_FAILURE` (class D) | `QUARANTINED` | Always. | No other exit. |
| any non-terminal | `QUARANTINED` | Any integrity failure (section 8 table). | Sticky. |
| `CONFIRMED_SUCCESS` | `APPLIED` | Turn checkpoint published and verified (section 6). | Only after **all** ops of the Turn are `CONFIRMED_SUCCESS`. |
| `CONFIRMED_SUCCESS` | `RELEASED` | **Forbidden.** | A confirmed success is never released and never re-run. |
| `OUTCOME_UNKNOWN`, `SUBMITTED` | `RELEASED` | **Forbidden.** | Never release funds while the outcome is unknown. |
| `APPLIED`, `RELEASED`, `QUARANTINED` | anything | **Forbidden.** | Terminal. |
| `CONFIRMED_SUCCESS` | `SUBMITTED` / new opId | **Forbidden.** | A confirmed success is never resubmitted under any id. |

Turn-level records (not per op): `ATTEMPT_OPEN` (seq 0), `FRAMES_SEALED`, `PLAN_COMPUTED`, `TURN_COMMITTED`, `ATTEMPT_CLOSED`. They carry the digests the design lists (section 6.4 of the design).

## 4. Persisted fields

Every record carries the fixed header: `v = "market-journal/v1"`, `seq`, `prevHash`, `recordHash`, `kind`, `attemptId`, `opId` (absent on Turn-level records), `from`, `to`, `wallTimeUtc` (informational, never hashed into economics).

| Field group | Fields | First required at |
| --- | --- | --- |
| Logical identity | `opId`, `opType` (1 swap, 2 shock), `turn`, `seat`, `intentIndex` (swap) or `poolId` (shock) | `PREPARED` |
| Authorized payload | `payloadCommitment`, `poolId`, `zeroForOne`, `amountSpecified`, `minOut`, `payer`, `recipient` (swap) or `inject`, `magnitudePercent` (shock); `identityVersion = "V1"` | `PREPARED` |
| Match and attempt identity | `logicalMatchId`, `attemptId`, `matchDomain`, `scenarioId`, `rulesetSha256`; `firstTurn` (additive, re-review N-4) | `ATTEMPT_OPEN` |
| Deployment identity | `chainId`, `hook`, `router`, `executor`, `deploymentRecordDigest`, runtime code hashes | `ATTEMPT_OPEN` |
| Plan binding | `planDigest`, `planOpIndex`, `expectedAmountIn`, `expectedAmountOut`, `expectedPreReserves {qty, mgc}`, `expectedPostReserves`, `prevStateDigest`, `nextStateDigest` | `PREPARED` |
| Reservation | `reservedAsset`, `reservedAmount` (GC mGC for buy, item qty for sell), `expectedReserveRevision` (see below), `fundingRef` | `RESERVED` |
| Submission | `submissionSeq`, `signer`, `nonce`, `txHash`, `rawTx` (hex), `maxFeePerGas`, `gasLimit`, `chainViewId` (genesis hash) | `SUBMITTED`, before broadcast |
| Unknown | `unknownReason` (`RESTART`, `TIMEOUT`, `RPC_ERROR`, `NODE_LOST`), `lastLookup` | `OUTCOME_UNKNOWN` |
| Settlement receipt | `txHash`, `blockNumber`, `blockHash`, `txIndex`, `logIndex` of the settlement event, `status`, `gasUsed`, event `amountIn`/`amountOut`, event `payloadCommitment`, `consumedAtBlock = true`, `preReservesObserved`, `postReservesObserved`, `finalityRule = "LOCAL_INSTANT"`, `finality_ref = null` (reserved) | `CONFIRMED_SUCCESS` |
| Failure | `failureClass` (B or D), `revertSelector` (decoded hook error or none), `evidence`, `fenceProof` | `CONFIRMED_FAILURE` |
| Application | `applicationId`, `turnCheckpointDigest`, `nextStateDigest` | `APPLIED` |
| Release | `releaseProof` | `RELEASED` |
| Quarantine | `reasonCode`, `evidence` | `QUARANTINED` |

`expectedReserveRevision`: the hook has no revision counter, so under V1 this is the pair `expectedPreReserves` plus a journal-side per-pool ordinal (count of confirmed swaps and shocks on that pool in the attempt). The orchestrator checks that the chain reserves equal `expectedPreReserves` before `SUBMITTED` (off-chain stale-state check). On-chain enforcement is the optional identity V2 (D3), not assumed here.

Raw RPC responses are stored beside the journal (`evidence/`), referenced by SHA-256, never inside canonical events.

## 5. Verification rules

### 5.1 Operation derivation
Ops come only from plan events: every `SWAP_EXECUTED` correlated by `(seat, intentIndex)` with its `INTENT_COLLECTED`, plus the START `SHOCK_APPLIED`. Rejected intents and fee-only outcomes produce no op (companion document, class A).

### 5.2 Receipt equality (`CONFIRMED_SUCCESS` gate)
All must hold, otherwise `QUARANTINED` (`RECEIPT_DIVERGENCE`): `status == 1`; log emitted by the recorded `hook`; event `logicalKey == opId`; event `payloadCommitment ==` the journaled commitment; `amountIn`/`amountOut` equal the plan event; pre and post reserves equal `expectedPre/PostReserves` (and for shocks `requested, realized, previous, new` equal the plan `SHOCK_APPLIED`); `consumed(opId) == true` at `blockHash`; block hash is in the canonical chain of the same `chainViewId`.

### 5.3 Failure proof (`CONFIRMED_FAILURE` gate)
All must hold: `consumed(opId) == false` at head; for **every** recorded tx, either a receipt with `status == 0`, or its nonce is below the executor's latest account nonce with no receipt for that hash (replaced or dropped); no recorded tx is pending in the node pool; and the executor key is held exclusively by the orchestrator, so no unrecorded signed copy exists (local EVM only; UNVERIFIED for any shared key). Identity V1 carries no validity window, so non-executability is established by nonce supersession plus key exclusivity, not by expiry. Class D if the decoded revert selector is any hook error (`PARAMS`, `QTY_CAP`, `INPUT_CAP`, `ZERO_OUTPUT`, `OUTPUT_QTY_CAP`, `RESERVE_BOUND`, `SLIPPAGE`, `InvalidOperationIdentity`, `OperationAlreadyConsumed`, ...); class B otherwise (out of gas without a decoded selector, nonce too low, underpriced).

## 6. Exactly-once economic application

Facts (VERIFIED): `step` is pure and returns state and events in one value; the runner commits with one in-memory assignment (`play.rs:311-312`); no per-Turn durable checkpoint exists today (INFERENCE). Under design C the Rust ledger is the Engine's Turn state. The fee, swap legs and every other transfer are produced by the unmodified `step` and are applied only by publishing that output once.

| Key | Definition | Guards |
| --- | --- | --- |
| Chain idempotency key | `opId` (consumed on success by the hook) | Second chain execution of the slot reverts `OperationAlreadyConsumed`. |
| Application idempotency key | `applicationId = SHA-256("market-app/v1" , attemptId, turn, planDigest)` | One Turn checkpoint per `(attemptId, turn)`. |

Atomic application, in this order:

1. Precondition: every op of the Turn is `CONFIRMED_SUCCESS`; plan recomputed from sealed frames equals journaled `planDigest`; receipt equality (5.2) rechecked; pre-commit reserve check (design 6.5).
2. Publish `turn/<turn>-<applicationId>.checkpoint` using the coordinator `write_once` discipline (temp file `create_new`, `write_all`, `sync_all`, `rename_no_replace`, `sync_dir`; `crates/match-runner/src/coordinator/storage.rs:34-56`). The file holds the plan's `state`, `events`, and `stateDigest`. Because the name embeds the digest-derived id and rename never replaces, this is the **single linearization point**: the Turn is applied if and only if this file exists with a matching digest.
3. Append `TURN_COMMITTED`, then one `APPLIED` record per op (each referencing `applicationId`). These records are derivable from step 2 and are idempotent to re-append.
4. Only then does the runner replace its in-memory `state` and `events`.

Consequences: a crash before step 2 means not applied (recompute, no double charge); a crash after step 2 means applied (recovery completes step 3 and loads the state from the file); a second application attempt hits `rename_no_replace` failure or an existing matching file and is a no-op; a mismatching file under the same name is `QUARANTINED` (`APPLICATION_CONFLICT`). The ledger cannot be applied twice because the only mutation is the one write-once publication. The journal and the ledger are atomic together by making the journal's `APPLIED` a function of the file, not a prerequisite for it.

## 7. Rules

| Rule | Statement |
| --- | --- |
| R1 Never release on unknown | `RELEASED` is unreachable from `SUBMITTED` and `OUTCOME_UNKNOWN`. A revert, dropped tx, RPC timeout or missing receipt alone is `OUTCOME_UNKNOWN`. |
| R2 Never resubmit a confirmed success | From `CONFIRMED_SUCCESS` or whenever `consumed(opId) == true` is observed, resubmission is forbidden under the same or any new id; the only path is `APPLIED`. |
| R3 Write-ahead | Nothing executable leaves the process before its `SUBMITTED` record (with raw tx bytes) is durable. A record lost to a torn write therefore proves the following broadcast never happened. |
| R4 Identical resubmission allowed iff | (a) state is `OUTCOME_UNKNOWN` after a lookup in this recovery pass, or `CONFIRMED_FAILURE` class B; (b) lookup at head shows `consumed == false`; (c) no recorded tx is pending or mined-success; (d) the new tx carries the byte-identical call (same `opId`, `payloadCommitment`, pool, direction, amount, minOut, hook, router) with either the same nonce (rebroadcast or gas bump) or, if all prior nonces are superseded, the next nonce; (e) retries for the op do not exceed 3 (then `QUARANTINED`, class B exhaustion); (f) never for class D. |
| R5 Same slot, new attempt | A new attempt is a new `matchDomain` and hook (identity doc "Recovery versus a new attempt"); never a way to re-run a slot of an unfinished attempt. |
| R6 One outstanding op | The next op moves from `PREPARED` to `RESERVED` only after the previous op is `CONFIRMED_SUCCESS`. |

Contract safety net: even a wrongly duplicated submit cannot execute twice because the hook reverts `OperationAlreadyConsumed`. The journal does not rely on that and treats such a revert on a slot it believes unsettled as evidence that the slot is consumed (look up, do not retry).

### Lookup-by-operation-id semantics

`lookup(opId)` returns one of `NotSeen | Pending(txs) | Confirmed(receipt) | Reverted(tx, selector) | Inconsistent(why)`. Steps: (1) `consumed(opId)` at head and at the latest known block hash; (2) `getLogs` for topic1 or topic2 = opId over the full range from deployment; (3) `getTransactionReceipt` for every recorded tx hash; (4) executor account latest and pending nonce.

| consumed | Log with opId | Journal says | Result and action |
| --- | --- | --- | --- |
| true | yes, commitment and amounts match plan | `SUBMITTED` / `OUTCOME_UNKNOWN` | `CONFIRMED_SUCCESS` with the log's block, tx, log index. Chain shows success while journal says submitted: journal catches up, no resubmission. |
| true | yes, commitment equals journal, amounts differ | any | `QUARANTINED` `RECEIPT_DIVERGENCE`. |
| true | yes, commitment differs from journal | any | `QUARANTINED` `SLOT_CONSUMED_BY_OTHER_PAYLOAD`. |
| true | yes | `PREPARED` / `RESERVED` (no `SUBMITTED`) | `QUARANTINED` `UNJOURNALED_SUBMISSION` (executor key misuse). |
| true | not found | any | Remain `OUTCOME_UNKNOWN` (resubmit forbidden, log retrieval retried); `QUARANTINED` after bounded retries, `CHAIN_VIEW_INCONSISTENT`. |
| false | no, receipt `status 0` for a recorded tx | any | Apply 5.3, then `CONFIRMED_FAILURE`. |
| false | no, tx pending | `SUBMITTED` | Wait. |
| false | no, no receipt, nonce not advanced | `SUBMITTED` / `OUTCOME_UNKNOWN` | Stay `OUTCOME_UNKNOWN`; R4 resubmission permitted. |
| false | no, nonce advanced, no receipt for our hashes | `SUBMITTED` / `OUTCOME_UNKNOWN` | 5.3 satisfied: `CONFIRMED_FAILURE` class B if key exclusive. |
| any | any, recorded block hash not on chain | `CONFIRMED_SUCCESS` or earlier | `QUARANTINED` `CHAIN_VIEW_MISMATCH` (node reset or reorg; no public claim). |

## 8. Record format and storage

| Aspect | Rule |
| --- | --- |
| Layout | Directory `market-journal/<attemptId-hex>/`, one file per record: `<seq:010>.rec`. Same family as the coordinator's per-marker write-once files. A derived `market-journal.v1.jsonl` (records concatenated in seq order) is exported to the evidence sidecar at `finish`. |
| Encoding | Canonical JSON (repository `canon`), UTF-8, no trailing whitespace. Reload and strict verification require each record file to match the canonical serialization of its parsed record byte for byte. An envelope `turn` is null or an unsigned 32-bit JSON integer. Extra envelope fields and noncanonical encodings are corrupt (F-E). Envelope fields of another record kind must be null (Review R3d, A-3): `opId`, `from` and `to` are non-null only on `OP_TRANSITION`, and `turn` is non-null only on `FRAMES_SEALED`, `PLAN_COMPUTED` and `TURN_COMMITTED` (where it is required). Any other non-null value is `Corrupt` on append, reload and strict verification. Integers above 2^53 use decimal strings, and 32-byte values use `0x` lowercase hex. The writer always uses decimal strings for chain-derived u64 fields (receipt `position`, `blockNumber`, `logIndex` and SUBMITTED `nonce`, `gasLimit`). Readers also accept JSON numbers in those fields from earlier builds. The envelope `seq` and `turn` (when present), `submissionSeq`, `planOpIndex` and `poolOrdinal` stay JSON numbers. |
| Hash chain | `recordHash = SHA-256(canon(record without recordHash))`; `prevHash` of seq 0 is `SHA-256("market-journal/v1" , attemptId, deploymentRecordDigest)`; each later record's `prevHash` is the previous `recordHash`. Seq is gapless from 0. |
| Write-once | Write temp `txn-*` with `create_new`, `write_all`, `sync_all`, then `rename_no_replace` to `<seq>.rec`, then `sync_dir`. A second writer for the same seq fails the rename. Windows: `MoveFileExW` with `MOVEFILE_WRITE_THROUGH` and no directory fsync claim, as in `storage.rs:106-111` (VERIFIED). |
| fsync discipline | `append` returns only after the record file is published. No state-changing external action (sign-then-broadcast, funding, application) before its record returns. |
| Single writer | One owner lock per journal directory, like `owner.lock` (`coordinator.rs`, `try_lock`). |
| Versioning | `v` field; reader rejects unknown versions; a change of any field meaning is a new `market-journal/v2` and never reinterprets v1. Identity version `V1` is recorded per op and unknown typehashes are rejected. |
| Torn-write handling | Leftover `txn-*` files are ignored and deleted on open. If the highest-sequence `.rec` cannot be parsed as JSON or is canonical with a mismatched record hash, and all lower records verify, reload moves it to `quarantine/` and treats it as lost. The strict verifier rejects a torn tail. Invalid or noncanonical envelopes, chain gaps or breaks, model violations, and damaged non-tail records fail closed. |
| Rebuild safety | Every state except `SUBMITTED` evidence can be re-derived by `lookup`; the raw tx bytes in `SUBMITTED` are the only non-reconstructable data, which is why that record is write-ahead. |
| Fence marker (Review R3, R-3) | Before the first record that fences the attempt (an op `QUARANTINED`, or `ATTEMPT_CLOSED` with a reason other than `FINISHED`) the journal publishes the write-once file `attempt.fenced` (`{reasonCode, evidence}`, first fence wins). A torn tail can therefore drop a fencing record but not the fence: on reload a marker with no fencing record appends `ATTEMPT_CLOSED` with the marker's reason (`restoredFrom: "attempt.fenced"`); the strict verifier refuses such a journal before it is reloaded. Re-review N-1: a `FINISHED` close is not a fencing record. A marker next to a `FINISHED` close (and no op `QUARANTINED`) is refused by the strict verifier (`Corrupt`); reload cannot append to the closed journal, so the marker alone keeps the attempt `Fenced` (`Journal::is_fenced`). An open handle also sees a marker added on disk, and `finish` refuses a fenced attempt. Review R3d (A-2): a fenced open handle (a fencing record, a marker this handle published, or a marker found on disk) accepts only fencing records (an op `QUARANTINED`, or `ATTEMPT_CLOSED` with a reason other than `FINISHED`); every other record is refused (`Quarantined`) and nothing is written. This also holds after the handle published the marker but the fencing record failed to write; the fencing record may be retried. Reload does not reject records that precede the restored close: the marker carries no sequence number, so records written before the fence point cannot be told apart from forged records written after it, and the fixed writer never produces the latter. Reload and strict verification require the marker's `reasonCode` to be a nonempty string other than `FINISHED`. |
| Create versus reopen (R-1, N-4, F-C) | `Journal::create` refuses an attempt with records, a `turn/*.checkpoint` file, a file in `evidence/` or `quarantine/`, or an `attempt.fenced` marker (`AlreadyExists`). `Journal::open_existing` refuses a missing directory or one with no record (`Missing`). The orchestrator mirrors these rules through `create` and `resume`. `Journal::open_for_tests` and `Orchestrator::new_for_tests` retain create-or-reopen behavior for fixtures. Detecting total loss requires an external anchor. |
| First Turn (N-4, F-B, F-D) | `ATTEMPT_OPEN.firstTurn` is the canonical decimal string for a u32 value. The orchestrator writes `Config::first_turn`. A present value that differs from the parsed integer's decimal serialization is `Corrupt` (for example, `"+2"` or `"02"`). When present, it binds the first `FRAMES_SEALED` and `TURN_COMMITTED` (`FirstTurnMismatch`) on append, reload and strict verification. Reload with a different configured first Turn is `Corrupt`. At the journal level a legacy header without the field leaves the first Turn unspecified. The orchestrator refuses those headers. |
| Opening a Turn (F-B) | `FRAMES_SEALED` requires the last committed Turn + 1, or the declared first Turn when there are no commits. Every previous seal must have a commit. `PLAN_COMPUTED` requires that Turn's `FRAMES_SEALED`. These checks apply on append, reload and strict verification. |
| Commit rule (Review R3, R-4) | `TURN_COMMITTED` for Turn t requires `FRAMES_SEALED(t)` and `PLAN_COMPUTED(t)`, every journaled op of Turn t `CONFIRMED_SUCCESS` or `APPLIED`, and t = last committed Turn + 1 when any Turn is committed. Review R3d (A-1): its body also requires `checkpointSha256` as a string (`MissingField` otherwise); the file it names is checked by the publication rules, not at append. Enforced on append, on reload and by the independent verifier. |
| New operations (re-review N-2) | `PREPARED` requires `op.turn` to be an unsigned 32-bit JSON integer. An op of Turn t requires `FRAMES_SEALED(t)` and `PLAN_COMPUTED(t)` (`MissingTurnRecord`) and no `TURN_COMMITTED(t)` (`IllegalTransition`): a committed Turn never gains an operation. Enforced on append, on reload and by the independent verifier. |
| Publications (Review R3, R-9; R3d, A-1) | Reload of an open or fenced journal requires the checkpoint of every Turn with an `APPLIED` op. For an OPEN journal the reason is replay: a missing zero-op checkpoint stays recoverable by replaying the Turn, which republishes the identical file. A FENCED journal can never replay (CP3 correction review finding CP3C-1); it keeps the `APPLIED` scope only so that a fenced attempt with a lost zero-op checkpoint still reloads as `Fenced` (fail closed: never `Completed`, spendable backing 0) while the strict verifier reports `Corrupt`. The code comment in `open_mode` still cites replay for both cases; it was left unchanged so the reviewed source stays byte-identical. Reload of a journal closed by `FINISHED` (no fencing record) requires the checkpoint of every committed Turn: a closed attempt can never replay a Turn, so the exemption does not apply. `Orchestrator::resume` of such an attempt with a lost checkpoint therefore fails (`Corrupt`) instead of reporting `Completed`. The independent verifier, `finish` and a `FINISHED` append require the checkpoint of every committed Turn. |
| Finished close (F-A) | `ATTEMPT_CLOSED` with `reasonCode: "FINISHED"` requires an unfenced attempt, at least one `TURN_COMMITTED`, a commit for every sealed Turn, and every operation in `APPLIED` or `RELEASED`. Append, reload and strict verification enforce the record-based rules. Append also refuses a fence marker already on disk, and (Review R3d, A-1) refuses `FINISHED` while any committed Turn's checkpoint publication is missing or differs (`Corrupt`), so append, reload and the strict verifier agree on a `FINISHED` journal. The fence-marker recovery rule above governs reload when a marker is found beside an otherwise valid `FINISHED` close. |

Integrity-failure reason codes (all `QUARANTINED`): `RECEIPT_DIVERGENCE`, `SLOT_CONSUMED_BY_OTHER_PAYLOAD`, `UNJOURNALED_SUBMISSION`, `CHAIN_VIEW_MISMATCH`, `CHAIN_VIEW_INCONSISTENT`, `APPLICATION_CONFLICT`, `JOURNAL_CORRUPT`, `CONTRACT_REJECTED_NATIVE_VALID` (class D), `RETRY_EXHAUSTED`, `PLAN_DIGEST_MISMATCH`, `SHOCK_GATE_FAILED`.

## 9. Local crash recovery versus public-chain finality

This specification covers a disposable local EVM (single node, instant mining, `finalityRule = "LOCAL_INSTANT"`). A receipt with `status == 1` in the node's chain is `CONFIRMED_SUCCESS`. There is no reorg model. `evm_snapshot` / `evm_revert` are test-only and require the journal to be restored to the same checkpoint (custody design); a restarted non-persistent node is detected by `chainViewId` and recorded block hashes and ends in `QUARANTINED`.

For a public chain, no claim is made. The field `finality_ref` (null locally) is reserved. A public deployment needs its own addendum defining finality, `CONFIRMED_SUCCESS` only under finality, and loss-of-inclusion returning to `OUTCOME_UNKNOWN` (custody design, "Public-chain recovery"). Status: UNVERIFIED.

## 10. Recovery procedure and fault injection (UNEXECUTED requirements)

Common recovery start: acquire the lock; verify the chain; load Turn checkpoints; compare the highest `TURN_COMMITTED`; recompute the plan from the sealed `FRAMES_SEALED` inputs and require equal `planDigest`; for each op not terminal run `lookup`. Recovery never asks Agents for new decisions.

Checkpoint mechanism: mirror `Checkpoint` and the `checkpoint(key, attempt, point) -> bool` closure of `coordinator.rs:56-63,312-371` (VERIFIED): `market_checkpoint(attemptId, turn, opId, MarketCheckpoint) -> bool`; returning true aborts the process step as an interruption (simulated crash by dropping the orchestrator without cleanup).

| # | Boundary | `MarketCheckpoint` | State found | Recovery | Assertions |
| ---: | --- | --- | --- | --- | --- |
| 1 | Before reservation | `BeforeReserve` (op `PREPARED` durable, no funding) | `PREPARED` | Recompute plan; require digest; continue to `RESERVED`. Optionally `RELEASED` if aborting. | Chain `consumed == false`; funding calls 0; no tx; exactly one `PREPARED` per op; plan digest equal. |
| 2 | After reservation | `AfterReserve` | `RESERVED` | Reuse the reservation (`fund` idempotent by opId); verify not double-encumbered; proceed to sign and `SUBMITTED`. Or `RELEASED` on abort (no `SUBMITTED` record exists). | Encumbrance equals amount once; no tx; Rust cash unchanged; abort path frees exactly the reserved amount. |
| 3 | Before tx submission | `BeforeBroadcast` (`SUBMITTED` durable with raw tx, nothing sent) | `SUBMITTED`, tx absent from node | Enter `OUTCOME_UNKNOWN` (`RESTART`); lookup: `NotSeen`, nonce unadvanced; rebroadcast the **same raw bytes**. | Same tx hash after recovery; exactly one tx mined; `consumed == true` once; no `RELEASED` record. Variant `BeforeJournalSubmitted` (tx signed, record not written): assert no tx in node pool and nonce unchanged. |
| 4 | After submission, unknown outcome | `AfterBroadcast` (sent, receipt not read); fault variants `DropTx`, `RpcTimeout`, `NodeRestartNoPersist` | `SUBMITTED` / `OUTCOME_UNKNOWN` | Lookup. Mined success: `CONFIRMED_SUCCESS`. Pending: wait. Absent and nonce unadvanced: R4 resubmit. Node state lost: `QUARANTINED`. | At most one chain execution (count `OperationSettled` for opId = 1 or 0); never `RELEASED` while unknown; a forced duplicate submit reverts `OperationAlreadyConsumed` and is treated as consumed evidence. |
| 5 | After contract success | `AfterMined` (tx mined, journal still `SUBMITTED`) | `SUBMITTED`, chain `consumed == true` | Lookup, verify 5.2, journal `CONFIRMED_SUCCESS` with block hash and log index; continue with next op. No resubmission. | Receipt fields equal chain; settlement count for opId = 1; journal never writes a second `SUBMITTED`; amounts equal the native plan. |
| 6 | Before local ledger application | `BeforeApply` (all ops `CONFIRMED_SUCCESS`, no Turn checkpoint) | all `CONFIRMED_SUCCESS`, no checkpoint file | Recompute plan, recheck equality and reserves, publish the checkpoint once, journal `APPLIED`. | Checkpoint absent before, present once after; ledger digest equals native `step` output; fee charged once (see companion document); no new chain tx. |
| 7 | After application, before journal completion | `AfterApplyBeforeJournal` (checkpoint published, no `TURN_COMMITTED` or `APPLIED`) | checkpoint exists | Detect by checkpoint file; verify digest; append `TURN_COMMITTED` and `APPLIED` records; load state from the file. | Application count = 1; state digest equals file; no second checkpoint; `APPLIED` references the same `applicationId`; replaying the recovery twice appends no duplicates. |

Additional required injections (UNEXECUTED): `TornRecordTail` (temp file left, and a truncated published tail) asserting R3 safe-drop; `MidChainCorrupt` asserting fail-closed; `SecondWriter` asserting lock refusal; `ForgedLog` (slot consumed with a different payload) asserting quarantine; `ChainAheadOfJournal` for a multi-op Turn (op 1 confirmed, op 2 absent) asserting op 2 is submitted exactly once; `RevertNativeValid` asserting class D `QUARANTINED` and no native fallback; double recovery (run recovery twice at every boundary) asserting idempotence; every boundary repeated with 2 and 3 ops per Turn and with a START shock op.

Acceptance for the journal (all UNEXECUTED): at every boundary the final state is byte-identical to an uninterrupted run, one chain execution per opId, one application per Turn, no `RELEASED` for an op with any `SUBMITTED` record unless 5.3 holds, and the journal verifies end to end (hash chain and transitions) by an independent checker.

## 11. Open decisions for the owner

| # | Decision |
| --- | --- |
| J1 | Funding model (B1/B2): is `RESERVED` a real custody encumbrance (vault model) or a journal-only mark under the fixture Seat-account model with per-op top-up? |
| J2 | Per-record files (recommended, reuses `write_once`) versus one append-only JSONL with torn-tail truncation. |
| J3 | Retry budget (default 3) and whether class B resubmission needs operator confirmation. |
| J4 | Key exclusivity: is the orchestrator the sole holder of the executor key (required by 5.3)? |
| J5 | Optional D3 expected-reserve field (identity V2) to enforce the stale-state check on chain. |
| J6 | Mid-match recovery scope (O1): resume the open Turn only, versus Agent fast-forward. This spec recovers the Turn, not Agent processes. |
| J7 | Local only for U2 (C5), and the public addendum timing. |

## 12. Not claimed

No journal exists, no fault injection has run, and no recovery property is verified. Public finality, reorg handling and shared-key execution are UNVERIFIED. `EXECUTION_NOT_VERIFIED` stands.
