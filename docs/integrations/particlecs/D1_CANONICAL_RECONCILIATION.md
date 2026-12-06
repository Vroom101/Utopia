# D1 canonical authorization reconciliation

**ABI_PENDING · UNCALIBRATED · EXECUTION_NOT_VERIFIED · RANKED_NOT_AUTHORIZED**

## Inputs and precedence

Read all seven supplied files: `ENGINE_AUTHORIZATION_CANONICAL_INTERFACE.md`, `TEAM_INTEGRATION_INTERFACE.v2.md`, `R1_JOURNAL_DESIGN_PROPOSAL.md`, `ENGINE_AUTHORIZATION_INTEGRATION_SPEC.md`, `U4_START_GATE_SPEC.md`, `U3U4_SHARED_EVIDENCE_PROFILE.md`, and `TEAM_INTEGRATION_INTERFACE.md`. The canonical draft governs typed authorization where it supersedes older proposals. Team v2 governs START and execution lifecycle. Modified R1 governs the proposed persistence boundary. Labels and decisions in the supplied files describe their own proposal or checkpoint and do not authorize implementation in this sprint.

Actual ParticleCS baseline `9ac0ead6b5dd9561cca4e478af402488ff22cbe9`. Qualified U1–U4 checkpoint `c46be96382f00ad2e92c144de39d9c715bfa38ae`. The approved U2 contract baseline remains `da6b5df58d245bdf66402d5e47da7205d74fd9df`. [Existing source, selectors, and D6 receipt details](D1_D6_HANDOFF.md).

## Exact proposed encoding

```text
PoolKey(address currency0,address currency1,uint24 fee,int24 tickSpacing,address hooks)
OperationSwap(PoolKey key,uint32 turn,uint8 seat,uint32 intentIndex,bytes32 logicalKey,bytes32 payloadCommitment,bool zeroForOne,int256 amountSpecified,uint256 minOut)
CustodianOp(OperationSwap swap,uint256 expectedPrevQty,uint256 expectedPrevMgc,uint256 expectedAmountIn,uint256 expectedAmountOut,uint64 deadlineBlock,uint64 ordinal)
EngineSwapAuthorizationV1(bytes32 attemptId,bytes32 bindingDigest,address governedAccount,uint8 seat,uint64 signerEpoch,CustodianOp op)
```

These orders and widths match the qualified U2 PoolKey, Router OperationSwap and SettlementCustodian CustodianOp and the [committed ABI](authorization-abi.provisional.json). Solidity aliases Currency and IHooks encode as address. The outer Account and signer epoch belong to authorization, while payer and recipient remain the admitted router Seat. Authority and hook are bound through the admitted ExecutionBindingV2 and the adapter's pinned authority. Recompute the existing logical key and payload commitment exactly as U2 does.

| Type | Full preimage order, using the definitions above verbatim | Computed keccak256 |
|---|---|---|
| PoolKey | PoolKey | `0x90172dcd3ace21b906ae6acfb8cc73a023df1317b7cda09eeda9489ed5604ae5` |
| OperationSwap | OperationSwap + PoolKey | `0x21319b2d94f747e543a7db4d8fbcab69dc528bd2dcac9d2b029a8ea41785c3fb` |
| CustodianOp | CustodianOp + OperationSwap + PoolKey | `0x9d6ab3cdc372771b6d4954c98798dc71aa9c4b1254a0cb1d6128477631c28628` |
| EngineSwapAuthorizationV1 | EngineSwapAuthorizationV1 + CustodianOp + OperationSwap + PoolKey | `0xa943768d27b9148cf1f1c1dc1db0ee345c40f81d87df5042287d04a267207e9a` |

Concatenate the definition strings with no intervening whitespace. Hash each struct with `keccak256(abi.encode(typeHash, fields...))` and replace nested fields by their struct hashes. Domain type is `EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)`. Name is `UtopiaEngineAuthorization`, version `1`, chainId is execution chain, and verifyingContract is the adapter. No salt. Domain separator ABI-encodes domain typehash, hashed name, hashed version, chain ID and address. Final digest is `keccak256(0x1901 || domainSeparator || engineSwapAuthorizationStructHash)`.

## Source delta and proposed ABI

| Area | Committed U2 fixture | Canonical candidate |
|---|---|---|
| Signature | EIP-191 over full ABI op hash, attempt, binding, Account, seat, separate validUntilBlock and direction. Immutable EOA, OpenZeppelin low-s recovery. | Replace with one nested EIP-712 signature and current signer check. Derive governedAccount from msg.sender and outer seat from op.swap.seat. Require the corresponding typed method's pool and direction. Use op.deadlineBlock as the single inclusive deadline. Keep low-s and reject malformed signatures. |
| Settlement | Typed allowlist, admitted adapter, binding, hook, Account/Seat, exact input, recomputed U2 identities. | Keep all checks and byte-identical forwarding. Explicitly reject int256 minimum before negating. No trusted caller-supplied digest. |
| Replay | `operationUsed[attemptId][logicalKey]` is set before the authority call and rolls back on revert. | Preserve attempt scope and reject a previously settled key. Use nonReentrant protection around check → direct authority call → set settledKey after success. The draft's single-key notation needs agreement on the actual storage/getter shape. U2 hook consumed and Custodian ordinal remain independent. No sequential economic nonce. |
| Signer | Immutable Engine test EOA. No rotation, revocation or epoch. | Dedicated EOA, immutable governance authority, epoch starts at 1, rotate to monotonically increasing epoch, revoke explicitly, and publish epoch signer/activation/revocation and events. Accept exactly current, non-revoked epoch and matching recovered active signer. Older unrevoked epochs are ineligible. |
| Account association | Owner sets unreassignable attempt/Account and reverse Seat mapping. Operator is configured metadata and verified separately against Bloxchain receipts. | Keep both mappings and anchor chain, authority, attempt, digest, Agent identity, Account, Seat index and custody address in the governed profile. The governance address is an owner decision. The current local owner is fixture configuration and is not an approved signer-governance address. |

Candidate external signatures, `functionName(bytes32 attemptId,bytes32 bindingDigest,uint64 signerEpoch,CustodianOp op,bytes engineSignature)`. In the ABI, expand CustodianOp to `(((address,address,uint24,int24,address),uint32,uint8,uint32,bytes32,bytes32,bool,int256,uint256),uint256,uint256,uint256,uint256,uint64,uint64)`. Selectors below were computed from the expanded canonical Solidity signatures.

| Method | Existing selector | Candidate selector |
|---|---|---|
| buyRaw | `0x90bf7ee4` | `0x749d5dce` |
| sellRaw | `0xe209c36e` | `0x7fd54083` |
| buyPart | `0x9579b8a8` | `0x79afa135` |
| sellPart | `0xfe175c0e` | `0x80348b79` |

Replacing validUntilBlock with signerEpoch at the existing argument position would retain all four selectors despite changing the meaning. Placing epoch first provides an explicit migration boundary. This layout is a recommendation for joint approval, not a draft requirement. The Authority selector remains `0xaca98d40`.

For each changed selector and new admitted adapter, register the candidate signature and operation type in GuardController, permit only that adapter target, and grant `SIGN_META_REQUEST_AND_APPROVE` to the Agent market operator and `EXECUTE_META_REQUEST_AND_APPROVE` to its authorized broadcaster. Retire obsolete market grants when migrating an Account. Keep the official `requestAndApproveExecution` selector `0xde0df793` and matching handler rights. Neither admin functions nor generic execution gain market permissions. Treasury permissions remain separate. TypeScript needs typed-data hashing/signing, epoch readback, candidate call encoding, permission registration/readback and receipt decoding updates. No official Account code needs changing.

## D6, evidence, and R1

The live failed inner call produced outer success, Account `FAILED=6`, and nonce 6→7. Adapter and hook keys remained false, the shared ordinal stayed 24, and reserve/custody/backing state matched. Account `TransactionEvent` indexes ledger ID, selector and requester. Pair it with `TxExecutionResult` by Account emitter and ledger ID and verify resultHash (zero for empty bytes, otherwise keccak256). Only `COMPLETED=5` plus matching adapter, Custodian and Hook evidence in the same canonical receipt permits economic application. The [D6 packet](D1_D6_HANDOFF.md#d6--account-terminal-outcome-and-durable-preparation) includes topic hashes and the official selector. Failed or unknown outcomes require journal reconciliation.

1. Preserve team v2 START ordering. Durably seal START, settle and reconcile its system shock if scheduled, then gather Agent observations and seal the plan. Shocks use the separate system operator and share the U2 ordinal. Do not duplicate the gate.
2. In modified R1, `RESERVED.authorizationRef` is a versioned `ENGINE_SWAP_REQUEST_V1` object. The request digest commits the exact nested swap, attempt, digest, Account, Seat, expected pre-reserves, expected amounts and ordinal. It excludes deadline and epoch. Use R1 §2.1's exact type string; do not substitute canonical draft R1-a, which included epoch and fewer fields. No authorization signature is produced at reserve time.
3. On durable reservation, check pre-state, shocks, next ordinal, preflight and chain view, then choose deadline and active epoch. Sign the complete Engine typed message. Encode the adapter call and prepare the official Account new-operation meta transaction: chain, Account, handler, role action, signer nonce, deadline, target, selector, and calldata. Signed new-operation txId is zero. Get the signed meta digest and operator signature; encode the complete Account request.
4. Reserve broadcaster EOA nonce and sign the full outer transaction. Keccak of those serialized bytes is the deterministic outer hash. Durably write signed Engine material, renewal link, Account/meta correlation and the exact raw bytes/hash together in `SUBMITTED`, with matching request digest and deadline. Broadcast only after the record is durable. Determine the official Account ledger ID from the actual Account event during reconciliation. The published v1 shorthand about a prebroadcast ledger ID cannot apply to this handler.
5. Direct mode keeps the null `authorizationRef` and no authorization object. An unresolved operation retains its journal state and fences progression. No blind resubmission or renewal. Retry policy belongs to the sole Rust journal. A byte-identical rebroadcast after explicit reconciliation keeps its original authorization.

Keep the frozen Match profile unchanged. Add the separate `utopia-governance-evidence/v1` anchor for adapter/code hash, initial signer/epoch, frozen Account-to-Seat/Agent mapping and narrow permission/role policy. Capture the live signer/epoch, authorized operation and digest,Account operator, broadcaster, Account ledger ID, adapter/Account/U2 logs and ordinal with canonical provenance. Independently validate with the governed verifier against the approved expectation and bind the completed sidecar digest to report and publication manifest. The sprint sidecars are producer evidence. Same-block rotation or revocation needs transaction/event ordering in verification, not just a block-number current-state check.

## Renewal decisions and vector preparation

Renewal may change only deadlineBlock and signerEpoch. Require the identical modified R1 request digest, no consumed key, intact ordinal and pre-state, active deployment/reservation, same chain view, reconciled receipts/nonces and nothing pending. Prove the old authorization cannot execute and preserve the previous authorization digest via `renewalOf`. Canonical and modified R1 list expired deadline or explicit revocation as proof. R1 recovery also refers to obsolete epoch as renewable even though the current-epoch check makes it invalid without explicit revocation. Obtain agreement about whether rotation alone qualifies under the stricter renewal rule. Also clarify terminal inner-failure classification in R1's proof list, since outer status 1 can have inner FAILED and a spent Account nonce. Do not silently route a native-valid governance failure into class B retry. Disallow a new signature across the pre-persistence crash window unless issuance and the prior authorization's disposition can be reconciled under the approved signer-custody policy.

[Observed EIP-191 vectors](../../../evidence/particlecs/sprint-six/provisional-eip191-vectors.json) were extracted from actual signed calls in the retained local snapshot. The operation hash, actual Engine message body, final digest and recovered fixture signer were independently recalculated in TypeScript for each of the four legacy directions. They correspond to the separate denial fixture, not to the similarly shaped transaction hashes in the first six-Agent sidecar.

For the common canonical corpus, agree on four exact inputs (one RAW buy/sell and PART buy/sell), chain ID, candidate adapter, fixed test EOA, epoch, expected pool/reserves, ordinal and inclusive deadline. Record each typehash above, domain separator, all four nested hashes per case, final digest, 65-byte signature and recovered signer. Include field-by-field mutations through all levels (negative signed input and tickSpacing widths included), wrong chain, adapter, Account, Seat and stale/revoked epoch, high-s and malformed signatures, expiry boundary, same-key renewal, duplicate and forced downstream revert. A same-business-request renewal must preserve the R1 request digest while changing its EIP-712 authorization digest. Only typehashes and observed legacy vectors have been calculated so far. Per draft §7, generate the common signed canonical vectors after ABI approval, then require independent Solidity, TypeScript and Rust agreement. Person B owns the first two and Person A owns Rust.

## Decisions and implementation order

Confirm the ABI layout and settled-key getter, real governance address and role separation, event/readback widths and history semantics, signer custody and unresolved-operation rotation/renewal policy, modified R1 correlation and terminal failure rules, and common fixture/vector inputs. Keep system shocks outside discretionary adapter authorization. After joint approval, implement and test typed hashing, post-success guarded consumption and evented lifecycle in ParticleCS, then migrate exact selector/role grants and create the governed sidecar. Person A integrates the Rust port/journal and independently reproduces the vectors before cross-language and governed Match qualification. No canonical implementation was started here.
