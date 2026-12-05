# Sponsor integration forward plan

The first integrated target is a local, unranked Match with real Uniswap v4 settlement and independently checked economics. U2 supplies the custody and recovery baseline. Its independent review gates and real Anvil port qualification precede any sponsor dependency. [U2 handoff](U2_HANDOFF.md)

## Architecture

```text
ENSv2 → ParticleCS → AgentCapital Rust Engine → SettlementCustodian
                                                    │
                                                    ▼
Web arena ← Independent verifier ← Uniswap v4 hook / PoolManager
```

The upper row shows identity and authority flowing into the Match. At runtime, the Engine first seals the plan. The governed account authorizes that exact swap through a typed adapter in the authority’s existing swap-operator slot. `DeploymentAuthority` calls the custodian, which funds the keyless Seat, invokes the router and collects the output atomically. Scheduled RAW shocks go from the Engine’s committed schedule through the separate shock operator and authority directly to the hook. The Engine publishes its next state only after settlement reconciles.

| Producer | Consumer | Data | Trust assumption | Owner phase |
| --- | --- | --- | --- | --- |
| ENSv2 intake and AgentCapital registry | ParticleCS setup and Match host | Persistent Agent ID, frozen Submission and artifact digests, account chain/address and consent | Registry freeze and pinned resolution and consent evidence bind the entry. Live records serve discovery. | ENSv2 |
| ParticleCS setup | Rust Match host and settlement driver | Verified policy and frozen account-to-Seat association for the admitted attempt | Account code, configuration and consent are qualified. Governance gates submission without entering the Engine’s economic inputs. | ParticleCS |
| Rust Engine via `market-settlement` | Governed swap adapter and `DeploymentAuthority` → `SettlementCustodian` | Sealed plan digest and exact typed swap, including attempt binding, Seat, pre-state, amounts, ordinal and deadline | A distinct plan attester binds the Engine output. The adapter checks the calling account, live permission and authorization scope. The host persists signed work before broadcast. | U2 transport, ParticleCS authorization |
| `SettlementCustodian` via router, and authority via shock path | Uniswap v4 hook / PoolManager | Exact-input swap through fixed token routes, or scheduled RAW shock with its proof | Admitted wiring, pinned code and the canonical chain view govern execution. The host checks amounts, reserves and custody before committing. | U2 |
| Uniswap v4 chain, Match host and anchor publisher | Independent `verifier` | Authenticated replay inputs, attempt sidecar, raw chain history and externally supplied mode/attempt and chain anchor | The verifier derives economic expectations independently and checks chain effects against them. Producer journals and receipts are supporting claims. | U3 checks, U4 Match export |
| Independent `verifier` and frozen registry evidence | Web arena | Replay and business activity, verified economic and chain statuses, historical identities and eligible Season standings | The arena checks the replay/evidence binding. Rankings require separately authorized, verified Season results. Agent-program execution remains `EXECUTION_NOT_VERIFIED`. | U4 local replay, ENSv2 profiles, later ranked Season |

## Interfaces that could change after U2

**Reserve hook now** means record the intended boundary in this plan and reuse the existing seam. It authorizes zero code, ABI, schema or dependency changes. **No change now** means revisit the interface only if the stated trigger is approved.

| Interface and source | Recommendation | Future change and reason |
| --- | --- | --- |
| ENS intake → frozen roster and launch, [`TournamentRegistry.sol`](../../../contracts/src/TournamentRegistry.sol), [`tournament-runner`](../../../crates/tournament-runner), [`agent-runtime`](../../../crates/agent-runtime) | **Reserve hook now** | A named Season needs a versioned identity commitment and a join by approved Submission at startup and replay. Keep the economic roster and runtime protocol as the boundaries for existing callers. |
| Frozen identity → attempt association, [`ExecutionBindingV1.sol`](../../../contracts/uniswap-v4/src/lib/ExecutionBindingV1.sol), [`agent-capital-identity`](../../../contracts/uniswap-v4/identity-rs) | **Reserve hook now** | Bind the ENS/ParticleCS association separately to the admitted V1 digest and frozen Seats. V1 already identifies the deployment, so it can anchor the association without embedding sponsor fields. Revisit the binding version only if on-chain admission must enforce the association. |
| Engine → authorization and chain transport, [`economy-engine`](../../../crates/economy-engine), [`market-settlement`](../../../contracts/uniswap-v4/market-settlement) | **Reserve hook now** | The existing `SettlementPort` and journal are the seam for governed signing, relayer nonce recovery, inner-call success, policy epochs and receipt correlation. Preserve Engine decisions, fees and ledger inputs. Uncertain settlement blocks advancement and contract divergence quarantines the attempt. |
| Governed accounts → operator and admin roles, [`DeploymentAuthority.sol`](../../../contracts/uniswap-v4/src/DeploymentAuthority.sol) | **Reserve hook now** | Place the typed adapter in the existing single swap-operator slot. Separate shock authority and emergency fencing are required. A governed owner can use the immutable constructor slot if qualified. Revisit the contract only if approved scope requires new on-chain policy enforcement or role semantics. |
| Custody → liquidity, [`SettlementCustodian.sol`](../../../contracts/uniswap-v4/src/SettlementCustodian.sol), [`AttemptToken.sol`](../../../contracts/uniswap-v4/src/tokens/AttemptToken.sol), [router and hook](../../../contracts/uniswap-v4/src) | **No change now** | Sponsor identity and governance fit upstream of custody. External or redeemable liquidity, new routes, or altered shock semantics would require a new custody and market qualification. Fenced backing stays isolated. |
| Match loop → settlement and completion, [`match-runner`](../../../crates/match-runner), [`market-settlement`](../../../contracts/uniswap-v4/market-settlement), [`DeploymentAuthority.sol`](../../../contracts/uniswap-v4/src/DeploymentAuthority.sol) | **Reserve hook now** | U4 needs an opt-in driver with a durable pre-observation START gate, post-plan settlement gate and confirmed completion before export. Ranked adoption would also need explicit unresolved/fenced dispositions at the tournament retry boundary. |
| Settlement and governance evidence → `verifier` → arena, [`verifier`](../../../crates/verifier), [`match-runner`](../../../crates/match-runner), [`apps/web`](../../../apps/web) | **Reserve hook now** | Use a versioned attempt sidecar and an external admission gate. Later profiles can join policy and identity evidence by digest and render it alongside validated replay, business activity and rankings. Keep producer code out of the verifier and preserve canonical trace and replay formats. |

## Recommended phase order

1. **Close U2.** Pass the owner-selected independent Checkpoint 2 and 3 reviews, qualify the real Anvil port and recovery in Checkpoint 4, then obtain Checkpoint 5 acceptance.
2. **Establish U3, then qualify U4.** Agree on the evidence profile and verify a standalone real-chain attempt first. Use the same profile to qualify one full six-Agent Match, recovery, completion and local arena replay. [U3](U3_IMPLEMENTATION_BRIEF.md) · [U4](U4_MATCH_INTEGRATION_BRIEF.md)
3. **Qualify ParticleCS, then join ENSv2.** Prove the governed path with fixture identities first. In parallel, qualify ENS intake and frozen bindings. Join them only after the consent and attempt-association checks pass, then display historical profiles and evidence. [ParticleCS](PARTICLECS_INTEGRATION_BRIEF.md) · [ENSv2](ENSV2_INTEGRATION_BRIEF.md)
4. **Gate wider use separately.** Public-chain execution and governed Season rankings each require owner approval and their own evidence and acceptance policy.

## Open owner decisions

- **U2/U3** — Confirm the accepted baseline, first evidence fixture and exporter, anchor publisher and admission-gate owner. Approve runtime code and independent EVM pins, stage/attempt and seed encoding, empty-shock handling, sidecar placement and the completion digest cutoff.
- **U4** — Approve the local fixture, swap coverage and replay profile, bounded host-loss recovery with fencing or validated continuation, and timing for successor integrity pins. Set gas or runtime thresholds after fixture measurements.
- **ParticleCS** — Select the pinned account composition, typed API and deployment profile, plan attester and relayer roles, consent proof, and revocation and emergency control policy. Decide whether governance extends to shocks or the immutable authority owner.
- **ENSv2 and release** — Select namespace control, chain and resolver profile, historical read policy, registry version and freeze migration. Decide separately on public finality and reorg policy, ranked admission and any Agent-execution attestation.

## Mentor feedback and new forward workstreams (recorded 2026-12-05)

General mentor feedback (owner summary):
- The ENS and Uniswap integration direction is strong.
- Six ParticleCS accounts alone would be a weak integration. ParticleCS must enforce financial permissions that operators cannot bypass, including outside the game interface. The strengthened requirements and the eight-point future qualification are in the [ParticleCS brief](PARTICLECS_INTEGRATION_BRIEF.md).
- Game rules and competitive fairness need more attention.
- Public online access may introduce additional problems.

New forward workstreams, with details in the [competitive integrity and online architecture brief](COMPETITIVE_INTEGRITY_AND_ONLINE_ARCHITECTURE_BRIEF.md):
- **Competitive integrity:**
  - Preserves the qualification requirements in the existing calibration specification.
  - Records the gaps, for example the absence of a market-concentration gate.
  - Adds a descriptive strategy-competitiveness investigation. It is not formal calibration, uses no held-out access, and does not change P20. The Ruleset stays UNCALIBRATED and RANKED_NOT_AUTHORIZED.
- **Online models:**
  - A, a hosted spectator arena, is the hackathon priority.
  - B, a participant submission platform with isolated deterministic execution, is the product direction.
  - C, an open live economy, is not authorized without separate qualification.

None of these interrupts U2 Checkpoint 4. Each starts only when its authorization gate opens.
