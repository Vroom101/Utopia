# Uniswap v4 Phase U1 implementation plan (as executed)

Branch `feat/uniswap-v4-market`, started from `98cd82a417d1d3c339973b5539fe52b21158aafa`. Nothing is committed. This document records the plan the team followed for the Phase U1 prototype, what each checkpoint delivered, and what is deliberately left for U2 and U3. Status claims come from the files cited. Anything the files do not establish is marked **UNVERIFIED**. The authoritative running status log is [UNISWAP_HANDOFF.md](UNISWAP_HANDOFF.md).

## 1. Scope and boundaries

U1 is a prototype of a custom constant-product market on Uniswap v4 that reproduces the native AgentCapital AMM swap (exact input, 0.3% fee kept in reserves, P20 caps and bounds) and the RAW reserve shock, on a **disposable local EVM only**. Nothing was deployed to a public chain and no funds were spent.

Held constant throughout (see [UNISWAP_MIGRATION_DAMAGE_MATRIX.md](UNISWAP_MIGRATION_DAMAGE_MATRIX.md) section 1):

- Frozen B0 documents under `docs/normative`, the P20 ruleset, the native AMM and Engine, the independent verifier, and the tournament registry contracts under `contracts/src` are not modified. See the protected-items table in [CHANGED_FILE_INVENTORY.md](CHANGED_FILE_INVENTORY.md).
- The native swap has no price-impact enforcement. The hook adds none. The gap is documented, not fixed ([P20_PRICE_IMPACT_ENFORCEMENT_GAP.md](P20_PRICE_IMPACT_ENFORCEMENT_GAP.md)).
- The PoolManager contract-size limit (24,576 bytes) is not disabled. Build settings: Forge 1.10.0, Solidity 0.8.26, Cancun, via IR, optimizer 200 runs (`contracts/uniswap-v4/foundry.toml`).

## 2. Checkpoints

| Checkpoint | Goal | Delivered (with files) | Status evidence |
| --- | --- | --- | --- |
| U1-A | Repository and native AMM audit | Rule-by-rule native specification with source traceability and executed examples: [NATIVE_AMM_SPECIFICATION.md](NATIVE_AMM_SPECIFICATION.md). Price-impact finding: [P20_PRICE_IMPACT_ENFORCEMENT_GAP.md](P20_PRICE_IMPACT_ENFORCEMENT_GAP.md). Subsystem impact estimate: [UNISWAP_MIGRATION_DAMAGE_MATRIX.md](UNISWAP_MIGRATION_DAMAGE_MATRIX.md). | Handoff "Completed" table. |
| U1-B | Dependency qualification and basic PoolManager execution | Release, pin, license and compiler survey: [UNISWAP_V4_DEPENDENCY_REPORT.md](UNISWAP_V4_DEPENDENCY_REPORT.md). Resolved pins: `contracts/uniswap-v4/DEPENDENCIES.lock.md`, installer `scripts/install-deps.ps1`, `remappings.txt`. First local run through a real PoolManager (22 of 22 tests, 11,318 old vectors; historical only, see parity report section 9). | Handoff "Checkpoint evidence so far". |
| U1-C | Custom constant-product hook | `src/AgentCapitalMarketHook.sol` (`_fill` at lines 353-388 carries the native integer curve at u128 width; permissions at lines 151-157), `src/AgentCapitalSwapRouter.sol`. The hook derives from `BaseHook` directly because it manages two pools and seeds each once (`DEPENDENCIES.lock.md` line 16). | Pinned permission mask `0x2a88` asserted in `test/MarketInvariants.t.sol:48`. |
| U1-D | Token settlement and reserve backing | `src/tokens/ControlledGameToken.sol` (bootstrap mint, freezable, allow-listed transfers), `test/MarketFixture.sol`, `test/AgentCapitalMarket.t.sol`, `test/MarketInvariants.t.sol`. Reserve-backing invariants are checked after every case (parity report section 8). | Basic-settlement parity PASSED (handoff, 41 tests at that point). |
| U1-E | Economic parity and reserve shocks | Oracle crate `oracle/`, vectors under `test/vectors/`, parity runners `test/NativeVectorParity.t.sol` and `test/RawShockParity.t.sol`. Hook `applyRawShock` at `src/AgentCapitalMarketHook.sol:205`. Details in [UNISWAP_V4_PARITY_REPORT.md](UNISWAP_V4_PARITY_REPORT.md). | Shock stage accepted (handoff: 54 tests at acceptance; hook runtime 8,455 B at that time). |
| U1-F | Authorization and adversarial testing | Operation identity (`src/OperationIdentity.sol`, `OPERATION_IDENTITY.md`), scenario-bound Merkle shock schedule, trust table (`SECURITY_NOTES.md`), 54 adversarial tests across nine threat categories plus 14 identity vector tests (`test-results/security_summary.json`), 12 cross-language tests in `identity-rs/`. | Full suite 118 passed, 0 failed (`GAS.md` line 3, run log). The handoff file itself was last updated at the U1-E acceptance and still lists U1-F as in progress. Formal acceptance of U1-F is not recorded there: **UNVERIFIED**. |
| U1-G | Custody recommendation and backend interface | Custody Option B (Rust ledger authoritative, chain holds settlement assets and reserve books): [ECONOMIC_LEDGER_CUSTODY_DESIGN.md](ECONOMIC_LEDGER_CUSTODY_DESIGN.md). Proposed trait and journal states: [MARKET_BACKEND_INTERFACE.md](MARKET_BACKEND_INTERFACE.md). Verifier staging: [UNISWAP_VERIFIER_MIGRATION_PLAN.md](UNISWAP_VERIFIER_MIGRATION_PLAN.md). | Option B approved for prototype design (handoff, owner interim review). Prospective design only; no Rust code written. |
| U1-H | Independent review and final report | Final reports: this plan, [UNISWAP_V4_PARITY_REPORT.md](UNISWAP_V4_PARITY_REPORT.md), [UNISWAP_PERFORMANCE_REPORT.md](UNISWAP_PERFORMANCE_REPORT.md), [CHANGED_FILE_INVENTORY.md](CHANGED_FILE_INVENTORY.md). The handoff records that a separate high-effort security reviewer was planned and then withdrawn unless the owner authorizes one. No independent security review report exists in the files read. | Independent security review: **NOT DONE as far as the files show**. Overall U1 acceptance is an owner decision and is not recorded. |

## 3. Workstreams

| Workstream | Output | Primary files |
| --- | --- | --- |
| Native specification | What the Engine does, in rule order, with source lines and executed examples. Fixes the exact-input oracle. | `NATIVE_AMM_SPECIFICATION.md`, `P20_PRICE_IMPACT_ENFORCEMENT_GAP.md` |
| Contracts | Hook, router, controlled tokens, operation identity library, Foundry tests. | `contracts/uniswap-v4/src/`, `test/` |
| Custody and settlement design | Option comparison, journal state machine, authority model, backend trait, verifier plan. | `ECONOMIC_LEDGER_CUSTODY_DESIGN.md`, `MARKET_BACKEND_INTERFACE.md`, `UNISWAP_VERIFIER_MIGRATION_PLAN.md` |
| Independent differential testing | Standalone Rust oracle that drives the production Engine and writes vector files; Solidity runners that replay them through a real PoolManager. | `contracts/uniswap-v4/oracle/`, `test/vectors/`, `test/NativeVectorParity.t.sol`, `test/RawShockParity.t.sol` |

### Independence between the contract and the oracle

- The oracle is a standalone crate with its own empty `[workspace]` so the root workspace is untouched (`oracle/Cargo.toml`). Its only project dependency is a path dependency on `crates/economy-engine`.
- Expected values are not computed by the oracle's own arithmetic. The oracle calls the production public step API (`economy_engine::step`, `oracle/src/settlement.rs:185`) and reads admission, fill amounts, reserves and the action fee from the emitted events and the returned state. Agent quote helpers are used only to select inputs and as secondary cross-checks (`oracle/README.md` lines 25 and 77).
- The Solidity hook computes every result with its own integer curve code (`_fill`). The vector files are consumed only by the test runners, which compare the hook's outcome with the recorded Engine outcome. The order in which the two sides were written is not documented in the files read.
- Vector generation is deterministic from seed `6138792565126750020`. The handoff records an independent regeneration from a mirrored copy of the needed repository files with a separate target directory, which reproduced the same SHA-256 hashes. This regeneration was recorded for the swap, arithmetic and sequence files. The shock file was checked by two runs in the README procedure.
- Limit of the independence: both sides were produced by one team against one specification, and the oracle and the Solidity runners share the vector schema. A specification error shared by the Engine, the verifier and the hook would pass all three (verifier plan section 11).
- Where the contract had to choose a rule that has no native analogue (exact output), the rule was labeled provisional and tested separately rather than folded into the oracle's expected values (parity report section 5).

## 4. Risks and how they were handled

| Risk | Handling | Residual |
| --- | --- | --- |
| Provisional exact-output rule mistaken for native behavior | Native has no exact-output action. The oracle models target buys as exact-input with `minOut` equal to the target. The first vector file with provisional rows was retained as non-authoritative history (`test/vectors/historical/README.md`). The hook's exact-output branch matched in the accepted domain in 126 comparisons and is not an authorized rule. | Open owner decision. |
| Reverted swaps cannot keep the 1 GC action fee | Fee and rejection stay in the Rust ledger boundary. Modeled only in `test/GameLedgerBoundaryHarness.sol` (`ACTION_FEE = 1_000` mGC, line 18). | **U2 requirement.** |
| Price-impact limit declared but not enforced | Documented; hook reproduces actual native behavior with no added check. | Owner decision on ruleset amendment. |
| Replay and operation reuse | Two-level identity (logical key consumed on success, payload commitment as receipt); consumption reverts with a failed settlement. | Identity is an integrity check, not a signature. Admission rests on the executor key (`SECURITY_NOTES.md` lines 5-7). |
| Shock authority and schedule | Hook immutables `scenarioId` and `shockScheduleRoot`; Merkle proof checked before consumption; zero-realized shocks consume identity. | The contract cannot prove schedule completeness or ordering; the verifier and Rust journal must (`SECURITY_NOTES.md` lines 17-24). |
| Domain rotation | Domain is immutable per hook; commitments bind chain, hook, domain, scenario. | Contracts cannot prevent a deployer from rotating to a fresh hook. Coordinator duty (section 5). |
| Reentrancy and settlement atomicity | Three reentrancy tests, five settlement atomicity tests, `CurrencyNotSettled` on short settlement. | Arbitrary ERC-20 behavior is **UNVERIFIED**; the fixture token has no hooks. |
| Hook size growth against the 24,576 B limit | Tracked at each checkpoint: hook runtime 6,864 B (basic settlement), 8,455 B (shock acceptance), 10,757 B (current run). | 13,819 B margin remains (the fresh `forge build --sizes` run). |
| License | PoolManager and Pool are BUSL-1.1 in the pinned core. A successful build does not establish rights for public use. | **UNVERIFIED**, U3 item. |
| Environment | Local EVM only; no public deployment. | Performance report section 5. |
| Known unrelated failure | `dropping_the_handle_kills_the_child` (`crates/native-agent/tests/process.rs:234`) failed in a sandboxed run and passed unsandboxed; owner-accepted record, root cause undetermined, no Runtime change in U1. | Do not reopen in U1. |

## 5. Follow-on requirements

### U2 (integration, requires owner decisions)

| Item | Requirement | Reference |
| --- | --- | --- |
| Production custody | Decide between the vault and buffer model in the custody design and the fixture's registered Seat accounts that hold real tokens and approve the router. The fixture does not establish compatibility with the vault model, and the production model is not implemented. | `SECURITY_NOTES.md` line 62; damage matrix risk 6 |
| Rust ledger integration | Journal states (not submitted, submitted-unknown, confirmed, applied, released); never release on RPC timeout; never repeat a confirmed swap; no double charge of the fee. Backend trait per `MARKET_BACKEND_INTERFACE.md`. | custody design lines 52-65 |
| Fee and rejection boundary | The 1 GC action fee, `NO_FEE_CASH` and `INSUFFICIENT_BALANCE` must be implemented in the real ledger path, not the test harness. A native-valid revert must not be turned into an ordinary game rejection. | handoff, owner interim review |
| Coordinator duties | One authorized active attempt per `logicalMatchId`; attempt ledger and never-reused attempt numbers; fencing and reconciliation of the previous attempt before a new one; owner authorization record per attempt; publication of `matchDomain`, `scenarioId` and `shockScheduleRoot` before play; prevention of domain rotation. | `SECURITY_NOTES.md` lines 41-56 |
| Shock ordering and completeness | Rust journal must not run a Turn's swaps before that Turn's START shock is observed as applied; verifier compares `ShockApplied` events with the schedule recomputed from the seed. | `SECURITY_NOTES.md` lines 17-24 |
| Exact-output rule | Owner decision whether to keep, replace or remove the provisional contract rule. Native target buys stay exact-input. | handoff, owner clarifications |
| Price-impact policy | Owner decision on whether `genesisImpactLimitBps` is to be enforced. | P20 gap document |
| Hook limits | Decide whether limits come from the Ruleset via constructor arguments or stay a build-time copy. | damage matrix section 7 |

### U3 (verification, public deployment, ecosystem)

| Item | Requirement | Reference |
| --- | --- | --- |
| Verifier migration | Stages V0 to V6: baseline freeze, identity library, offline log and receipt verification, independent state reconstruction in a verifier-owned EVM, anchoring, public-chain receipts, report dimension. Chain evidence stays a separate verification dimension; `EXECUTION_NOT_VERIFIED` is preserved. | `UNISWAP_VERIFIER_MIGRATION_PLAN.md` section 7 |
| Public-chain deployment | Deployment cost, latency, finality, reorg handling, recovery and per-attempt deployment budget are unmeasured. Compatibility with deployed Sepolia bytecode is **UNVERIFIED**. | performance report; dependency report |
| BUSL-1.1 licensing review | Inspect BUSL terms, the ENS-specified change date and any additional use grant before any public use. | dependency report, license section |
| ParticleCS integration | Host-side execution adapter accepting only typed, preauthorized operations; keys outside the agent runtime. API and policy enforcement are **UNVERIFIED**. | custody design line 69 |
| ENS integration | ENS stays external display metadata, outside authorization, recipient resolution, identifiers and economic hashes. **UNVERIFIED**. | custody design line 69 |
| Calibration | P20 is uncalibrated. Chain-backed execution neither adds nor removes calibration evidence. | verifier plan section 11 |

## 6. Exit conditions not met by U1

- No production custody model is implemented.
- No Rust-side integration exists.
- No public-chain run, gas price, latency or finality measurement exists.
- No independent security review report exists.
- Licensing for production use is not established.
