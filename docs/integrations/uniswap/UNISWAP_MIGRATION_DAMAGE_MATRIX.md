# Uniswap v4 migration damage matrix

Phase U1 assessment at repository revision `98cd82a` plus the uncommitted `contracts/uniswap-v4/` prototype. The question: what existing subsystem changes, how badly, and what existing evidence stays valid, if native AMM settlement is replaced by Uniswap v4 contract execution while the native Rust AMM remains the reference.

No code, schema or contract is changed by this document.

## 1. Constraints preserved

| Constraint | Source | Effect on this matrix |
| --- | --- | --- |
| Frozen B0 | `docs/normative/B0_FREEZE_HASHES.txt` (95 hashed files: `schemas/retail/*`, `crates/shared-schema/src/{calibration,lib,ruleset,wire}.rs`, `crates/canonical-codec/src/{schema,typed}.rs`, `docs/RULESET_0_9.md`, `interfaces/RETAIL_0_9_CONTRACT.md`, golden fixtures) | Event, state, manifest, trace, observation, runtime-message and report schemas are not to change. The engine, verifier, runner and web sources are not hashed there but must conform to those schemas. |
| P20 ruleset UNCALIBRATED | `docs/normative/B04_P20_RULESET_SPEC.md:3`, `docs/PROJECT_SPECIFICATION.md:5` | No calibration claim may be inherited by a contract-backed run. |
| `EXECUTION_NOT_VERIFIED` | `crates/verifier/src/lib.rs:78`, `schemas/retail/verification-report.schema.json:48` | The execution dimension stays constant. Chain evidence cannot be expressed in it. |
| No frozen schema change without review | `docs/integrations/uniswap/MARKET_BACKEND_INTERFACE.md:3,10` (no fields or event types added to frozen schemas) | Any record below that needs a schema addition is flagged "review required". |
| Price-impact gap unchanged | `docs/integrations/uniswap/P20_PRICE_IMPACT_ENFORCEMENT_GAP.md` | The hook adds no impact check; a change would alter accepted fills and rejection precedence. |
| Native AMM is the reference | `docs/integrations/uniswap/UNISWAP_HANDOFF.md` design decision 1 | Native code is preserved, not replaced. |

Label convention:

- **Confirmed source-level impact:** the claim was checked in source; the file and line are cited.
- **Architectural estimate:** an inference from design documents or from the absence of a reference; no source dependency was found to prove it.

## 2. Damage scale

| Class | Meaning |
| --- | --- |
| NONE | No source change and no regression risk beyond running existing tests. |
| LOW | No change to logic; possible interface plumbing or documentation. Regression tests only. |
| MEDIUM | Logic or data flow changes at an interface; bounded, testable with existing fixtures plus new cases. |
| HIGH | Structural change to control flow or state ownership; wide regression surface. |
| CRITICAL | The subsystem's current guarantee cannot be preserved without a new design decision or a frozen-interface review. |

## 3. Summary

| # | Subsystem | Damage | Label | Frozen-interface impact |
| ---: | --- | --- | --- | --- |
| 1 | Economic Engine | HIGH | Confirmed | `step` JSON shape and event schemas must stay; control flow must split |
| 2 | Native AMM | MEDIUM | Confirmed | None if extracted without behaviour change |
| 3 | Agent policies | LOW | Confirmed | None |
| 4 | Agent Runtime | NONE | Confirmed | None |
| 5 | Observations | MEDIUM | Confirmed | Observation schema frozen; digests must not change |
| 6 | Economic event schemas | LOW | Confirmed | Frozen; chain data cannot enter |
| 7 | Production | LOW | Confirmed (no code reference); ordering is an estimate | None |
| 8 | Manufacturing | LOW | Confirmed (no code reference); ordering is an estimate | None |
| 9 | Retail | LOW | Confirmed (no code reference); step restructure is an estimate | None |
| 10 | NPC system | NONE | Confirmed | None |
| 11 | Tournament scheduler | MEDIUM | Architectural estimate (with confirmed anchors) | Match manifest closed; attempts bound |
| 12 | Registry contract (`contracts/src`) | NONE | Confirmed | None |
| 13 | Coordinator | HIGH | Confirmed anchors, design estimate | Evidence file set |
| 14 | Independent verifier | CRITICAL | Confirmed | Report schema, external reference kinds |
| 15 | Calibration | MEDIUM | Architectural estimate | Calibration report bound to Ruleset and runtime |
| 16 | Replay exporter | LOW | Confirmed | `replay-viewer-input` schema closed |
| 17 | Web application | LOW | Confirmed | Report dimensions are fixed |

## 4. Records

### 4.1 Economic Engine

| Field | Content |
| --- | --- |
| Existing implementation | `crates/economy-engine/src/lib.rs:248-321` (`step` runs START, collection, resolution, clearing, charges, supply check, digest in one pure call and returns the whole Turn); `actions.rs:4-30` (resolution loop, action fee), `actions.rs:58-123` (swap mutates state in-process); `shock.rs:29-49` (RAW shock mutates the pool quantity directly); `lib.rs:181-199` (shock applied inside START before observations); `lib.rs:230-244` (supply check includes pool cash); `lib.rs:136-160` (`emit`, `transfer`). |
| Required modification | A market seam at the swap and shock steps so settlement can be performed by a backend and applied to the Rust ledger afterwards. A resumable Turn so that a Turn can pause at an unresolved settlement. Native path preserved as the reference backend. |
| Reason | `step` takes immutable input and returns state and events only on success (`lib.rs:248`, `NATIVE_AMM_SPECIFICATION.md` arithmetic section). An asynchronous, fallible external settlement cannot occur inside it without splitting the function. Later actions in the same Turn depend on earlier fills (`actions.rs:8` loop order; `docs/integrations/uniswap/MARKET_BACKEND_INTERFACE.md:8`). |
| Compatibility risk | High. Every caller uses the monolithic entry: `crates/match-runner/src/play.rs:73-79`, the CLI (`crates/economy-engine/src/main.rs`), `tests/engine/step.test.cjs`, `tests/engine/retail-step.test.cjs`, the U1 oracle (`contracts/uniswap-v4/oracle/src/settlement.rs:185` per `UNISWAP_HANDOFF.md`). The existing `step` must stay usable for these callers (`MARKET_BACKEND_INTERFACE.md:9`). Event order and sequence numbers are frozen behaviour (`docs/normative/B05_EVENT_ORDER_VECTORS.md`). |
| Frozen-interface impact | `step` request and result shape, event payloads, state digest and the closed `game-state` schema must not change. A pending-settlement state cannot be written into `game-state` (closed). It must live in internal runner records (`MARKET_BACKEND_INTERFACE.md:10`). |
| Required regression tests | Full engine fixtures (`fixtures/engine/cases.json` via `tests/engine/step.test.cjs`); retail step tests; `economy-engine/tests/retail.rs`, `priority_shift.rs`; B05 event-order vectors; supply conservation each Turn; bit-identical trace for a native run before and after the refactor (golden Match). New: split-phase run equals monolithic run; preview step has zero chain writes. |
| Existing evidence applicable? | Yes for the native path if the refactor is behaviour-preserving and proven by golden equality. No for contract-backed runs: engine fixtures say nothing about contract settlement. |
| Damage | **HIGH** |
| Label | Confirmed source-level impact (`lib.rs:248-321`, `actions.rs:58-123`, `shock.rs:29-49`) |

### 4.2 Native AMM

| Field | Content |
| --- | --- |
| Existing implementation | Settlement oracle: `crates/economy-engine/src/actions.rs:58-123`. Agent quote copy: `crates/native-agent/src/wave3/amm.rs:9-122`, constants `wave3/rules.rs:89-98`. Verifier copy: `crates/verifier/src/replay/settlement.rs:165-224`. Ruleset pool bounds: `crates/shared-schema/src/ruleset.rs:40-65`. |
| Required modification | None to the curve. If the engine seam is extracted, the swap quote must become a pure function usable as `NativeAmm` and as the expected-result source for the contract backend (`MARKET_BACKEND_INTERFACE.md:3,67`). |
| Reason | The native AMM is the reference the hook is compared with (`UNISWAP_HANDOFF.md` design decision 1). The three Rust copies are intentionally separate (verifier independence). |
| Compatibility risk | Medium. A refactor of `Engine::swap` risks reordering the guard chain (fee, params, cap, balance, zero output, output cap, bounds, slippage), which is the rejection precedence (`NATIVE_AMM_SPECIFICATION.md`, rejection table). The three copies currently agree; an edit to one without the others would create a divergence the differential tests must catch. |
| Frozen-interface impact | None, provided the arithmetic and precedence are unchanged. Any impact-limit enforcement would be a Ruleset amendment (`P20_PRICE_IMPACT_ENFORCEMENT_GAP.md`). |
| Required regression tests | Quote vectors (`crates/native-agent/tests/wave3_core.rs`, `wave3_book.rs`); `economy-engine/tests/retail.rs:447`; engine/verifier differential; boundary cases on both reserve legs; precedence pairs (**exhaustive coverage UNVERIFIED**, `NATIVE_AMM_SPECIFICATION.md` ambiguities). |
| Existing evidence applicable? | Yes, unchanged. This is the strongest existing evidence. It does not extend to the contract. |
| Damage | **MEDIUM** (LOW if left untouched and the backend wraps it) |
| Label | Confirmed source-level impact (`actions.rs:58-123`, `settlement.rs:165-224`, `rules.rs:89-98`) |

### 4.3 Agent policies

| Field | Content |
| --- | --- |
| Existing implementation | `crates/native-agent/src/wave3/policies.rs` (e.g. lines 128, 197, 209, 252), `book.rs:151-306` (`quote_sell`, `quote_buy`, `sell`, `buy` emit `swap` intents with `minOut`), `merchant.rs:381`, `dispatch.rs:85` (`swapToleranceBps: 200`), `rules.rs:89-98` (P20 pool caps and bounds copied as constants). |
| Required modification | None. Policies plan from the observation and emit the existing exact-input `swap { pool, direction, amountIn, minOut }` intent. |
| Reason | The intent shape is unchanged (`MARKET_BACKEND_INTERFACE.md:5-7`). Padded target buys remain exact-input with `minOut`; exact-output is an optional contract extension, not an agent action (`UNISWAP_HANDOFF.md`, owner clarifications). |
| Compatibility risk | Low if the contract matches native exactly. Policies assume same-Turn proceeds are conditional and purchases are unconfirmed (`book.rs` header lines 7-8, 43-49), which tolerates settlement latency inside resolution but assumes the engine posts results before the Turn ends. Policies hard-code P20 constants (`rules.rs:89-98`), which would silently disagree with a hook built with different constants (the hook also hard-codes them: `contracts/uniswap-v4/src/AgentCapitalMarketHook.sol:349-356`). |
| Frozen-interface impact | None. Runtime intent schema is frozen and unchanged. |
| Required regression tests | `wave3_core`, `wave3_book`; a contract-parity test that policy quotes equal hook outputs on the policy-generated population; a test that a policy never sees a wallet, receipt or signer (observation contents only). |
| Existing evidence applicable? | Yes for policy behaviour under native settlement. Under contract settlement, applicable only to the extent of proven parity. |
| Damage | **LOW** |
| Label | Confirmed source-level impact (no chain dependency in `crates/native-agent/src`; constants at `rules.rs:89-98`; hook constants at `AgentCapitalMarketHook.sol:349-356`) |

### 4.4 Agent Runtime

| Field | Content |
| --- | --- |
| Existing implementation | `crates/agent-runtime/src/lib.rs:262-290` (observation delivery, digest), `lib.rs:384-407` (collection ACK reports collection only), `process.rs:57-98` (host process management). A case-sensitive search of `crates/agent-runtime/src` for `swap` found no match. |
| Required modification | None. Agents receive no wallet credentials, signer, receipts or chain tool (`MARKET_BACKEND_INTERFACE.md:7`; `ECONOMIC_LEDGER_CUSTODY_DESIGN.md:69`). |
| Reason | The runtime is protocol-agnostic with respect to the market. The ACK means "collected", not "settled" (`lib.rs:384-407`). |
| Compatibility risk | None in code. The constraint is operational: the process environment given to an Agent must not expose keys or RPC endpoints. The host adapter is outside this crate. **Enforcement UNVERIFIED.** |
| Frozen-interface impact | None. |
| Required regression tests | Existing `tests/runtime/runtime.test.mjs` and `native-agent/tests/process.rs`. New: a test that the spawned process environment and arguments contain no chain credentials (belongs with the host adapter). The known sandbox-only failure of `dropping_the_handle_kills_the_child` (`UNISWAP_HANDOFF.md` known issues) is out of scope. |
| Existing evidence applicable? | Yes, fully. |
| Damage | **NONE** |
| Label | Confirmed source-level impact (absence of AMM references in `crates/agent-runtime/src`; `lib.rs:384-407`) |

### 4.5 Observations

| Field | Content |
| --- | --- |
| Existing implementation | Engine issues `OBSERVATION_ISSUED` at SNAPSHOT with `pools` taken from engine state (`economy-engine/src/lib.rs:199-225`, shock applied before at `lib.rs:181-190`); runner rebuilds observations and cross-checks digests (`match-runner/src/play.rs:228-266`, `state.rs:56-66` applies the prior pools plus the START shock); retail projection `match-runner/src/state/retail.rs`; `economy-engine/src/retail/observation.rs`; verifier rebuild `verifier/src/replay.rs:337-364`; agent parse `native-agent/src/wave3/obs.rs:104-307`. |
| Required modification | Observation pools must be the Rust projection of the applied market state, identical to what the native backend would have produced. The START shock must be applied (and its chain operation confirmed) before observations are issued. The dry preview step (`play.rs:236`) must be a pure native projection with no chain writes (`MARKET_BACKEND_INTERFACE.md:9`). |
| Reason | The digest chain depends on pools being exact at SNAPSHOT. A chain-originated read must not enter an observation unless it equals the Rust projection. Chain I/O now sits between START and SNAPSHOT. |
| Compatibility risk | Medium. The runner currently calls `step` twice per Turn (dry then real, `play.rs:236,305`) and asserts equal digests (`play.rs:307-310`). A real chain shock between them would break the dry-equals-real invariant unless the dry run is projected. |
| Frozen-interface impact | Observation schema and digest preimages are frozen (B0). Nothing may be added (no reserve revision, no block number). |
| Required regression tests | `match-runner/src/observation_agreement.rs` four-way capture; B06 observation vectors; `crates/economy-engine/tests/retail.rs:353`; verifier `OBSERVATION_MISMATCH` tamper tests; new: observation after a chain-applied zero-realized shock equals native; observation unchanged when the chain is unavailable but the shock is unscheduled. |
| Existing evidence applicable? | Yes for native. A contract-backed Turn needs the same digests from the same state, so existing vectors remain the oracle. |
| Damage | **MEDIUM** |
| Label | Confirmed source-level impact (`lib.rs:181-199`, `play.rs:236,305-310`, `state.rs:61-64`) |

### 4.6 Economic event schemas

| Field | Content |
| --- | --- |
| Existing implementation | `schemas/retail/event.schema.json` (`SWAP_EXECUTED` at line 638 and `SHOCK_APPLIED` at line 135, closed payloads, `additionalProperties: false`), `schemas/event.schema.json`, `schemas/retail/match-trace.schema.json`; B05 vectors. |
| Required modification | None. Chain facts (transaction hash, block, logs) stay in internal evidence outside the event stream (`MARKET_BACKEND_INTERFACE.md:10`). |
| Reason | `SWAP_EXECUTED` carries `previousReserves`, `newReserves`, amounts; nothing there needs a chain field for economic replay. Adding fields is a frozen-schema change. |
| Compatibility risk | Low if unchanged. The risk is pressure to add proof fields to events: that would break the B0 hashes and every consumer. |
| Frozen-interface impact | Any addition requires review. This record recommends none. |
| Required regression tests | Schema tests (`tests/schema/*`), B0 freeze script `docs/normative/verify_b0_freeze.sh`, valid/invalid retail fixtures. |
| Existing evidence applicable? | Yes. |
| Damage | **LOW** |
| Label | Confirmed source-level impact (`event.schema.json:135,638`; closed payload objects) |

### 4.7 Production

| Field | Content |
| --- | --- |
| Existing implementation | `crates/economy-engine/src/production.rs:13-99` (`produce` consumes Seat RAW/PART inventory at `:37-58`, `complete_jobs` at `:73`), verifier `replay/settlement.rs:121-163`. A search of `economy-engine/src/production.rs` for `pools` found no match. |
| Required modification | None in logic. |
| Reason | Production touches Seat inventory and cash sinks only. Inputs bought by a swap in the same Turn must be settled and applied before a later `produce` can use them: a sequencing constraint on the engine, not on this module (`actions.rs:14-20` resolves intents in order). |
| Compatibility risk | Low. The risk is an engine that defers swap application while still resolving `produce`, which would consume inventory that does not yet exist. |
| Frozen-interface impact | None. |
| Required regression tests | Engine production tests, `priority_shift.rs`; new: swap followed by dependent `produce` in the same Turn, settled via the contract backend, equals native. |
| Existing evidence applicable? | Yes. |
| Damage | **LOW** |
| Label | Confirmed source-level impact for "no pool reference" (`production.rs`); ordering coupling is an architectural estimate |

### 4.8 Manufacturing

| Field | Content |
| --- | --- |
| Existing implementation | The Manufacturer role in `production.rs` (RAW and PART inputs, PART output, completion at `:73-99`); PART pool bounds in `shared-schema/src/ruleset.rs:40-65`; B01 (`docs/normative/B01_POOL_BOUNDS.md`: PART cash 10,800,000-172,800,000 mGC). |
| Required modification | None to Manufacturing logic. The PART market is a separate pool with its own reserve book, bounds and caps in the hook (`AgentCapitalMarketHook.sol:354`). |
| Reason | The role consumes RAW and PART and produces PART. Its only coupling to the AMM is through Seat inventory and the PART pool. |
| Compatibility risk | Low. The PART pool bounds were revised under P20 (historical Python 13,500,000-216,000,000 versus live Rust 10,800,000-172,800,000, `NATIVE_AMM_SPECIFICATION.md`); a contract built from the wrong table would reject or admit different fills. The hook's PART limits match the Rust live values (checked by reading both). |
| Frozen-interface impact | None. |
| Required regression tests | PART boundary tests (`economy-engine/tests/retail.rs:447`); hook parity on PART; production chain test as in 4.7. |
| Existing evidence applicable? | Yes. |
| Damage | **LOW** |
| Label | Confirmed source-level impact for "no pool reference"; the PART-limit risk is an architectural estimate |

### 4.9 Retail

| Field | Content |
| --- | --- |
| Existing implementation | `crates/economy-engine/src/retail.rs`, `retail/clearing.rs`, `retail/outlets.rs`, `retail/observation.rs`; verifier `replay/retail.rs`, `replay/retail/clearing.rs`; genesis sink `GENESIS_PART` in terminal balances (`match-runner/src/play.rs:340-347`). A search of `retail/*.rs` for `pools` found no match, only `retail.rs:82,99` genesis validation. |
| Required modification | None to retail clearing. Retail wallets, goods and outlets remain in the Rust ledger (`ECONOMIC_LEDGER_CUSTODY_DESIGN.md:12,40`). |
| Reason | Retail trades GOODS for customer wallet cash. GOODS is not an AMM asset. |
| Compatibility risk | Low. The inert `GENESIS_PART` sink (10,800,000 mGC) must not be misread as a pool reserve or token: a chain supply equation that counts GC must include it as a Rust-side sink. Terminal balance keys (`rawPoolMgc`, `partPoolMgc`, `npcWallets`, `GENESIS_PART`) are fixed by `trace.rs:216-226`. |
| Frozen-interface impact | None. |
| Required regression tests | Retail integration tests, `tests/verifier` retail replay and tamper cases (T39 genesis sink), terminal supply check. New: chain GC supply equals expected supply including `GENESIS_PART`. |
| Existing evidence applicable? | Yes. |
| Damage | **LOW** |
| Label | Confirmed source-level impact for "no pool reference"; supply-equation risk is an architectural estimate |

### 4.10 NPC system

| Field | Content |
| --- | --- |
| Existing implementation | Legacy treasury clearing `economy-engine/src/market.rs:11-74`; retail customer clearing `retail/clearing.rs`; scenario regeneration `verifier/src/retail_scenario.rs`, `match-runner/src/retail_scenario.rs`. No pool references in `market.rs` or `retail/clearing.rs`. |
| Required modification | None. NPC wallets and treasury remain ledger entries (`ECONOMIC_LEDGER_CUSTODY_DESIGN.md:25`). |
| Reason | NPC activity does not touch the AMM. |
| Compatibility risk | None, provided no NPC balance is placed on-chain. |
| Frozen-interface impact | None. |
| Required regression tests | Existing NPC and retail suites. |
| Existing evidence applicable? | Yes. |
| Damage | **NONE** |
| Label | Confirmed source-level impact (absence of references in `market.rs`, `retail/clearing.rs`) |

### 4.11 Tournament scheduler

| Field | Content |
| --- | --- |
| Existing implementation | `crates/tournament-runner/src/schedule.rs`; `match-runner/src/tournament.rs:66-70` (attempts 1..=3 bound to the anchored schedule), `match-runner/src/season.rs`; verifier reconstruction `verifier/src/schedule.rs:106-168` (all attempts accounted, first valid accepted, manifest bound to Ruleset, runtime and seed). |
| Required modification | Each match attempt needs its own market domain: a fresh deployment or domain, seed and registry, torn down or fenced when the attempt ends or is voided (`ECONOMIC_LEDGER_CUSTODY_DESIGN.md:65`: a distinct attempt requires a fresh custody domain). The schedule, seeds and Seat mapping do not change. |
| Reason | Attempt cardinality multiplies deployments (198 or 144 matches per `PROJECT_SPECIFICATION.md` fallbacks, up to 3 attempts each). **Deployment cost and time: UNVERIFIED** (no measurement exists). |
| Compatibility risk | Medium. Voided attempts may leave consumed operations on a chain that must be accounted (a voided native trace has no `MATCH_END`: `trace.rs:83`). The match manifest is closed (`schemas/retail/match-manifest.schema.json:75`), so the domain cannot be added to it. Match concurrency (below) multiplies key and nonce management. |
| Frozen-interface impact | Match manifest, schedule manifest and season manifest unchanged. The domain binding must live in a side-car (review required if it is to be committed). |
| Required regression tests | `tests/scheduler/scheduler.test.mjs`, `lifecycle-cases.json`; verifier schedule tests (`WRONG_SCHEDULE`, `UNACCOUNTED_INFRASTRUCTURE_RETRY`); new: a voided contract-backed attempt followed by a retry uses a new domain and cannot reuse the old one's consumed keys. |
| Existing evidence applicable? | Schedule and seed evidence: yes. Per-match execution evidence: no, new. |
| Damage | **MEDIUM** |
| Label | Architectural estimate (anchors confirmed at `tournament.rs:69`, `schedule.rs:126-137`, `match-manifest.schema.json:75`) |

### 4.12 Registry contract (`contracts/src`)

| Field | Content |
| --- | --- |
| Existing implementation | `contracts/src/TournamentRegistry.sol` (season lifecycle; `commitQualification` at `:253-276`, `commitResults` at `:288-300` commit evidence-manifest digests); tests in `contracts/test/*.t.sol`. A search for `uniswap` in `contracts/src` found no match. |
| Required modification | None. The market contracts are deployed per match attempt on a separate chain or instance and are tied to a season only through files named in the evidence manifest, whose digest the registry already commits. |
| Reason | The registry does not know about markets. |
| Compatibility risk | None in code. A conceptual risk: the registry's chain and the market's chain differ (a local EVM for U1). The season commitment binds `chainId` and `registryAddress` (`docs/SCHEMAS_AND_INTERFACES.md` section 2 commitments); the market chain ID must not be confused with it. |
| Frozen-interface impact | None. |
| Required regression tests | Existing registry tests (`Authority`, `Registration`, `FreezeAndSeed`, `CommitmentsAndCancellation`, fuzz and invariants). |
| Existing evidence applicable? | Yes, fully. |
| Damage | **NONE** |
| Label | Confirmed source-level impact (no reference; `TournamentRegistry.sol:253-300`) |

### 4.13 Coordinator

| Field | Content |
| --- | --- |
| Existing implementation | `crates/match-runner/src/coordinator.rs`: `Adapter` trait (`:37-52`, `execute`, `replay`, `void_attempt`, `recover`), `workers` 1..=2 (`:76`), run loop (`:105-163`), reconcile (`:165-192`), per-attempt reservations (`:386`); durable markers `coordinator/storage.rs`; native adapter `coordinator/native.rs`; per-attempt evidence `evidence.rs:145-170`. |
| Required modification | A market journal alongside the attempt record with states not submitted, submitted-unknown, confirmed-success, confirmed-failed, applied, released (`UNISWAP_HANDOFF.md`, owner interim review; `ECONOMIC_LEDGER_CUSTODY_DESIGN.md:52-58`). Recovery must consult the chain by operation ID and never resubmit a confirmed swap. Never release input on an RPC timeout. Extra evidence files per attempt. |
| Reason | The coordinator's markers cover attempt evidence, replay and admission, not external side effects (`ECONOMIC_LEDGER_CUSTODY_DESIGN.md:60`). A crash between "mined" and "applied" is a new failure window. The existing `recover` hook returns an optional candidate (`coordinator.rs:46`), which does not model partial Turns. |
| Compatibility risk | High. Native evidence is produced after a completed in-memory match. A paused match with an outstanding on-chain operation is a state the coordinator does not represent. Exactly-once application needs crash tests the coordinator does not have for external effects. |
| Frozen-interface impact | Evidence file set per attempt (`evidence.rs:145-160`) is listed in the evidence manifest, which is closed for new kinds but not for new paths. Anything adding to the manifest schema needs review. |
| Required regression tests | `crates/match-runner/tests/*`, `tests/match-runner/coordinator/*`, `tests/match-runner/schema-check.mjs`; new: interrupt before send, after broadcast, after mining and after apply, recovering a single chain swap and a single ledger application (`MARKET_BACKEND_INTERFACE.md:85`); duplicate-operation refusal; quarantine on unexplained revert. |
| Existing evidence applicable? | Native coordinator evidence: yes. No evidence exists for contract-backed recovery. |
| Damage | **HIGH** |
| Label | Confirmed source-level impact for the interface and bounds (`coordinator.rs:37-52,76`); the journal design is an architectural estimate (prospective in `ECONOMIC_LEDGER_CUSTODY_DESIGN.md:60`) |

### 4.14 Independent verifier

| Field | Content |
| --- | --- |
| Existing implementation | `crates/verifier/src/lib.rs:52-97` (entry point, report; `execution` fixed at `:78`; trusted facts `:84-95`), `evidence.rs:68-244` (anchored bundle verification), `replay.rs:127-160` (Turn loop), `replay/settlement.rs:73-224` (resolution, swap), `replay/retail.rs:234-269` (shock), `trace.rs:143-226` (event matching, terminal balances), `schedule.rs:106-168`, `lifecycle.rs`; dependency rule `Cargo.toml:7-11`, `tests/verifier/dependencies.test.cjs:24`. |
| Required modification | A new, separate evidence class for chain-backed execution: identity recomputation, code identity, independent state reconstruction, schedule completeness, reconciliation. A new report section distinct from the frozen `execution` constant. Existing replay logic is left intact. Details in `UNISWAP_VERIFIER_MIGRATION_PLAN.md`. |
| Reason | The verifier has no concept of chain state: pools are two integers in a struct (`replay.rs:83-92`); the only chain facts it reads are registry commitments (`evidence.rs:68-126`). It reports `EXECUTION_NOT_VERIFIED` unconditionally. With a contract backend, the native replay still passes even if the contract diverged, because the trace is produced by Rust. Replay alone therefore cannot detect contract divergence, suppressed shocks or extra settlements. |
| Compatibility risk | Critical. (1) Omission downgrade: a bundle without chain evidence is accepted as native. (2) New dependencies for Keccak, ABI and an EVM risk the independence rule; the producer-side oracle crate imports `economy-engine` and cannot be reused (`contracts/uniswap-v4/oracle/Cargo.toml`). (3) The report's `execution` is a schema constant; `externalReferences.kind` is a closed enum (`schemas/common.schema.json:812-848`). (4) The Match manifest is closed, so the contract-backed declaration cannot live there. |
| Frozen-interface impact | Report schema, evidence manifest `externalReferences` kinds, match manifest: review required for any change. Side-car file plus an out-of-band anchor (precedent `lib.rs:34-43`) avoids a change but still needs a rule that makes the file mandatory. |
| Required regression tests | All existing verifier tests and the 42-case tamper catalogue (`INDEPENDENT_VERIFIER_DESIGN_REV4.md` section 4) unchanged; dependency test; new tamper cases C1-C20 and the staged gates (`UNISWAP_VERIFIER_MIGRATION_PLAN.md` sections 7 and 10). |
| Existing evidence applicable? | Native replay verdicts: yes, unchanged. They say nothing about contract execution. |
| Damage | **CRITICAL** |
| Label | Confirmed source-level impact (`lib.rs:78`, `replay.rs:83-92`, `trace.rs:143-168`, `Cargo.toml:7-11`, `verification-report.schema.json:48`) |

### 4.15 Calibration

| Field | Content |
| --- | --- |
| Existing implementation | `crates/shared-schema/src/calibration.rs:54-66` (report bound to Ruleset and runtime configuration), `calibration/evidence.rs`; verifier binding `evidence.rs:142,154-160` and `verify_retail_calibration` (`evidence.rs:388-403`, which fails closed for retail evidence gates); offline calibration `crates/match-runner/src/offline.rs` (executes the native engine), offline evidence excluded from tournament bundles (`evidence.rs:77-78`); exploit suite `docs/CALIBRATION_SPECIFICATION.md:69,106-108` (swap-only sequences must never profit). |
| Required modification | None required for U1. Calibration is native. A contract-backed ranked run needs its own statement of what calibration applies. |
| Reason | The calibration binding is to the Ruleset digest and runtime configuration, neither of which names a market backend. The hook hard-codes limits and shock constants independent of the Ruleset (`AgentCapitalMarketHook.sol:87-88,208,349-356`), so a recalibrated Ruleset would not reach the contract. P20 is uncalibrated; nothing is claimed. |
| Compatibility risk | Medium. Reusing a native calibration report as evidence for a contract run would be a false inference unless parity is established on the calibrated population. The absence of price-impact enforcement is untouched. |
| Frozen-interface impact | Calibration report schema is frozen (B0). No change. |
| Required regression tests | Existing calibration and offline tests (`tests/verifier/offline-calibration.test.cjs`, `crates/shared-schema/tests/retail_contract.rs`); new: a Ruleset-to-contract constants consistency test; contract-backed run labelled with the calibration status of the Ruleset it executed. |
| Existing evidence applicable? | For native economy behaviour: yes, as it stands (P20 NOT calibrated). For contract behaviour: no. |
| Damage | **MEDIUM** |
| Label | Architectural estimate (anchors confirmed at `evidence.rs:142,154-160`, `AgentCapitalMarketHook.sol:349-356`) |

### 4.16 Replay exporter

| Field | Content |
| --- | --- |
| Existing implementation | `crates/match-runner/src/replay.rs:18-52` (`to_replay` builds `replay-viewer-input` from the trace and the verifier report), `:54-108` (`financial_updates` reads `LEDGER_TRANSFER` and `INTENT_COLLECTED`, cross-checks terminal balances), `replay/retail.rs`. |
| Required modification | None if events are unchanged. The exporter consumes only canonical events and the report. |
| Reason | Chain evidence is not in the replay document, and the document is closed. |
| Compatibility risk | Low. A contract-backed match would produce the same event stream and the same viewer input; the viewer cannot tell it apart, which is a display-honesty issue rather than a functional one (see 4.17). |
| Frozen-interface impact | `replay-viewer-input` schema is closed and frozen; adding provenance requires review. |
| Required regression tests | `crates/match-runner/src/retail_export_tests.rs`, `tests/viewer/*`, `tests/schema` viewer-input fixtures. |
| Existing evidence applicable? | Yes. |
| Damage | **LOW** |
| Label | Confirmed source-level impact (`replay.rs:18-108`) |

### 4.17 Web application

| Field | Content |
| --- | --- |
| Existing implementation | `apps/web/src/replay/player.ts:8-9` (viewer applies recorded payloads only), `:28-34` (`SWAP_EXECUTED` sets pool state from `newReserves`), `:60-64` (`SHOCK_APPLIED`), `replay/retail.ts:51` (verdict dimensions fixed), `replay/retail-schema.ts:7` (imports the closed report schema), `app/RetailPanels.tsx:211-226` (renders report and trusted facts). |
| Required modification | None for function. Optional later: a clear label that a match was contract-backed, which requires a report or replay schema addition and therefore review. |
| Reason | The viewer never computes settlement, so it is indifferent to the backend. |
| Compatibility risk | Low. Display risk: the viewer would present a contract-backed match identically to a native match, including `EXECUTION_NOT_VERIFIED`, with no statement of what the chain evidence did or did not establish. It must not imply contract execution was verified. |
| Frozen-interface impact | Report and viewer-input schemas are frozen. |
| Required regression tests | `tests/viewer/*` (retail, replay-core, browser). |
| Existing evidence applicable? | Yes. |
| Damage | **LOW** |
| Label | Confirmed source-level impact (`player.ts:8-9,28-34,60-64`; `retail.ts:51`) |

## 5. Cross-cutting risks (each tied to the records above)

| # | Risk | Records | Label |
| --- | --- | --- | --- |
| 1 | The monolithic `step` cannot interleave an asynchronous, fallible settlement. A split changes the engine's central control flow. | 4.1, 4.5, 4.13 | Confirmed (`lib.rs:248-321`) |
| 2 | The verifier cannot detect contract divergence; replay passes on a Rust-produced trace regardless. A missing chain-evidence file is indistinguishable from a native match. | 4.14 | Confirmed (`lib.rs:78`, `replay.rs:83-92`) |
| 3 | The hook duplicates limits and shock constants outside the Ruleset, has no reserve-revision binding and no scenario-schedule binding. The shock controller alone decides which shocks occur. | 4.2, 4.3, 4.15 | Confirmed (`AgentCapitalMarketHook.sol:87-88,188-224,349-356`; search for Merkle or schedule root: none) |
| 4 | The 1 GC action fee and `NO_FEE_CASH`/`INSUFFICIENT_BALANCE` exist only in a test harness. An EVM revert cannot keep the fee. The boundary to the Rust ledger is unbuilt. | 4.1, 4.13 | Confirmed (`UNISWAP_HANDOFF.md`, `test/GameLedgerBoundaryHarness.sol`) |
| 5 | A local chain is producer-controlled, so receipts and hashes are claims. | 4.14 | Architectural estimate |
| 6 | Custody model differs between design (vault and buffers) and contracts read (Seat accounts via router). Reconciliation rules depend on it. | 4.14, 4.13 | Confirmed in source (`AgentCapitalSwapRouter.sol:123-139`) against the design document; final choice **UNVERIFIED** |
| 7 | Price-impact limit 350 bps is declared and not enforced anywhere. The migration reproduces the gap; it is not a regression. | 4.2 | Confirmed (`P20_PRICE_IMPACT_ENFORCEMENT_GAP.md`) |
| 8 | Per-attempt deployments and voided attempts on a chain have no accounting in the scheduler or manifests. | 4.11 | Architectural estimate |

## 6. Evidence applicability summary

| Evidence | Applies to native path | Applies to contract-backed path |
| --- | --- | --- |
| Engine fixtures and B05/B06 vectors | Yes | Only as the oracle for what the contract must reproduce |
| Wave 3 quote vectors | Yes | Only as parity inputs |
| Independent verifier native replay verdicts | Yes | Establish that the Rust ledger is internally consistent; do not establish contract execution |
| Verifier tamper catalogue T1-T42 | Yes | Yes for the Rust half; no chain tamper coverage |
| U1 parity results (7,816 settlements, 444 shocks, `test-results/parity_summary.json`) | Not applicable | Evidence of contract-to-oracle parity on a generated population, against the engine's own `step` as oracle; the population is not tournament evidence |
| Calibration | P20 uncalibrated | Not applicable |
| Registry tests | Yes | Yes (no change) |
| Viewer tests | Yes | Yes (backend invisible) |

## 7. Open items requiring owner decision before any record above moves from estimate to confirmed

1. Final custody model (vault and buffers or Seat accounts).
2. Where pending settlement state lives (internal runner record is the only option consistent with the frozen `game-state`).
3. Side-car evidence plus out-of-band anchor, or a reviewed schema addition.
4. Whether the hook is to take its limits from the Ruleset or remain a build-time copy.
5. Whether the shock schedule is committed on-chain or only in evidence.
6. Cost and time budget for per-attempt deployments (no measurement exists).
