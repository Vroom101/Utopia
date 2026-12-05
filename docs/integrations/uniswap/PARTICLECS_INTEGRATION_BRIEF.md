# ParticleCS integration brief

**Status:** Proposal for a local integration fixture. AgentCapital has six autonomous Agents in a deterministic economy. ParticleCS would govern the authorization to submit sealed economic operations. The Rust Engine still determines the order, amounts, fees, rejections, and ledger effects for each Match.

## Confirmed judge feedback (recorded 2026-12-05)

The ParticleCS judge confirmed the following architecture. It overrides any conflicting proposal later in this brief. Nothing here is implemented in U2: ParticleCS stays a forward brief.

| Confirmed point | Consequence for the future fixture |
| --- | --- |
| The competition and Uniswap are the app layer; Bloxchain is the authority layer. | Bloxchain decides *who may submit*; the Rust Engine still decides *what* (order, amounts, fees, rejections), and U2 still enforces *how* it settles. No Engine, hook or router redesign. |
| Use the official `BasicFactory` -> `BasicAccount`. | Deploy governed accounts through the official factory. Do not build a custom account composition; the earlier "typed composition" idea below is withdrawn. Restrictions that the stock account cannot express belong in the market adapter. |
| Distinct operator and reviewer addresses. | The routine operator (automation) and the reviewer (approval/cancellation) are different addresses, both distinct from the U2 authority owner, the U2 operators and every Seat (the U2 separation rule L3 still applies). |
| Restricted target and function permissions. | The account may call only the market adapter, only its typed execution function(s), with zero value. No generic call, batching, approval or sweep reachable through configured permissions. |
| Actual on-chain allowed and rejected actions. | Evidence must come from executed transactions on the local chain: at least one allowed governed settlement and on-chain rejections (wrong target, wrong function, wrong principal, revoked grant). SDK-side filtering is not evidence. |
| Delayed release for sensitive operations. | Permission and policy changes (grants, revocation reversal, adapter change) go through Bloxchain's delayed request/approval flow with distinct requester and approver; routine settlement does not wait. |
| One Account qualified before replication. | Qualify one governed account (one Seat) end to end first; replicate to the six Seats only after it passes. |
| Branch Zero is a reference pattern only. | Do not depend on Branch Zero code; use it only as a pattern reference. |

### Additional mentor confirmation (recorded 2026-12-05): function-level governance separation

| Confirmed point | Consequence for the future fixture |
| --- | --- |
| Narrow typed autonomous market adapter. | One adapter with typed settlement function(s) only (swap; a shock-only adapter if shocks are ever governed). It is the only target the routine operator's account may call. |
| Separate delayed treasury-release adapter. | Any movement of treasury or backing value goes through a second, distinct adapter. It is never reachable from the market adapter or the routine operator. |
| Distinct operator and reviewer addresses. | As above: operator (routine automation) is not the reviewer (approval/cancellation), and both are distinct from every U2 role and Seat. |
| Actual on-chain allowed and rejected actions. | Executed local-chain transactions are the evidence, both allowed and rejected. |
| No arbitrary approvals. | No ERC-20 approve or permit path in any adapter or configured permission; AttemptToken already disables allowances. |
| No arbitrary target calls. | No generic `call(target, data)`, multicall, delegatecall or forwarded calldata in any adapter or configured permission. |
| No direct administrative mutations. | Adapters cannot call U2 administration (`admit`, `rotateOperators`, `fence`, `complete`) or change their own permissions. Administration stays with the distinct authority owner and Bloxchain's governance flow. |
| Timelock-only treasury release. | Treasury release happens only through the delayed (timelocked) request/approval flow on the treasury-release adapter, never immediately and never through the market adapter. |

### General mentor feedback and strengthened requirements (recorded 2026-12-05)

The general mentor said that **creating six ParticleCS smart accounts alone would be a weak integration**. ParticleCS must enforce real financial permissions that operators cannot bypass, including outside the AgentCapital game interface. The owner strengthened the requirements accordingly. The mentor-approved architecture above is preserved unchanged:
- official `BasicFactory` -> `BasicAccount`;
- a narrowly scoped `GovernedMarketAdapter` with four typed autonomous buy/sell operations (RAW buy, RAW sell, PART buy, PART sell);
- a separate `TreasuryReleaseAdapter` with a mandatory timelock for sensitive releases;
- distinct operator and reviewer addresses;
- restricted targets and function selectors.

**Mandatory financial authority:**
- The governed Account is the *mandatory* financial authority for protected competition assets.
- The operator must have **no alternative execution route** around the Account. In particular:
  - no direct `swapOperator` key held by the operator;
  - no direct custodian call;
  - no admin path that reaches settlement without the Account.

**Future qualification must demonstrate, with executed local-chain transactions:**
1. An actual authorized autonomous market trade through the Account and the adapter.
2. An actual on-chain rejection of an operation submitted outside the UI (direct RPC/contract call), not SDK-side filtering.
3. A rejected operation causes no unauthorized asset movement, shown by balances and reserves before and after.
4. Direct custodian execution is not available to an unauthorized operator.
5. A treasury release cannot execute before its timelock expires.
6. The separate reviewer can review or cancel a pending sensitive request.
7. No arbitrary approvals or target calls are reachable.
8. No direct administrative mutations are reachable.

Qualify one Account end to end before replicating the configuration to six Agents. Sponsor-specific functionality stays in separate adapters.

**Contract-size constraint (owner, 2026-12-05):** after the U2 F-2 and V2 changes, `DeploymentAuthority` has a runtime margin of only 2,920 bytes below EIP-170. Bloxchain integration therefore goes into a separate governed market adapter (and a separate treasury-release adapter). `DeploymentAuthority` is not extended for sponsor functionality.

Governed execution must authenticate the Bloxchain Account through a narrowly scoped market adapter that is the attempt's `swapOperator` (and, if shocks are ever governed, a separate shock-only adapter as `shockOperator`). The adapter adds a check; it never replaces one. It must not bypass, and cannot reach around:

- `DeploymentAuthority` (admitted status, binding digest, live operator roles, fence);
- `SettlementCustodian` (atomic Seat funding, exact amounts, zero Seat residue, buffer conservation);
- `AttemptToken` route restrictions (no allowances, fixed `(caller, from, to)` routes);
- operation identities (logical key, payload commitment, U1 replay protection);
- expected-state checks (expected pre-state reserves, expected amounts, and for shocks the expected post-state);
- shock and operation ordering (the single per-attempt operation ordinal shared by swaps and shocks, and the block deadline) introduced by the U2 F-2 closure;
- settlement reconciliation in the Rust journal (receipt, reserve and conservation checks before the Engine result is applied).

## Governed-account boundary

Use the [reconciled U2 handoff](U2_HANDOFF.md) and the current contracts for wiring and lifecycle. The [custody spec](U2_PRODUCTION_CUSTODY_SPEC.md) describes the settlement and conservation requirements, and the [deployment authorization spec](U2_DEPLOYMENT_AUTHORIZATION_SPEC.md) identifies the authority owner and operator slots as integration points. The reconciled design uses fixed token routes and fences through `DeploymentAuthority`.

```text
Engine sealed plan → governed Agent account → typed per-attempt swap adapter
  → DeploymentAuthority.executeSwap → SettlementCustodian.settleSwap → existing router → hook / PoolManager

Engine committed shock schedule → separate shock operator
  → DeploymentAuthority.applyRawShock → hook

Separate administration → DeploymentAuthority.admit / rotateOperators / fence / complete
```

- Give each Agent one governed account as its authorization identity. Register one fixed swap adapter as the attempt's single live `swapOperator`. The adapter authenticates the calling account, checks its Seat and the exact plan authorization, and makes one typed call to the known authority. A shared adapter accommodates all six Agents without rotating the operator between Seats. The adapter has no custody.
- Keep `router.executor = SettlementCustodian`, `custodian.authorizer = DeploymentAuthority`, `hook.vault = SettlementCustodian`, and `hook.shockController = DeploymentAuthority`. The authority still admits the deployment, enforces the live operator roles and admitted status, and controls retirement. Its owner is immutable and distinct from both operators and the Seats. A future governed admin account could occupy that owner slot at construction if it can make the four fixed administrative calls and meet separation and emergency-response requirements. A separate local owner is sufficient for the first fixture.
- Keep scheduled RAW shocks on the distinct U2 shock operator path. Carry the typed pool key, turn, direction, magnitude and schedule proof. If sponsor scope later covers shocks, use a separate adapter/account authority with a shock-only entry point. A routine Seat grant cannot submit shocks.
- The custodian atomically funds the temporary keyless Seat with the exact input, invokes the router, pulls output back and checks amounts, Seat balances and buffer deltas. The finalized GC, RAW and PART tokens bind `(caller, from, to)` routes and disable allowances. Governed accounts, adapters, operators and reviewers receive no AttemptToken balance, transfer permission, withdrawal route or claim on fenced backing. Network gas is separate from the Engine's 1 GC action fee.

## Responsibilities and permissions

| Responsibility | Proposed enforcement |
| --- | --- |
| Agent account identity and Seat association | Bind `(chainId, authority, attemptId, bindingDigest, agentId, governedAccount, seatIndex, seatAddress)` in a unique six-entry association before enabling execution. Freeze it for the attempt. Compare each Seat address with the admitted router registry and the admitted Seats hash. The adapter checks the actual calling account and derives or verifies the Seat index against the typed swap. Reject duplicate associations and account collisions with Seats or privileged U2 roles. A replacement attempt gets a fresh association and domain. |
| Routine economic execution | A restricted automation principal can authorize the bound account to settle exactly one sealed swap at a time. A separate relayer can submit the authorization and pays gas. Verify the signer and live permissions on chain. Relay, operational signing and plan attestation belong to distinct principals. The Agent runtime proposes actions to the Engine and holds no Seat or settlement key. |
| Administrative authority | Separate governance configures account membership, permission schemas, role grants, allowed destinations and recovery. Keep U2 admission, operator rotation, fencing and completion under the distinct authority owner. Role membership and privileged account paths must preserve separation from routine automation. |
| Reviewer authority | A distinct reviewer inspects policy, request details and evidence and may approve or cancel designated administrative changes through the configured governance flow. Give the reviewer read access and only the required administrative actions, with no routine settlement grant. Exercise delayed administration with distinct request and approval principals. |
| Permission configuration | Default deny. Configure only the typed swap handler and its required execution actions for routine principals, with the exact adapter address, zero native value and no payment or batching. Check both handler and execution permissions and every initialized owner, broadcaster and recovery grant. Admin policy changes use fixed governance operations. No generic target/bytes entry point or reachable arbitrary call, forwarded calldata, multicall, delegatecall, token approval or sweep in the integration account surface. SDK filtering alone cannot enforce the boundary. |
| Governance evidence | Export admission and policy readbacks, account-to-Seat association and its digest, operation authorization and action outcome, rotations, cancellations and fences. Preserve transaction and log provenance and link it to the U2 settlement journal outside deterministic Match inputs. |
| Permission revocation | Revoke the automation grant and disable the corresponding adapter association or advance its authorization epoch. Apply the adapter check on every execution, including pending or previously signed work. The authority owner can rotate away from a compromised adapter or fence the attempt to disable both swaps and shocks. |

Human discretion is confined to setup, policy changes, revocation and response outside deterministic Match execution. Once a Match begins, a sealed routine action follows preconfigured machine authorization without a human approval wait. Any future gameplay approval requirement must be defined by the economic rules and supplied as a canonical, replayable input. A governance denial or outage uses U2 infrastructure, unknown-outcome or quarantine handling as applicable. Only the Engine can produce an economic rejection, and settlement failure has no native fallback.

## Typed operation and evidence

1. From a sealed Engine plan that has passed U2 preflight, a dedicated plan attester authorizes the exact `CustodianOp`. Treat the attester as a trust root for plan provenance and isolate it from the Agent, relayer and policy administration. The adapter verifies its signature against the sealed plan digest and the full canonical operation envelope. A role and selector alone cannot prove that an unused swap slot came from the Engine.
2. Bind the envelope to the chain, authority, adapter, governed account, attempt ID, admitted binding digest, Seat, operation logical key and payload commitment, policy epoch, one-use nonce and validity window. Commit to the full typed operation, including pool key, direction, exact input, minimum output, expected previous reserves and expected input/output, operation ordinal and inclusive block deadline. After the U2 F-2 closure the ordinal is a single per-attempt sequence shared by swaps and shocks (superseding the earlier swap-only counter), and it differs from the journal's per-pool ordinal. Require exact equality at execution. Reject stale or cross-domain work. Consume the adapter authorization atomically with successful downstream settlement and retain U2's independent logical-key replay protection.
3. Read back the admitted attempt, live operators, policy epoch, association and deployed code identities. Record the immutable admission binding digest separately from live operator state after a rotation. Journal signed transaction identity, nonce and raw bytes before broadcast. Cross-reference the Bloxchain operation ID, requesting/signing/submitting principals, applicable approval or cancellation, policy and association digests, plan digest, U2 logical key and payload commitment, and canonical transaction/block/log references.
4. Reconcile both the governance execution outcome and the canonical U2 settlement logs. An outer receipt can succeed while the inner governed call fails. Require inner success, the expected emitter and operation identity, matching input/output and reserves, and custody conservation before applying the Engine plan. For a timeout or crash, look up the recorded transaction and consumed logical key on the canonical chain before retry or release. Confirm a revocation or fence on chain and reconcile anything mined before it. Preserve ambiguous work and stranded backing under U2's quarantine rules. [Bloxchain API reference](https://github.com/PracticalParticle/Bloxchain-Protocol/blob/main/docs/api-reference.md)

## Expected affected files

These are existing repository paths that a later implementation would extend or use as verification anchors. New adapter and governed-account module paths follow the dependency and account-composition decision.

| Existing paths | Expected later work |
| --- | --- |
| `contracts/uniswap-v4/test/AttemptFixture.sol`, `contracts/uniswap-v4/test/U2CDeploymentAuthorization.t.sol`, `contracts/uniswap-v4/test/U2CCustody.t.sol`, `contracts/uniswap-v4/test/U2CBypass.t.sol` | Parameterize fixture installation of the swap adapter and verify admission, revocation, separation and custody through the governed path. |
| `contracts/uniswap-v4/market-settlement/src/port.rs`, `contracts/uniswap-v4/market-settlement/src/chain.rs`, `contracts/uniswap-v4/market-settlement/src/journal.rs`, `contracts/uniswap-v4/market-settlement/src/orchestrator.rs` | Extend the contract-backed port and evidence handling where needed for typed authorization, write-ahead submission, receipt correlation and recovery. |
| `contracts/uniswap-v4/foundry.toml`, `contracts/uniswap-v4/remappings.txt`, `contracts/uniswap-v4/DEPENDENCIES.lock.md` | Evaluate build/link settings and record a reproducible dependency pin if this fixture imports Bloxchain artifacts. |
| `contracts/uniswap-v4/src/DeploymentAuthority.sol`, `contracts/uniswap-v4/src/SettlementCustodian.sol`, `contracts/uniswap-v4/src/tokens/AttemptToken.sol`, `contracts/uniswap-v4/src/AgentCapitalSwapRouter.sol`, `contracts/uniswap-v4/src/AgentCapitalMarketHook.sol` | Compatibility and regression anchors. The proposed integration uses existing entry points and role wiring. |

## SDK and dependency investigation

Particle CS documents the Bloxchain Protocol account composition with `SecureOwnable`, `RuntimeRBAC` and `GuardController`. Public references name `@bloxchain/sdk`, `@bloxchain/contracts` and `viem`, and describe `BasicFactory` and `BasicAccount`. The stock guard supports configurable external calls. Per the confirmed judge feedback above, use the official `BasicFactory` -> `BasicAccount` without a custom composition: restrict the account's permissions to the adapter target and its typed function(s), and enforce the AgentCapital restrictions in the market adapter and the existing U2 contracts. Treat the SDK as a client for configuration and evidence. Treat teaching samples as fixture references. [Protocol repository](https://github.com/PracticalParticle/Bloxchain-Protocol) · [Account pattern](https://github.com/PracticalParticle/Bloxchain-Protocol/blob/main/docs/account-pattern.md)

| UNVERIFIED item | Compatibility question and investigation |
| --- | --- |
| **Release and dependency pins** | Which exact tagged release, artifact hashes, SDK/contracts/viem/Node versions, ABI and definition libraries work together? Verify release provenance, lockfile, license obligations and audit scope for selected code. Check Solidity 0.8.26, Cancun, Foundry linking and transitive dependency/remapping compatibility. If required, build verified Bloxchain artifacts separately and load them in the fixture. Measure bytecode size and deployment/execution gas. |
| **Target-chain addresses and runtime identities** | No deployment or network address is selected. If a public target is later proposed, resolve its release catalog and chain ID and independently verify factory, implementation, linked libraries and runtime code. For Anvil, derive addresses from the pinned local deployment and attest code and initialization. |
| **Typed account and SDK/ABI integration** | Which exact methods and signatures in the selected release cover initialization, role and schema configuration, call dispatch, readback, cancellation and event decoding? Can the chosen composition expose only the required typed handlers and preserve the governed account as the adapter's caller across execute, relayed and self-call paths? Inspect inherited admin and recovery reachability. Confirm role-scoped evidence reads and inner failure semantics. |
| **Automated and administrative authorization** | Can a dedicated machine signer and distinct relayer execute the routine path in one transaction while administrative changes enforce a distinct approver and the selected delay? Verify every alternate administrative path. Public docs distinguish direct delayed approval from meta approval, which does not inherit the direct delay. Check actual signer support, domains, nonce/deadline rules and whether the port can sign and persist before broadcast. [Protocol repository](https://github.com/PracticalParticle/Bloxchain-Protocol) · [Versioning guide](https://github.com/PracticalParticle/Bloxchain-Protocol/blob/main/docs/VERSIONING.md) |
| **Revocation and adapter/journal behavior** | Does the pinned account re-check grants for queued and already signed operations? Verify ordering of cancellation, role revocation, epoch changes, rotation and fence against pending execution. Qualify canonical recovery and inner-failure handling in the contract-backed Rust port. Adapter epoch and live authority checks are required regardless of SDK behavior. |

## Local fixture, governance tests and demo

Use an isolated Anvil chain, local test signers and synthetic balances. Reuse the real U2 attempt deployment and six keyless Seats. Deploy one governed account through the official `BasicFactory`, one typed swap adapter and a distinct shock operator and authority owner, and qualify that single account end to end (allowed and rejected actions on chain, delayed release of a sensitive change) before replicating it to all six Seats. Configure separation, record policy and association hashes, admit through the authority, and run a reproducible sealed Engine fixture with accepted exact-input swaps for two different Seats, an Engine-rejected action and one scheduled RAW shock. Use distinct local administration and reviewer principals. Exercise the full chain with real contracts and canonical receipts.

| Governance test | Passing evidence |
| --- | --- |
| Least privilege and separation | Authorized routines for both Seats settle through authority and custodian. Outsider, reviewer, wrong account/Seat, relayer acting alone and routine callers of admin, shock or direct custody paths are denied. Attempts to use broad dispatch, foreign target/selector, nonzero value, asset transfer or approval fail. |
| Scope and replay | Wrong chain, authority, attempt, account, policy epoch, pool, operation fields or attester fail. An otherwise valid swap absent from the sealed plan fails. Reject expired, stale or reordered work and replay of the same authorization or logical slot. A failed settlement leaves Seat balances, reserves, token conservation and successful-operation counters intact. |
| Administration and revocation | A sensitive grant change needs distinct roles and its configured delay. Early or same-principal approval fails and cancellation prevents execution. After confirmed revocation, old signed/queued work fails, including after a regrant with a new epoch. After rotation the old adapter fails. After fencing both swap and shock paths fail. A fresh attempt uses new backing and cannot redeem or reuse the fenced one. |
| Receipt and journal recovery | A successful outer receipt with failed inner settlement cannot commit. Exercise timeout after broadcast, canonical receipt lookup and one-time ledger application. Reconcile any operation that mined before a fence. Check per-operation logs, exact Engine/chain reserve equality and zero GC/RAW/PART on all six Seats at rest. |

The demo must show the Agent-to-Seat mapping and permission readbacks, a successful autonomous settlement traced from the sealed Engine action to canonical governance and U2 logs, the scheduled shock under its separate operator and a denied cross-Seat submission. Show a reviewer-controlled administrative change and denial of a previously signed operation after revocation, then show the authority fence. Supply the pinned fixture configuration, chain and contract identities, evidence links keyed by operation, and the repeatable test results. The acceptance scope is the local fixture.

