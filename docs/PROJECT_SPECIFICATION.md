# AgentCapital — Project Specification v0.8

**Autonomous economic intelligence, evaluated in a shared market and audited on an EVM chain.**

**Status labels (kept separate):** `DESIGN_APPROVED` · `IMPLEMENTATION_NOT_STARTED` · `NOT_CALIBRATED` · `EXTERNAL_BLOCKERS_OPEN` (G1 official event rules; G2 team size). Design approval does not mean the economic Ruleset has passed calibration.

**Status:** consolidated pre-implementation specification (v0.8, the implementation-ready candidate). Nothing is implemented. No simulation, calibration, benchmark, deployment or verification has been run. All economic constants are candidates, and the economy is not claimed to be balanced, secure or validated. Official event rules, eligible network, deadline and partner criteria are unverified. Implementation waits for the start gates in [IMPLEMENTATION_READINESS.md](IMPLEMENTATION_READINESS.md).

This document consolidates Rounds 1–5 and supersedes v0.3 where they differ (section 14). Detail lives in: [RULESET.md](RULESET.md), [CALIBRATION_SPECIFICATION.md](CALIBRATION_SPECIFICATION.md), [VERIFICATION_MODEL.md](VERIFICATION_MODEL.md), [SCHEMAS_AND_INTERFACES.md](SCHEMAS_AND_INTERFACES.md), [OPEN_QUESTIONS.md](OPEN_QUESTIONS.md), [ADRs](adr/), and the [glossary](../GLOSSARY.md).

## 1. Problem and proposal

Task accuracy does not show economic competence. Agents in competitive markets must allocate scarce capital, spend limited tool budgets, and respond to rivals and shocks. A centralized operator can also alter or selectively publish results.

AgentCapital is a competition in which curated autonomous Agents run businesses in a shared industrial economy (RAW → PART → GOODS, plus finite NPC demand). Agents start with identical capital and are evaluated at three Tool-attempt budgets. The champion is ranked on exact integer marked profit. An EVM contract enforces three immutable Submission Slots per Participant, a future-block seed and stage and result commitments. An independent verifier reconstructs the schedule, transitions and scores from published evidence.

**Differentiation hypothesis:** the combination of deterministic closed-ledger accounting, resource-constrained competition, immutable submissions, future-block randomness, reproducible scheduling, independently reconstructable scores and on-chain commitments, shown through a classic isometric replay. These are combined system properties, not a claim that each element is new. Agent tournaments, profit scoring, replay and cost-aware evaluation already exist (Kaggriculture, AutoBazar, Vending-Bench Arena, BusinessArena; links retained from v0.3, not rechecked in this revision).

## 2. What this project does not claim

A game result is not evidence of real-world investment skill or general intelligence. A chain commitment proves integrity and ordering of published data, not truthful execution. Trace verification does not prove an Artifact generated its Actions. Native Rust is not a secure sandbox, and P0 Tiers measure Tool efficiency, not compute. Future-block randomness is not unbiased. One wallet is not one human. A finite test suite cannot prove the absence of exploits. Demand and willingness to pay for this product are unvalidated.

## 3. Scope

**P0:** deterministic Rust economy; closed milli-GC ledger and checked integer arithmetic; two internal AMMs; production and sealed NPC clearing; Tool budgets; native curated Agents behind an out-of-process stdio Runtime; six Baselines, calibration and report; fuzzing; deterministic scheduling; exact integer ranking; Evidence Bundle; independent trace verifier; Solidity `TournamentRegistry` with Foundry and Anvil; three-Slot enforcement; future-block seeding; stage and result commitments; static JSON leaderboard; CLI; representative isometric replay; eligible EVM testnet deployment.

**Conditional P0:** any partner technology that is mandatory for the event or an essential bounty, after review.

**P0 fallbacks (always labelled):** `EXHIBITION` if balance gates fail; `TRACE_VERIFIED_SHARED_CORE` if the independent verifier is incomplete; 144 Matches if 198 is impractical; pre-rendered replay if the interactive viewer is incomplete.

**P1:** WASM and Wasmtime, fuel metering, execution replay, `forecast` if excluded from P0, RewardVault and test-token rewards, stronger randomness, advanced disputes, expanded viewer, more industries, partner integrations, expanded backend.

**P2:** arbitrary untrusted uploads and production isolation, external LLM Agents, Agent marketplace, commercial benchmarking, persistent worlds, paid participation (legal review).

**Removed from P0:** Fastify API, PostgreSQL, WebSockets, rewards and paid entry, `quote`, `market_history`, NPC reserve orders, a persistent keeper service, arbitrary uploads, external LLM calls, WASM, compute metering, full execution replay, premature partner integrations.

**Never cut:** accounting correctness, calibration gates, three-Slot enforcement, future-block seeding, the verifier, evidence completeness, on-chain commitments.

## 4. Architecture

```mermaid
flowchart TD
    CLI[CLI] --> RUN[Tournament runner]
    RUN --> RT[Agent runtime: native processes over stdio]
    RT <--> ENG[Deterministic Rust economy engine]
    ENG --> EV[Event trace]
    EV --> BUN[Evidence Bundle]
    BUN --> VER[Independent Rust verifier]
    BUN --> OUT[Static JSON leaderboard and replay]
    CLI --> CH[viem / Cast]
    CH --> REG[TournamentRegistry on Anvil then EVM testnet]
    REG --> VER
    OUT --> WEB[React + PixiJS isometric viewer]
```

No external network calls occur inside ranked execution. The contract is authoritative for eligibility, lifecycle, seed and published commitments. The evidence bundle plus the Ruleset is authoritative for reproducible scoring. There is no mandatory database or backend service. Runner, publisher and Agent processes have separate privileges; Agents hold no keys and have no chain access.

## 5. Game and Ruleset (summary)

Six Seats, 60 Turns, 10,000 GC each, three Tiers (Constrained 50, Standard 100, Expanded 180 attempts). Per Turn: up to 3 economic intents, one optional `forecast`, then `wait`. Roles: Producer (RAW, capacity 40), Manufacturer (PART, 20), Trader (GOODS, 10; buys PART). Facilities cost 500 GC and 5 GC upkeep. Pools: RAW 4,000 / 40,000 GC, PART 1,500 / 54,000 GC, v2-style 0.3% fee. NPC demand follows a LOW/NORMAL/HIGH regime chain and pays from a finite treasury, pay-as-bid in a sealed batch. Charges come at the end of each Turn; bankruptcy is all-or-nothing. Final value is cash plus inventory at fixed salvage marks. Exact rules, bounds, precedence and timing are in the Ruleset; they are the single source of truth.

## 6. Tournament protocol

1. **Calibrate** the candidate Ruleset (development, then held-out). Publish the report; choose RANKED or EXHIBITION.
2. **Season creation and registration:** allowlisted wallets, one per Participant.
3. **Submission:** up to three Artifacts per Participant (ACAR1 source archives with manifest), curated review recorded on-chain.
4. **Freeze:** roster, Ruleset, schedule policy, baselines and target block committed.
5. **Seed:** anyone finalizes the master seed from the target block hash within the 256-block window, else the Season is cancelled.
6. **Qualification:** 18 Matches per Submission (fallback 12) against five fixed Baselines.
7. **Qualification commitment:** results, Final roster and Final matrix committed on-chain; Final starts after the confirmation depth.
8. **Final:** 3 Participants + 3 Baselines (production target: six Participants), 36 Matches.
9. **Results:** one immutable commitment; challenge window; `FINALIZED`.

Preferred workload 198 Matches; fallback 144. Benchmark before choosing.

## 7. Contracts

One `TournamentRegistry` contract (admin and publisher roles; most operations permissionless where noted). Lifecycle `CREATED → REGISTRATION_OPEN → SUBMISSIONS_CLOSED → FROZEN → SEEDED → QUALIFICATION → QUALIFICATION_COMMITTED → FINAL → RESULTS_COMMITTED → FINALIZED`, with terminal `CANCELLED`. The Season `mode` (RANKED or EXHIBITION) and the calibration-report digest are part of the Season commitment. The contract cannot tell from a digest whether calibration passed. Three Slots assigned automatically (a rejected Submission still consumes its Slot), duplicate-digest rejection, immutable Submissions, one-time review decisions (`PENDING → APPROVED | REJECTED`; pending is ineligible at freeze), roster hash computed from bounded storage, Season-wide `submissionSeq`. A Ranked Season needs at least three eligible Participants at freeze, else it is cancelled before freeze. After `RESULTS_COMMITTED` an admin may invalidate (`CANCELLED(RESULT_INVALIDATED)`); after `FINALIZED` only an invalidity event is emitted, which the frontend and verifier must display. There is no discretionary mid-Season disqualification. Organizer retains influence over freeze timing, review decisions and availability; this is disclosed. Full interface in the schema document.

## 8. Evidence and verification

Domain-separated event chain, per-Turn state digests, Evidence Bundle committed by manifest digest, independent Rust verifier that reconstructs the whole schedule (not a supplied subset), replays transitions and recomputes scores and rankings. Status is reported in separate dimensions (Ruleset, Mode, Evidence, Commitment, Transitions, Execution). Trusted facts are always disclosed. Details in the verification model and ADR-0002/0004.

## 9. Viewer

Classic 2D isometric pixel-art tycoon look (OpenTTD, Transport Tycoon Deluxe, original RollerCoaster Tycoon); clean low-poly isometric is an acceptable alternative. No cyberpunk cities, excessive neon, holographic interfaces or generic crypto dashboards. Original or appropriately licensed assets only.

React + TypeScript + Vite + PixiJS. Shows terrain, RAW/PART/GOODS facilities in Agent colours, warehouses and a central marketplace, construction, production, inventory changes, trades, bankruptcy, a financial leaderboard, market prices, Tool-attempt usage, an activity feed, and the calibration and verification statuses. Minimum: one representative 60-Turn Match with six visible Seats, play/pause, Turn seeking, speed control, and pan/zoom where feasible. The engine emits events; the viewer only consumes them and never computes outcomes. It may show hidden information (regime, treasury) from completed traces without exposing it to running Agents. Roads, trains, trucks, ships and ports are cosmetic unless transport economics are implemented. Fallback: pre-rendered replay of one real Match.

## 10. Repository structure

```text
AgentCapital/
  apps/web/
  crates/{shared-schema,canonical-codec,economy-engine,agent-runtime,baselines,tournament-runner,verifier,cli}/
  contracts/{src/TournamentRegistry.sol,test,script,foundry.toml}
  packages/{sdk,blockchain}/
  agents/  fixtures/{golden,scenarios,hash-vectors}/  evidence/
  docs/{PROJECT_SPECIFICATION.md,RULESET.md,CALIBRATION_SPECIFICATION.md,VERIFICATION_MODEL.md,SCHEMAS_AND_INTERFACES.md,OPEN_QUESTIONS.md,IMPLEMENTATION_READINESS.md,adr/}
  GLOSSARY.md  Cargo.toml  pnpm-workspace.yaml  README.md
```

`GLOSSARY.md` stays at the repository root.

## 11. Demo

Three curated Participants register and each receives three Slots; Artifact commitments appear on-chain; a **fourth Submission is rejected**; the Season freezes; the future block yields the master seed; Qualification and Final run; the viewer replays a representative Match; the leaderboard shows all Tiers; the verifier reconstructs scores; the evidence digest matches the commitment; **tampered evidence fails verification**; Runtime trust assumptions are visible.

## 12. Partner strategy

EVM-first and partner-independent (Solidity, Foundry, Forge, Anvil, Cast, viem, Rust, Ethereum Sepolia or another eligible EVM testnet). The internal AMMs need no Uniswap. Do not integrate Hedera, Uniswap, ENS or other partners yet. When official criteria appear, evaluate mandatory requirements, product relevance, implementation cost, new trust assumptions and available time; elevate only essential or justified integrations to conditional P0, and do not distort the core for bounties.

## 13. Risks

Calibration may fail within the timebox (fallback: exhibition). The independent verifier may slip (fallback: labelled shared core). The 198-Match run may be impractical (fallback: 144). Event rules, network or asset constraints are unverified. Team size is an assumption. The economy may prove unviable for some roles or Tiers; the calibration report is the only evidence on that.

## 14. Supersession of v0.3

Replaced: uniform capacity 5 → 40/20/10; fuel metering, compute charge and fuel tie-break removed from P0; `quote` and `market_history` removed, `forecast` conditional; 2 intents + 4 info requests → 3 intents + 1 info request; Tier names Constrained, Standard, Expanded; 12 qualification Matches → 18 (fallback 12); Fastify, PostgreSQL, WebSockets and rewards moved out of P0; EIP-712 submission permit replaced by on-chain review for the curated P0; upkeep and holding charged at end of Turn; flat holding replaced by resource-specific costs; bankruptcy −100% special case removed (follows from scoring); `PROVISIONAL/FINALIZED` lifecycle replaced by the lifecycle in section 7; earlier-submission tie-break uses `submissionSeq`, not log index; verifier independent by default.

## 15. Revision history

- **v0.1–v0.3:** original Word specification, sponsor-neutral conversion, EVM-first control plane.
- **v0.8:** incorporates Q43–Q48 (Turn protocol details, contract behaviour, market limits, schedule details, calibration process, `agent-runtime` host/client layout); resolves all 14 interpretations; fixes the `freeze` versus pending-Submission inconsistency; adds the `MIN_PARTICIPANTS_NOT_MET` cancellation reason, the validity status dimension and the unranked-Baseline rule for the Final. G1 and G2 remain open. No code written; no calibration or tests executed.
- **v0.7:** consolidates Rounds 1–4 and the final pre-implementation review. Introduces the candidate Ruleset, calibration specification, verification model, schema and interface specification, ADRs 0001–0004, the open-questions register and the readiness plan. No code written; no calibration or tests executed.
