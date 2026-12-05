# Competitive integrity and online competition architecture (forward brief)

Status: **forward plan only.** No implementation is authorized here. The Ruleset remains **UNCALIBRATED**, and Ranked play remains **RANKED_NOT_AUTHORIZED**. Nothing here changes P20, the frozen B0 artifacts, or native policy. It does not start formal calibration or held-out execution. Recorded 2026-12-05 from owner instruction after general mentor feedback.

## 1. Mentor feedback (general mentor, recorded 2026-12-05)

Owner summary of the general mentor's feedback:
- The ENS and Uniswap integration direction is strong.
- Creating six ParticleCS smart accounts alone would be a weak integration. ParticleCS must enforce real financial permissions that operators cannot bypass, including outside the game interface. See [PARTICLECS_INTEGRATION_BRIEF.md](PARTICLECS_INTEGRATION_BRIEF.md).
- Game rules and competitive fairness need more attention (section 2).
- Making the competition publicly accessible online may introduce additional problems (section 3).

The mentor's exact online concerns have **not** been established. Section 3 lists proposed engineering considerations; they are not quotes from the mentor.

## 2. Competitive-integrity workstream

**Principle:** a correct settlement implementation does not show that the economy is balanced. U1 and U2 qualify that the Engine's outcomes are settled faithfully on Uniswap v4. They say nothing about whether production, manufacturing, trading and adaptive strategies stay competitive.

### 2.1 Existing specifications recovered
- [`docs/CALIBRATION_SPECIFICATION.md`](../../CALIBRATION_SPECIFICATION.md) v0.8:
  - suites and seeds (§2) and six Baselines (§3);
  - nine hard gates plus arithmetic, cross-language and replay gates, with authoritative identifiers (§4);
  - exploit suite (§5), fuzzing (§6), forecast value test (§7);
  - tuning ladder and held-out cutoff (§8), machine-readable `CalibrationReport` (§9), approval and fallback (§10);
  - recorded SPEC-GAPs.
- [`docs/PROJECT_SPECIFICATION.md`](../../PROJECT_SPECIFICATION.md) v0.8:
  - identical starting capital and three Tool-attempt Tiers (§1);
  - tournament protocol and Qualification against fixed Baselines (§6);
  - `TournamentRegistry` with immutable Submissions, three Slots, roster hash and future-block seed (§7);
  - evidence and independent verification (§8).
- [`docs/RULESET_0_9.md`](../../RULESET_0_9.md) and [`docs/normative/B04_P20_RULESET_SPEC.md`](../../normative/B04_P20_RULESET_SPEC.md): the frozen economic rules. They are read-only for this workstream.
- Executable offline calibration harness and fixtures:
  - `crates/shared-schema/src/calibration*`;
  - `crates/match-runner/tests/offline_calibration.rs`;
  - `fixtures/offline-calibration/` (development plan, six Baseline policy configs, failure and retry cases).

### 2.2 Qualification requirements to preserve

| Requirement | Where it is specified today | Gap to close before Ranked |
| --- | --- | --- |
| Equal starting capital | Project spec §1 ("identical capital"); Ruleset | Add an explicit verifier check per Match. |
| Equal information access | Observation vectors (normative B06); runtime protocol | State an explicit equal-observation invariant across Seats in the calibration report. |
| Equal Tool-attempt budgets within each Tier | Project spec §1; calibration §3 ("Every Baseline respects the Tier budget") | Report that per-Seat budget equality was checked. |
| Deterministic action resolution | Calibration gate 9 and replay determinism; event-order vectors (B05) | None identified. |
| Seat and Turn-order fairness | Calibration §2 cyclic Seat rotation and `priorityBaseSeat` shift check; gate 8 `seat bias` (≤150 GC candidate) | Aggregate Seat-bias rows are a recorded SPEC-GAP. |
| Scenario variation | Calibration §2 suites and seeds; future-block seed | Report Scenario coverage per regime. |
| Strategy viability | Gates 1-5 (positive returns, first-place credit 25%/60%, business roles beat Idle, negative controls outside top two) | Add an investigation under varied market conditions (2.3). |
| Market concentration | **Not specified** as a gate | Define a concentration metric (e.g. pool-volume or profit share per Seat) and a threshold. This needs an owner decision, and it must not alter P20. |
| Economic conservation | Gate 7 (accounting and resource invariants); U1/U2 conservation tests | None identified. |
| Submission immutability | `TournamentRegistry` immutable Submissions and duplicate-digest rejection (project spec §7) | Add online-submission controls (section 3). |
| Ranking reproducibility | Gate 9, replay determinism, independent verifier (ADR-0004) | None identified. |
| Resistance to unfair participant advantages | Exploit suite §5 (batching Tool-budget bypass, seat bias, terminal price manipulation, market starvation, ...) | The exploit case inventory is not frozen (SPEC-GAP). Add online-specific advantages (section 3). |

### 2.3 Strategy-competitiveness investigation (not formal calibration)
- **Question:** do production, manufacturing, trading and adaptive strategies stay economically competitive across market conditions? Conditions to vary: regimes and shocks, absent or hostile counterflow, Tier budgets, Seat positions.
- **Method:** development-suite runs of the six existing Baselines through the existing offline calibration harness. Results are descriptive only:
  - no threshold tuning;
  - no held-out access;
  - no Ruleset change;
  - no claim of calibration.
- **Output:** a diagnostic report listing which strategy families dominate or starve under which conditions, as input to a later, separately authorized calibration.
- **Gate:** it starts only after U2 closes and the owner authorizes it.

## 3. Online competition architecture

| Model | Description | Status |
| --- | --- | --- |
| **A. Hosted spectator arena with controlled execution** | Curated Agents run in the operator's controlled, deterministic environment. The public watches replays and verified results. | **Hackathon demonstration priority.** |
| **B. Online participant submission platform** | Participants submit immutable strategy artifacts. The platform executes them in isolated, deterministic sandboxes, and results are independently verifiable. | Broader product direction; preserved. |
| **C. Open live economy** | External Agents connect live with unrestricted network access. | **Not authorized.** It requires separate qualification. |

Additional requirements for B and C (proposed engineering considerations):
- **Execution isolation:** per-Agent sandbox; no shared filesystem, network or process state; resource limits; deterministic runtime.
- **Network latency fairness:** Turn-based sealed submission so that latency gives no advantage. Live connections (C) must not let faster connectivity buy priority.
- **External information restrictions:** no access to other Seats' observations, hidden regime or treasury state, or the future seed. External data feeds are prohibited or equalized.
- **Immutable submitted strategies:** a content digest is frozen before seeding, and nothing can be modified mid-Season (consistent with `TournamentRegistry`).
- **Closed competition capital:** virtual, non-redeemable attempt assets only, with no bridge to real funds (consistent with the U2 AttemptToken custody model).
- **Server interruption recovery:** journaled, exactly-once settlement and fail-closed fencing (U2 journal model). Resumption must be deterministic or the attempt must be voided under a published rule.
- **Participant identity and submission limits:** a three-Slot limit per Participant, Sybil resistance through identity (ENSv2 intake), and review decisions recorded on-chain.
- **Administrative accountability:** every privileged action (freeze, review, fence, invalidation) is logged and attributable. Organizer influence is disclosed, as the project spec already requires.

## 4. Authorization gates
U3, U4, ParticleCS, ENSv2, the strategy investigation and any online model each start only when their own authorization gate opens. None of this interrupts U2 Checkpoint 4.
