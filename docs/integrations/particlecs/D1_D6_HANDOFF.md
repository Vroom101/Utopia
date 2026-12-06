# Utopia ParticleCS D1/D6 handoff

**ABI_PENDING · UNCALIBRATED · EXECUTION_NOT_VERIFIED · RANKED_NOT_AUTHORIZED**

Authoritative ParticleCS observations below come from `9ac0ead6b5dd9561cca4e478af402488ff22cbe9`, confirmed locally and on GitHub. The published `feat/uniswap-game-integration` head is `c46be96382f00ad2e92c144de39d9c715bfa38ae`. The six core U2 Solidity blob IDs match the approved `da6b5df58d245bdf66402d5e47da7205d74fd9df` reference, which remains the test baseline. The [published team interface](https://github.com/Vroom101/Utopia/blob/c46be96382f00ad2e92c144de39d9c715bfa38ae/docs/integrations/uniswap/TEAM_INTEGRATION_INTERFACE.md), [evidence profile](https://github.com/Vroom101/Utopia/blob/c46be96382f00ad2e92c144de39d9c715bfa38ae/docs/integrations/uniswap/U3U4_SHARED_EVIDENCE_PROFILE.md), and [Person B handoff](https://github.com/Vroom101/Utopia/blob/c46be96382f00ad2e92c144de39d9c715bfa38ae/docs/integrations/uniswap/evidence/U3U4_QUAL/PERSON_B_ENGINE_AUTH_HANDOFF.md) were read. The published handoff distinguishes the F1 Match START authorization from per-operation EngineSwapAuthorizationV1. The seven drafts have since been supplied and read. See the [canonical reconciliation](D1_CANONICAL_RECONCILIATION.md) for exact nested types, candidate selectors and modified R1 decisions.

## D1 · Engine authorization

The [exact compiled ABI](authorization-abi.provisional.json) includes both adapters and the U2 Authority seam. The [committed adapter source](../../../contracts/particlecs/u2/src/GovernedU2MarketAdapter.sol#L178) implements buyRaw `0x90bf7ee4`, sellRaw `0xe209c36e`, buyPart `0x9579b8a8`, sellPart `0xfe175c0e`. Each accepts attemptId, binding digest, the nested tuple below, uint64 validUntilBlock and bytes engineSig. Authority `executeSwap` is `0xaca98d40`.

```text
PoolKey = (address currency0,address currency1,uint24 fee,int24 tickSpacing,address hooks)
OperationSwap = (PoolKey key,uint32 turn,uint8 seat,uint32 intentIndex,bytes32 logicalKey,bytes32 payloadCommitment,bool zeroForOne,int256 amountSpecified,uint256 minOut)
CustodianOp = (OperationSwap swap,uint256 expectedPrevQty,uint256 expectedPrevMgc,uint256 expectedAmountIn,uint256 expectedAmountOut,uint64 deadlineBlock,uint64 ordinal)
```

The U2 adapter has **no EIP-712 authorization types, domain or authorization typehash**. Its exact test-only preimage is:

```solidity
body = keccak256(abi.encode(
    "AgentCapitalGovernedU2OperationTestOnlyV1", block.chainid, address(this),
    attemptId, bindingDigest, account, op.swap.seat,
    keccak256(abi.encode(op)), validUntilBlock, uint8(direction)
));
digest = keccak256(abi.encodePacked("\x19Ethereum Signed Message:\n32", body));
```

Direction order is BuyRaw, SellRaw, BuyPart, SellPart, encoded 0–3. OpenZeppelin ECDSA recovery checks signature structure and low-s against immutable test signer `0x9965507d1a55bcc2695c58ba16fb37d819b0a4dc`. Both deadlines are inclusive. There is no authorization nonce, policy epoch, signer epoch or rotation function. The adapter computes canonical U2 `logicalKey` and `payloadCommitment`, marks `operationUsed[attemptId][logicalKey]` before calling Authority, and emits only after settlement. A child revert rolls back that mark. A fresh signature for an unused key is technically possible. Renewal policy and automatic renewal are absent.

U2 identity typehashes are distinct from Engine authorization. `AgentCapitalLogicalOperationV1(uint256 chainId,address hook,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,uint8 seat,uint32 intentIndex,uint8 opType)` hashes to `0xbfe71e575ea3e22738c1bfde551adfe65299d8ecf0fa97514895e42f6c366176` with swap opType 1. `AgentCapitalSwapPayloadV1(bytes32 logicalKey,bytes32 poolId,bool zeroForOne,int256 amountSpecified,uint256 minOut,address payer,address recipient)` hashes to `0x42e3511f97559c3df357b93029543c2c5c9af695f3c8fdaf3aec57899a9e86f3`. Both commitments hash ABI encoding of typehash followed by the listed values.

The separate independent fixture [EIP-712 source](../../../contracts/particlecs/src/GovernedMarketAdapter.sol#L19) defines `EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)` hash `0x8b73c3c69bb8fe3d512ecc4cf759cc79239f7b179b0ffacaa9a75d522b39400f`. Domain name `AgentCapitalGovernedMarketAdapter` hashes to `0x32f80b81896af102ae9528029d5585e76da9ee4444af73ac2bf5d8ff3450e603`, version `1` to `0xc89efdaa54c0f20c7adf612882df0950f5a951637e0307cdcb4c672f298b8bc6`. It uses runtime chain and adapter, no salt. Its exact type preimage is `MarketOperation(address account,bytes32 attemptId,bytes32 bindingDigest,uint8 seatId,bytes4 operation,bytes32 logicalOperationKey,uint256 amountIn,uint256 minimumOut,uint64 ordinal,uint64 deadlineBlock)` and hash `0x474b7ea763ea2e859b8b49785363ef4f2b3d371410962054de9e055a9504d5af`. Digest is keccak256 of 0x1901, domain hash and struct hash.

**Decisions to reconcile with Person A.** Use the full nested CustodianOp and existing U2 commitments. Scope economic replay to the settled attempt/logical key and keep the Bloxchain signer nonce independent. Use a dedicated recoverable Engine EOA and bind the active signer epoch to the typed message when implementing coverage for rotation. Decide whether a separate policy epoch has distinct semantics before adding it. Preserve domain separation across chain, verifier/adapter and deployments, inclusive validity rules, and low-s signature checks. A new signature for an unsettled key requires a fresh Engine decision after journal reconciliation. Same-key renewals after settlement must fail. Exact nested type strings, epoch widths, domain configuration and rotation authority await the canonical draft and approval.

**Association and committed live checkpoint.** Adapter association is owner-set and non-reassignable per attempt, with reverse Seat-to-Account readback. It checks admission, digest and adapter as swapOperator. Operator metadata is separately checked against official RBAC and same-transaction Account execution. All six assignments, owners, operators and guard configuration are in the [committed configuration manifest](../../../evidence/particlecs/remediation/agent-provisioning.json). The [committed sidecar](../../../evidence/particlecs/remediation/governed-u2-local.json) embeds all 27 admitted binding fields, exact Account/adapter/U2 events and block hashes. Chain 31337, attempt `0xd7ab6e3cae22a6858cac39fe9222b58435c2fb7e5c7f6c95be1792c88c137040`, digest `0x16d9eea076631ad57a34d6968c4b6b6990003c1a37a8099c515738daa19ddbf4`. The [admission receipt](../../../evidence/particlecs/remediation/remediation-deployment-receipts.json) is `0xa73f4ef0e3d5e574db575841ae30a65ef6d8c0de705403449b01e53916ad92fe`.

| Direction | Account op ID | Ordinal | In → out | Gas | Transaction |
|---|---:|---:|---|---:|---|
| Buy RAW | 3 | 1 | 100000 → 9 | 1274100 | `0x107ef0425bb2723eb825afb04d3b479a7c24a7b569f52f88f5acd29b6e6cf66d` |
| Sell RAW | 4 | 2 | 10 → 99925 | 1297168 | `0x67eaa9241fa07650ff76523f8562fac420c0e5a359f46281ba1916e3be06b394` |
| Buy PART | 5 | 3 | 100000 → 3 | 1277033 | `0x4c0847c74108da2b292d8650912a8e6c0685b49d04f6f8e511664c454725dd8f` |
| Sell PART | 6 | 4 | 5 → 143710 | 1297102 | `0x7ae62b71a66c10d11db0282b6649c652b1363b7b3280e304c29d45ab20a84a65` |

## D6 · Account terminal outcome and durable preparation

Official `@bloxchain/contracts` 2.0.0 paths are `account/BasicAccount.sol`, `core/execution/GuardController.sol:252`, `core/base/BaseStateMachine.sol:552` and `core/lib/EngineBlox.sol:599,633,2255`. SDK is 2.0.2. Guard handler `requestAndApproveExecution` is `0xde0df793`, preparation helpers `createMetaTxParams` `0x0363acb9`, `generateUnsignedMetaTransactionForNew` `0x5d79d8e3`, signer nonce reader `0xe8505e81`.

On successful outer execution of this handler, the per-Account signer nonce increments before target execution. The official Account allocates a ledger ID and catches target reverts. A target revert therefore yields outer status 1, inner `FAILED=6` and a consumed Account nonce. The adapter and downstream U2 writes revert atomically. The committed sidecar demonstrates this terminal failure shape for wrong Seat `0x2c6ee68d` and wrong signer `0x875a5be9` with ordinal and balances unchanged. Those two committed failures occur before underlying settlement and do not independently prove the deeper rollback path.

Decode events only at the configured Account address. `TransactionEvent(uint256,bytes4,uint8,address,address,bytes32,bytes32)` topic0 `0x9c24f54c84c9dc02f5a31e02e7efab3638e2c2364bed59035fee5a11e8a7f88b` indexes txId, functionHash and requester. Data carries terminal status, target, operationType and resultHash. `TxExecutionResult(uint256,bytes)` topic0 `0xb84116352d80c5b66430049c0300838632f24d3dc69d1a09beddb869cc64cbca` indexes txId and carries return/revert bytes. Correlate by emitter and txId, ignoring the nonterminal PENDING event. For settlement require outer success, exactly one matching `COMPLETED=5`, and matching adapter, Custodian and Hook events in the same canonical block and receipt. [Verifier implementation](../../../integrations/particlecs/src/u2-receipt.ts) matches the Account call, broadcaster, target, selector, operation type, exact economic identity and settlement amounts.

Official resultHash is zero for empty result bytes and keccak256 of the bytes otherwise. Validate that hash in the Rust decoder when using the return or revert data. Nonce readback requires the caller to hold an Account role, so use an authorized read context such as the operator.

| Observable result | Rust journal handling |
|---|---|
| No confirmed receipt, inconsistent provenance, or outer success with missing/mismatched terminal/settlement events | Unknown or inconsistent outcome. Reconcile by signed outer hash and economic key. Apply nothing and avoid blind retry. |
| Outer revert | Transaction failed, including rollback of any Account meta-nonce write. The outer EOA nonce can still advance. |
| Outer success with matching inner FAILED | Record failed attempt and revert data. Account nonce spent. No economic application or authorization consumption. Reconcile before requesting fresh authorization. |
| Outer success with matching COMPLETED and canonical U2 settlement | Record terminal settlement evidence and apply once under the existing Rust journal key. |

The published interface G6 requires a governed Rust port variant because the existing direct port assumes the U2 operator broadcasts to Authority. G7 keeps unknown-outcome lookup on the consumed logical key and shared ordinal. Under G8, an attributed contract or governance failure of a native-valid plan is quarantined, without converting it into a native economic rejection or falling back. The published evidence profile's C verification currently assumes the operator is the outer signer and recognizes only U2 emitters. The governed profile must identify the broadcaster, signed Account operator, Account and adapter separately, extend its approved emitter set, and independently capture the same receipt. The SDK sidecar is producer evidence.

**Prepare before broadcast.** Obtain and retain the signed Engine authorization and exact adapter calldata. Read the Account signer nonce and construct its meta parameters for chain, Account, handler, action and deadline. Generate the unsigned meta transaction over the exact target/selector/params, sign with the Account operator, and ABI encode the signed `requestAndApproveExecution` call. Signed Account txId is **0** for creation. The official ledger ID is assigned at execution, so persist the prebroadcast signed meta digest, Account, signer nonce and U2 attempt/key as correlation data, then learn the Account ledger ID from the receipt. Separately reserve the actual broadcaster EOA nonce, prepare the full outer EVM envelope (chain, to, data, value, gas and fees), sign with the broadcaster, compute keccak256 of the signed serialized bytes, and durably persist the exact bytes and hash in the Rust journal before using `eth_sendRawTransaction`. The current unlocked-Anvil SDK submit call bundles outer broadcast and hash acquisition. It leaves this preparation seam for Person A's governed port. No second journal or automatic authorization renewal is required.

The [published U2 journal specification](https://github.com/Vroom101/Utopia/blob/c46be96382f00ad2e92c144de39d9c715bfa38ae/docs/integrations/uniswap/U2_SETTLEMENT_JOURNAL_SPEC.md) already defines `SUBMITTED` as signed bytes, hash, signer, nonce and gas fields durably journaled before broadcast. Team interface G7 places the Bloxchain ID in `SUBMITTED`. That cannot be the actual ledger ID for this handler, since concurrent Account operations may allocate IDs and the new-operation signature binds txId = 0. Propose the signed meta digest as an additional prebroadcast identity and attach the actual ledger ID during receipt reconciliation. After a restart with no terminal verdict, use the existing `OUTCOME_UNKNOWN` path.

## Six-Agent local qualification

The [fresh six-Agent sidecar](../../../evidence/particlecs/sprint-six/governed-u2-local.json) verifies four swaps per Account, including the 20 new operations for Agents 2–6. The ordinals are contiguous from 1 to 24. Each row has actual gas, Account outcome, adapter event, Custodian and Hook events, direction and reserves. Final ERC-6909 backing and protected supplies reconcile. The [fresh configuration](../../../evidence/particlecs/sprint-six/agent-provisioning.json) records the six Account-to-Seat associations. This run used the provisional test signer and does not qualify the canonical ABI or the complete governed Match.

### Live D6 rollback reproduction

A separate Anvil run submitted a valid Account and Engine authorization with an intentionally incorrect expected output. This reached the Custodian amount check after the router swap. Transaction `0x25c4ed682f861f28e8271afab6ed1dff59b45061988329371090c983757f27b3` had outer success, Account ID 9, status `FAILED=6`, and Custodian `AmountMismatch()` selector `0x55e97b0d`. Gas was 1,302,111. The Account operator nonce advanced from 6 to 7. The adapter replay key and hook consumed flag stayed false, the shared ordinal stayed 24, and reserves, backing, custody balances and supplies matched before and after. No adapter, hook or Custodian log survived.

The [targeted denial records](../../../evidence/particlecs/sprint-six/targeted-denials.json) include that failure, duplicate logical key, modified expected output after signing, wrong attempt and digest, wrong ordinal, expired deadline, false direction, ungoverned direct Authority call, unassociated EOA caller, fenced attempt and wrong signer. A separate cross-Seat attempt also failed. Duplicate replay retained the already-consumed flags. Both reverted direct calls left the Bloxchain operator nonce untouched. The fixture was fenced only after all other checks.

An additional [genuine unassociated BasicAccount probe](../../../evidence/particlecs/sprint-six/unassociated-account-probe.json) used a separate restore of the pre-refusal Anvil snapshot. The official clone had a verified selector grant and a valid Engine signature for its own address. It had no Seat association. Its outer transaction `0x90f0281e8958ef2264d021b3b6ef031d04b4acc719973c2e1ae2afd8cada011d` succeeded and the Account terminal outcome was `FAILED=6` with `BadAssociation()`, consuming the probe signer nonce 0 → 1. Gas was 1,034,716. Ordinal 24, consumed flags, reserves, backing and protected balances were unchanged.
