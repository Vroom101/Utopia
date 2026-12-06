# ParticleCS checkpoint review and Person A comparison

**PASS_WITH_FINDINGS · CHECKPOINT_READY · AUTHORIZATION_ABI_PROVISIONAL**

## Remediation disposition

| Original finding | Correction and executed regression | Residual disposition |
| --- | --- | --- |
| PCS-R1 (HIGH) | `provision-u2-agents.ts` reports configuration only. The live pre-trade manifest recorded six configured Accounts and zero completed directions for each. Execution qualification now comes from the separate receipt verifier. | Resolved. No residual checkpoint severity. The earlier manifest is retained locally for history and excluded from the checkpoint because it contains unsupported pass labels. |
| PCS-R2 (HIGH) | `u2-receipt.ts` and `verify-u2.ts` verify live admission, canonical block, outer sender and Account, decoded Bloxchain calldata, completed inner outcome, and unique matching adapter, Custodian, and Hook events. All four fresh real receipts passed, and the TypeScript regressions refused substituted attribution, missing/duplicate events, and inner failure under outer success. | Resolved for the local fixture. Independent verification and the canonical shared evidence profile remain pending. |
| PCS-R6 (MEDIUM, found during remediation) | Qualification previously tried to associate Accounts again after successful provisioning, causing a revert. `qualify-u2.ts` now reuses only a binding whose operator, custody Seat, and reverse Account mapping agree. A fresh run reused both seeded associations and settled four swaps. | Resolved. Four-swap qualification still expects a fresh market attempt. |

PCS-R3 remains a documented trusted-owner assumption. PCS-R4 remains a production interface decision. PCS-R5 remains a portability and reporting limitation, with corrected deployment gas. These findings do not block preservation of the tested local fixture. Code changes are in the ParticleCS TypeScript scripts and tests; Solidity and the approved U2 checkout are unchanged.

## Original findings

| ID | Severity / classification | Invariant, observation, and disposition |
| --- | --- | --- |
| PCS-R1 | HIGH / confirmed evidence defect | [Provisioner](../../../integrations/particlecs/src/provision-u2-agents.ts#L123) must derive execution qualification from the current attempt's receipts. It sets four completions and a negative-case pass label solely from index 0. A configuration-only run reaches this assignment with zero market operations. Confirmed by control-flow inspection, without reproducing against a fresh chain. Blocks staging. Derive qualification from separately checked Account and U2 receipts keyed by chain, attempt, binding and Account. |
| PCS-R2 | HIGH / confirmed attribution defect | [Receipt checker](../../../integrations/particlecs/src/verify-u2.ts#L73) must verify the claimed Account, operator, broadcaster, adapter and selector alongside settlement. It checks custodian/hook logs, amounts, identity, ordinal, Seat and block hash, while leaving those governance claims unchecked. The producer reads Account outcomes in [qualify-u2.ts](../../../integrations/particlecs/src/qualify-u2.ts#L182); the separate checker does not authenticate them again or require the adapter event. Confirmed by source inspection, without a tampered-receipt test. Blocks staging of the claimed governance proof. Require unique matching events from the configured Account, adapter and U2 emitters, verify outer from/to and calldata, and link event log indices and retry outcomes. |
| PCS-R3 | MEDIUM / confirmed boundary limitation | [Association](../../../contracts/particlecs/u2/src/GovernedU2MarketAdapter.sol#L81) trusts its owner to supply the Account and operator. It validates neither official clone lineage nor operator membership. The fixture provisioner checks clone lineage and expected membership, but mere membership does not establish exclusivity and the operator emitted by the adapter is configured metadata. Source finding, no bypass was run. The current fixture can establish the intended mapping given trusted configuration. Production requires an agreed authenticated admission process and operation-level operator attribution. |
| PCS-R4 | MEDIUM / pending interface | [U2 signer](../../../contracts/particlecs/u2/src/GovernedU2MarketAdapter.sol#L244) uses immutable local EIP-191 authorization. The approved production direction requires nested EIP-712 and governance-controlled signer rotation. Source confirmed. Compatible with a labeled fixture only. |
| PCS-R5 | LOW / confirmed reporting and portability defects | The [deployment report](PARTICLECS_DEPLOYMENT.md#L7) previously misstated gas. Correct receipt figures are 4,751,861 and 2,567,387. The [Foundry profile](../../../contracts/particlecs/foundry.toml#L47) hardcodes a Windows reference path, and the handoff needs the admission/deployment inputs from the same run. The retained treasury failure labels are partly literal strings in [demo-treasury.ts](../../../integrations/particlecs/src/demo-treasury.ts#L182); receipts establish reverted status, while these strings alone cannot establish the exact revert reason. Does not independently block a provisional checkpoint. |

## Exact authorization comparison for Person A

Source is inline in [independent fixture adapter](../../../contracts/particlecs/src/GovernedMarketAdapter.sol#L19) and [governed U2 adapter](../../../contracts/particlecs/u2/src/GovernedU2MarketAdapter.sol#L178). [Compiled ABI export](authorization-abi.provisional.json) contains both full adapter ABIs and the qualified Authority admission and swap functions. The export contains ABI only.

**Independent fixture EIP-712.** Domain type `EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)`. Name `AgentCapitalGovernedMarketAdapter`, version `1`, runtime chain ID and adapter address, salt `NOT_IMPLEMENTED`. Exact primary type, with no nested types:

```text
MarketOperation(address account,bytes32 attemptId,bytes32 bindingDigest,uint8 seatId,bytes4 operation,bytes32 logicalOperationKey,uint256 amountIn,uint256 minimumOut,uint64 ordinal,uint64 deadlineBlock)
```

Domain and struct hashes are the keccak256 of abi.encode(typeHash, fields), using hashed name and version in the domain. Digest is keccak256 of 0x1901 followed by the two hashes. Recovery checks 65 bytes, low-s and v of 27 or 28 against an immutable Engine EOA. The fixture consumes attempt/logical key and increments its fixture ordinal before market execution. Its ordinal belongs only to the independent fixture. Independent authorization nonce, policy epoch and signer rotation are each `NOT_IMPLEMENTED`.

**Actual U2 EIP-191 fixture.** EIP-712 primary type, nested types, domain name/version/salt, EIP-712 struct hash, independent sequential nonce, policy epoch and signer rotation are each `NOT_IMPLEMENTED`. The actual 32-byte message and digest are:

```solidity
body = keccak256(abi.encode(
    "AgentCapitalGovernedU2OperationTestOnlyV1", block.chainid,
    address(this), attemptId, bindingDigest, account, op.swap.seat,
    keccak256(abi.encode(op)), validUntilBlock, uint8(direction)
));
digest = keccak256(abi.encodePacked("\x19Ethereum Signed Message:\n32", body));
```

OpenZeppelin ECDSA recovers the immutable test EOA (fixture actor 5). The whole operation, both inclusive bounds, adapter, chain, attempt, digest, Account, Seat and direction are bound. Match and scenario are transitively bound through the admitted digest and the reconstructed U2 logical key. Direction numbers are BuyRaw 0, SellRaw 1, BuyPart 2, SellPart 3. The adapter stores `operationUsed[attemptId][logicalKey]` before the external call. A downstream revert rolls this write back along with all U2 settlement changes, even when BasicAccount catches the failure and the outer receipt succeeds. The adapter owns no separate U2 ordinal. Custodian and Hook retain their own U2 checks. Failed-settlement rollback is a source conclusion and lacks targeted live coverage. Recovery must reconcile the original receipt and canonical chain state by attempt/key before retry, with the existing Rust journal as sole recovery owner.

**Qualified ABI.** `executeSwap` selector `0xaca98d40`. Exact canonical input layout:

```text
executeSwap(bytes32,bytes32,(((address,address,uint24,int24,address),uint32,uint8,uint32,bytes32,bytes32,bool,int256,uint256),uint256,uint256,uint256,uint256,uint64,uint64))
```

PoolKey order is currency0, currency1, fee, tickSpacing, hooks. OperationSwap order is key, turn, seat, intentIndex, logicalKey, payloadCommitment, zeroForOne, amountSpecified, minOut. CustodianOp order is swap, expectedPrevQty, expectedPrevMgc, expectedAmountIn, expectedAmountOut, deadlineBlock, ordinal. The adapter methods append uint64 validUntilBlock and bytes engineSig after those input arguments. Selectors are buyRaw `0x90bf7ee4`, sellRaw `0xe209c36e`, buyPart `0x9579b8a8`, sellPart `0xfe175c0e`. Exact input and fixed pool/direction checks are enforced. The Router/Custodian supply the keyless Seat recipient and handle backing. The adapter exposes no shock or generic forwarding entrypoint.

**Admission and association.** The archived Foundry admission transaction `0x5cab06774550842354dbb4d800752becac6b6eab57a63c2d0cd8b4fba46787e0` shows status 1. All 27 decoded binding fields match the deployment manifest, including attempt 0, chain 31337, swap operator, asset identities, routes, genesis and Seat commitments. Custodian ordinal begins at zero in source and first retained settlement is ordinal 1. The adapter fixes authority immutably, keys associations by attempt/Account, checks the admitted digest, and maps Seat index to Account and router custody address. Chain is provided by the execution domain and Authority. The association does not store digest per row or bind a canonical `agentId`. It has no reassignment entrypoint. U2 Authority owner can rotate swap and shock operators without recomputing the original binding digest (qualified reference source: `contracts/uniswap-v4/src/DeploymentAuthority.sol:463`). This administrator can replace the governance route and must remain trusted. Account owners also retain role and target configuration authority.

**Agreement needed.** The two named shared documents and complete canonical draft were unavailable in the supplied workspace and attachment inventory. Person A should provide their canonical revisions and precise nested types, domain, validity fields and selector, confirm how a frozen association binds canonical Agent identity, and specify rotation/stale authorization semantics and privileged Authority policy. Approved direction as supplied is nested EIP-712, dedicated Engine EOA, governance rotation, attempt-scoped settled key, no second sequential nonce, and separate shock authorization. The current U2 fixture agrees on key scope and shock separation. The signature format and rotation differ. Do not infer canonical definitions from the ABI export.

**Governed evidence extension.** Capture outer broadcaster and Account, signed requester/meta-operation ID, authorized target and selector, adapter address and matched event, and canonical U2 event log indices with attempt/binding/key/payload/ordinal and block hash. Distinguish Account inner failure, settlement rejection and unknown submission. The future TRUSTED_LOCAL_RPC verifier needs to validate the broadcaster separately from the signed operator and use the configured emitters instead of equating the broadcaster with the economic signer or U2 operator. Keep native economic fees separate, preserve START ordering and the shared shock/swap ordinal, and apply economic results exactly once using the existing Rust journal. Exact shared-profile and verifier comparisons await the canonical documents/source.

**Bloxchain.** Installed contracts 2.0.0, SDK 2.0.2, viem 2.58.10. See published package source paths `factory/BasicFactory.sol`, `account/BasicAccount.sol:48`, `core/pattern/Account.sol:81`, `core/access/RuntimeRBAC.sol`, `core/execution/GuardController.sol` and `core/lib/EngineBlox.sol:1881`. The Account ABI lacks ERC-1271 and Account fallback returns NotSupported. Prior local probe reported the same result. Supported authorization is Bloxchain EIP-712 meta-transaction validation with account, role, action, target and handler checks. It does not implement a generic contract-wallet signature check.

## Retained evidence and coverage

The stopped historical Anvil cannot be queried independently. The retained producer sidecar records four same-receipt U2 settlements (100000→9, 10→99925, 100000→3, 5→143710), Account outcomes, block hashes and exact quantities, with matching reserve/claim totals. These are producer-generated records. Historical root Account and U2 manifest record factory clone, owner, operator and target configuration. Six Accounts were configured, while only Agent 1 has retained actual U2 executions. The earlier independent suite records 24 operations across six Accounts. Treasury records support the main T01–T12 lifecycle and distinct reviewer/requester roles with exact 25000→23750 and 0→1250 balances. Public elapsed time remains unqualified.

| Coverage result | Cases |
| --- | --- |
| PASS_EXECUTED (retained historical records) | 2 Wrong Seat, 5 Wrong Engine signer. Official Account inner FAILED and unchanged protected state. |
| NOT_RUN | 1 Unauthorized Account, 3 Wrong attempt, 4 Wrong digest, 6 Missing authorization, 7 Modified payload, 8 Duplicate, 9 Wrong ordinal, 10 Expired deadline, 11 Unauthorized direction, 13 Direct Authority, 14 Custodian access, 15 Fenced, 16 Completed, 17 Failed underlying settlement. |
| PARTIAL | 12 Unauthorized recipient. No caller-controlled recipient in the ABI, with no targeted execution test. |
| NOT_IMPLEMENTED | 18 Engine signer rotation and stale authorization. |

Suggested checkpoint commit message: `feat(particlecs): preserve governed U2 fixture with verified receipt attribution`.
