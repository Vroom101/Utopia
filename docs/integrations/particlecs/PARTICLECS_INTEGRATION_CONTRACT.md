# ParticleCS / U2 integration contract

## Qualified source and dependency access

Approved implementation baseline: `da6b5df58d245bdf66402d5e47da7205d74fd9df` on `origin/feat/uniswap-v4-engine`. It is an ancestor of documentation checkpoint `264450928e0340c0864b5d89b9e5a859c15c9203`; the only intervening change is two documentation insertions in U2_HANDOFF. `C:/Users/HP/OneDrive/Desktop/Utopia-U2-Reference` is a detached read-only checkout. The ParticleCS Foundry profile imports U2 Solidity directly from that checkout; it does not copy or fork the protected contracts.

U2 dependency revisions are pinned in the approved source's `DEPENDENCIES.lock.md` and installed under ignored `contracts/particlecs/lib`: v4-core `d153b048868a60c2403a3ef5b2301bb247884d46`, v4-periphery `7ebd04b161745b75ed0c24ba2df3bc7c25f65606`, OpenZeppelin uniswap-hooks `bd5287c4a9f5c22c2393f7587a9b357662916115`, OpenZeppelin contracts `fcbae5394ae8ad52d8e580a3477db99814b9d565`, Solmate `4b47a19038b798b4a33d9749d25e570443520647`, and forge-std `1de6eecf821de7fe2c908cc48d3ab3dced20717f`. Reproducible source acquisition uses those revisions only.

## Exact adapter seam

`GovernedU2MarketAdapter` is a ParticleCS-owned `swapOperator`. Its four methods accept `(bytes32 attemptId, bytes32 bindingDigest, SettlementCustodian.CustodianOp op, uint64 validUntilBlock, bytes engineSignature)`. The canonical selector is available from the ABI at `contracts/particlecs/out-u2/GovernedU2MarketAdapter.sol/GovernedU2MarketAdapter.json`.

`CustodianOp` layout comes from U2 source: `OperationSwap { PoolKey key; uint32 turn; uint8 seat; uint32 intentIndex; bytes32 logicalKey; bytes32 payloadCommitment; bool zeroForOne; int256 amountSpecified; uint256 minOut; }`, followed by `uint256 expectedPrevQty`, `uint256 expectedPrevMgc`, `uint256 expectedAmountIn`, `uint256 expectedAmountOut`, `uint64 deadlineBlock`, `uint64 ordinal`. `PoolKey` is `(Currency currency0, Currency currency1, uint24 fee, int24 tickSpacing, IHooks hooks)`. U2 requires exact input (`amountSpecified < 0`), the admitted hook, exact pre-state and output, zero Seat balances at rest, and the next shared swap/shock ordinal.

The adapter has no arbitrary recipient or forwarding parameter. It fixes the recipient/payer to U2's keyless Seat address and accepts only GC/RAW or GC/PART with fee 0, tick spacing 1, and the four explicit buy/sell directions. It recomputes U2's logical and payload commitments from the exact `OperationIdentity` library and calls `DeploymentAuthority.executeSwap(attemptId,bindingDigest,op)`.

## Engine authorization boundary

Local tests use a provisional EIP-191 test signer. The exact message body is:

`keccak256(abi.encode("AgentCapitalGovernedU2OperationTestOnlyV1", block.chainid, address(adapter), attemptId, bindingDigest, governedAccount, op.swap.seat, keccak256(abi.encode(op)), validUntilBlock, uint8(direction)))`.

The signer signs that 32-byte body as an Ethereum Signed Message; the adapter recovers `ECDSA.toEthSignedMessageHash(body)`. The current test signer is an unlocked local Anvil EOA, so it has no Engine trust authority. This mechanism is not approved for production. Person A must approve a production EIP-712 Engine attestation/verifier that binds chain/execution domain, Account, Match/attempt, binding digest, Seat, direction, operation identity/payload, exact amounts and pre-state, ordinal, and inclusive validity bounds. The Engine authorization must be enforced on-chain; an off-chain reservation is insufficient. Person A also needs to confirm how the Engine signer is authorized and rotated.

## Account and Seat

The association is owner-authorized after admission and requires `Attempt.status == ADMITTED`, exact binding digest, and `Attempt.swapOperator == adapter`. Each Account is uniquely bound to one router Seat index and its existing keyless U2 custody address, which continues to handle competition backing. Six actual associations and selector/role readbacks are in `evidence/particlecs/remediation/agent-provisioning.json`. Execution attribution is in the separate verified sidecar from that run.

## Evidence and execution port

`evidence/particlecs/governed-u2-local.json` is a versioned governance sidecar. It associates Account/operator/broadcaster, chain/block/hash/transaction, adapter and selector, Seat, attempt, binding digest, U2 logical key/payload, shared ordinal, exact quantities, Bloxchain inner outcome, `SettlementCustodian.Settled`, hook `OperationSettled`, and actual reserves/claims. Negative rows include the exact adapter revert selector and unchanged state.

The narrow execution-port call is one of the four typed adapter methods executed through the Account's existing GuardController/RuntimeRBAC flow. The port must run only in Person A's established Start-phase order, consume the existing shared ordinal/journal, retain native fees and receipt provenance, and reconcile unknown outcomes from the same transaction and U2 events. It does not add a journal or duplicate the Start gate. The fixture here does not qualify a full Engine-driven 60-Turn Match.
