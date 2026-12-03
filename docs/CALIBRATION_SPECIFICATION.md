# Calibration Specification — v0.8

**Status:** specification only. **No calibration run, simulation or test has been executed.** Nothing here claims a threshold is achievable. All values are candidates. Terms follow [GLOSSARY.md](../GLOSSARY.md); constants follow [RULESET.md](RULESET.md).

## 1. Purpose

Decide, before a Season freezes, whether a candidate Ruleset is fit for a **Ranked** Season. Gates test the environment, not entrants. Idle may legitimately win an individual adverse Scenario, and idle behaviour is not taxed to force active strategies ahead.

## 2. Suites and seeds

| Suite | Scenarios per Tier | Tiers | Seat rotations | Matches |
|---|---:|---:|---:|---:|
| Development | 24 | 3 | 6 | 432 |
| Held-out | 60 | 3 | 6 | 1,080 |
| **Total** | | | | **1,512** (excluding tournaments, retries, fuzzing) |

- All six Baselines (Idle, BuyAndHold, Producer, Manufacturer, Trader, Adaptive) occupy Seats. The cyclic rotation places each Baseline in every Seat once per Scenario × Tier.
- **Scenario paths are shared across Tiers** (only the budget differs), so Tier comparisons are paired.
- Development, held-out, Qualification and Final seed sets are separate. Stage ids: 0 Qualification, 1 Final, 2 Calibration-Development, 3 Calibration-Held-out. The development master seed is `keccak256(abi.encode(CAL_DEV_DOMAIN, uint32 devEpoch))` and is stable across tuning iterations. The held-out master seed is `keccak256(abi.encode(CAL_HELDOUT_DOMAIN, rulesetCandidateSha256, uint32 heldoutEpoch))`, so every revised Ruleset gets a fresh held-out set. This is process control, not cryptographic secrecy, and changing the Ruleset digest must not become a way to search for favourable held-out seeds: the candidate digest and epoch are recorded **before** evaluation, and any revision after a failed held-out run needs a documented engineering justification. The report records `heldoutRunCount`, the epoch, and the development and held-out seed-set digests.
- Priority-shift check: with seat rotation and `priorityBaseSeat = 0`, a deterministic Baseline's result must equal the fixed-seat, shifted-`priorityBaseSeat` result. This is an engine invariant test, valid because P0 Baselines use no randomness.

## 3. Baselines

Exact algorithms and Artifact digests are **frozen before the held-out run**; they are written during development calibration.

| Baseline | Intended behaviour |
|---|---|
| Idle | Always `wait`. Reference return exactly 0%. |
| BuyAndHold | Buy RAW with GC once, hold, never produce. Negative control, **not** evidence of balance. |
| Producer | Build RAW facility; produce RAW and sell it to the RAW pool on a budget-aware cadence. |
| Manufacturer | Build PART facility; buy RAW, produce PART, sell PART to the PART pool. |
| Trader | Build GOODS facility; buy PART, produce GOODS, offer to NPC demand. |
| Adaptive | Integrated rule-based Agent; infers the regime from public NPC results and adjusts production and asks. |
| AdaptiveF | Calibration-only variant of Adaptive using `forecast`; used only for the paired forecast value test. It is not a seventh official Baseline, not a ranked Participant and never an official Final Seat. Adaptive and AdaptiveF are compared under equivalent Scenario, Tier and Seat conditions. |

Every Baseline respects the Tier budget and per-Turn caps and may use a cadence derived from its attempt budget. None uses randomness in P0; a separate Baseline RNG domain is reserved. Baseline behaviour depends on the other Seats, so results against fixed Baselines do not guarantee performance against unknown Participants.

## 4. Hard gates (all must pass)

1. At each Tier, at least two active Baselines have positive mean return.
2. At each Tier, at least two active Baselines obtain at least 25% first-place credit.
3. At each Tier, no Baseline obtains more than 60% first-place credit.
4. Across the aggregate suite, each business role (Producer, Manufacturer, Trader) has a strategy that beats Idle on average.
5. Idle and BuyAndHold are not in the top two across the aggregate suite.
6. The tested exploit suite finds no unintended repeatable exploit.
7. All accounting and resource invariants pass.
8. Seat bias is within tolerance.
9. Identical authoritative inputs give identical results.

Also required: arithmetic tests, cross-language hash vectors and replay determinism.

**First-place credit.** In a Match with *k* tied winners each gets credit `60/k` (integer; 60 is the least common multiple of 1..6). Share = total credit ÷ (60 × Match count), compared with thresholds by integer cross-multiplication. Winners are decided by marked profit.

**Seat bias.** For each Baseline and Tier, `seatDeviation(s) = mean profit at Seat s − that Baseline's overall mean profit`. Gate: `max |seatDeviation| <= 150 GC` (candidate), reported per Tier and in aggregate. Rotated Matches are not independent samples; **Scenario clusters are the sampling unit**.

**Confidence.** Report a seeded Scenario-level bootstrap (2,000 resamples) with 5th and 95th percentiles. Intervals are descriptive. At 60 Scenarios a 25% share has a standard error near 5.6 points, so gates use point estimates and the limitation is published.

## Required calibration gates (authoritative identifiers)

The identifiers below are the exact wire values for `gates[].name`. The nine hard gates and three additional tests in §4 apply to every Ranked candidate. The §7 forecast gate is required to pass when the bound Ruleset enables forecast. A failed forecast test permits the feature to stay disabled.

| Identifier | Requirement | Pass criterion | Evidence |
|---|---|---|---|
| `positive mean return` | Ranked | At least two active Baselines have strictly positive mean return in each Tier. | `meanReturnByTier`, `perMatchReturns`, suite and Baseline identities. |
| `minimum first-place credit` | Ranked | At least two active Baselines have at least 25% first-place credit in each Tier. Split each Match's 60 credit units equally among the tied highest marked profits. | `firstPlaceCredit` (credit and Match count), `perMatchReturns[].profitMgc`, suite and Baseline identities. |
| `maximum first-place credit` | Ranked | Every Baseline has at most 60% first-place credit in each Tier. | Same credit and Match evidence as the minimum gate. |
| `business roles beat idle` | Ranked | Each of Producer, Manufacturer and Trader beats Idle on mean return across the aggregate suite. Idle is the zero-return reference. | `perMatchReturns`, `meanReturnByTier`, Idle digest in `calibrationBaselines`, role-to-Artifact identities. |
| `negative controls outside top two` | Ranked | Idle and BuyAndHold both finish outside the aggregate suite's top two. | `perMatchReturns`, aggregate rankings, Idle and BuyAndHold Artifact identities. |
| `exploit suite` | Ranked | The §5 tests find no unintended repeatable exploit. Swap-only sequences with no external change never yield positive net profit, and all GC and resource creation is authorized and logged. The 1,500 GC diagnostic triggers review. | Producer's gate outcome and §5 case results, profits and accounting records. |
| `accounting and resource invariants` | Ranked | All accounting and resource invariants pass, including the §2 priority-shift check. | `invariantViolations` must be empty. Check coverage, committed transitions and priority-shift comparison come from producer evidence. |
| `seat bias` | Ranked | Maximum absolute deviation from the Baseline's overall mean profit is at most the candidate 150 GC tolerance, with per-Tier and aggregate reporting. | `seatBiasMeasurements[].deviationMgc`, `perMatchReturns[].profitMgc`, Seat rotations and Scenario clusters. |
| `identical inputs give identical results` | Ranked | Repeated execution on identical authoritative inputs gives identical results. | Producer's gate outcome, input identities and result comparisons. |
| `arithmetic vectors` | Ranked | Required arithmetic tests pass. | Producer's gate outcome and arithmetic test results. |
| `cross-language hash vectors` | Ranked | Required cross-language implementations match the frozen hash vectors. | Producer's gate outcome and per-language vector results. |
| `replay determinism` | Ranked | Replay from authoritative inputs reproduces the original deterministic results. | Producer's gate outcome, replay inputs and original/replayed results. |
| `forecast value` | Forecast | On paired development runs under equivalent Scenario, Tier and Seat conditions, at least one Tier has mean AdaptiveF minus Adaptive marked profit of at least +100 GC and a strictly positive 5th-percentile bootstrap bound. | `calibrationBaselines` identifies AdaptiveF, `perMatchReturns` carries marked profits, and paired statistics and bootstrap results supply the bounds. The decision binds to `forecastEnabled`. |

**Mapping from the §4 hard gates (numbered 1–9) to identifiers.** This table adds no threshold or eligibility rule.

| §4 gate | Identifier |
|---:|---|
| 1 | positive mean return |
| 2 | minimum first-place credit |
| 3 | maximum first-place credit |
| 4 | business roles beat idle |
| 5 | negative controls outside top two |
| 6 | exploit suite |
| 7 | accounting and resource invariants |
| 8 | seat bias |
| 9 | identical inputs give identical results |
| "Also required" | arithmetic vectors; cross-language hash vectors; replay determinism |

Reporting and approval prerequisites in §§2, 8–10 also apply. The benchmark and fuzz targets in §6 do not add hard gate identifiers. In a completed passing report, every applicable gate occurs once, both suites have the prescribed Scenario, Tier and Seat rotation coverage, held-out execution is recorded, and the report and seed-set bindings agree. A failed applicable gate precludes a passing overall result, and an absent or unrun applicable gate leaves the result incomplete unless failure is already established. Unknown and duplicate identifiers are invalid.

### SPEC-GAP

- §4 does not explicitly define suite pooling, aggregate weighting or the top-two tie procedure. The semantic check uses the held-out acceptance run in §8 for the balance thresholds and requires evidence from both suites. The report can rule out a passing result when too few Baselines qualify under any assignment of the unresolved role identities. Individual role outcomes and aggregate ranking require the producer's declared outcomes.
- Revision 4 has no identity mapping from `baselineArtifactSha256` to the five ordinary Baseline roles and no explicit aggregate Seat-bias or ranking rows. Aggregate quantities can be derived from the Match rows where the policy defines the calculation.
- Revision 4 has no structured exploit results, check-coverage attestations, repeat-run or replay comparisons, arithmetic or cross-language results, forecast pair metadata, or bootstrap output. The producer's outcomes for these checks remain necessary. The report also does not authenticate seed-set files, artifact provenance, or the external approval prerequisites in §10. Off-chain approval requires that evidence independently of the report's status string.
- §5 lists required exploit categories without a frozen case inventory or a fully mechanical adjudication rule for every finding. §6 specifies fuzz and benchmark reporting without establishing further numeric rejection thresholds.

## 5. Exploit suite (categories, not results)

Classification: **(1)** riskless accounting or rounding exploit, **(2)** mispriced genesis conversion, **(3)** legitimate production involving capital, time and risk.

Tests: swap round trips and rounding; split versus combined swaps; zero-output swaps; reserve-limit behaviour; double offers and reservation; production capacity and input reuse; salvage hoarding and terminal purchases; terminal price manipulation; shock bounds; treasury exhaustion; bankruptcy farming; Tool-budget bypass by batching; seat bias; invalid protocol sequencing; unauthorized resource or GC creation; **market starvation and inadequate counterflow** (what happens to role strategies when other roles are absent or hostile).

Pass criteria: swap-only sequences never profit; every GC and resource creation is authorized and logged. The provisional **1,500 GC** greedy-loop profit for a genesis conversion is a **diagnostic threshold**: exceeding it triggers review, not automatic rejection, and the loop is evaluated with real capacity, demand and priority limits.

## 6. Fuzzing and benchmark

- **Fuzz:** target 10,000 deterministic randomized Matches in an **in-process** engine harness (random legal and illegal Actions, malformed messages, budget exhaustion, treasury exhaustion, bankrupt and inactive Agents, overflow boundaries, final valuation). A smaller separate end-to-end suite exercises real native subprocesses. The report states the number actually completed; unexecuted tests are never claimed.
- **Benchmark:** process startup, mean and worst Match duration, Tool volume, trace and bundle size (events, messages, failures, retries, Artifacts), verification time, memory, and a full 198-Match tournament run. The 198 or 144 schedule is chosen from measurements before freeze.

## 7. Forecast value test

Run paired AdaptiveF versus Adaptive on the development suite. Forecast stays in P0 only if the mean paired marked-profit difference is at least **+100 GC** and the 5th-percentile bootstrap bound is above 0 in at least one Tier. Fee and attempt costs are already in marked profit and are not subtracted again. The decision is frozen into the Ruleset (`forecastEnabled`) before the held-out run.

## 8. Tuning ladder and cutoff

Tune only in this order: (1) NPC quantity multiplier; (2) NPC willingness-to-pay shift; (3) recipe fees; (4) facility construction and upkeep; (5) pool depth; (6) Tier budgets; (7) starting capital. At most **six** development iterations. Record each change, Ruleset digest, justification and result. Freeze thresholds before the held-out run. Never tune thresholds after seeing held-out results. A failed held-out run requires a revised Ruleset and a fresh held-out set before another acceptance attempt.

**Day-3 cutoff** (under the seven-day assumption): at the end of the calibration timebox the candidate is either `CALIBRATION_PASSED` or the Season proceeds as `EXHIBITION`.

## 9. Report (`CalibrationReport`, machine-readable)

Ruleset digest; calibration epoch; development and held-out seed-set digests; parameter changes; Baseline Artifact digests; Runtime configuration; suite and Scenario identifiers; Tier identifiers; per-Match returns; mean return by Tier; first-place credit; bankruptcy rate; Tool usage; seat-bias measurements; treasury depletion statistics; invariant violations; tuning history; `heldoutRunCount`; per-gate status (**PASSED / FAILED / INCOMPLETE / NOT_RUN**); overall result. Failed, incomplete and not-run gates are kept distinct.

## 10. Approval and fallback

A Ruleset is eligible for a Ranked Season only if all nine gates pass, arithmetic tests, hash vectors and replay determinism pass, the scheduling policy is frozen, Runtime limits are documented and the calibration report digest goes into the Season commitment. **The contract cannot tell from a digest whether calibration really passed; that remains an off-chain check.**

If balance gates fail, ship as `EXHIBITION — CALIBRATION GATES FAILED`: publish the report and failed gates, run an unranked exhibition, and name no champion. If accounting or deterministic-transition invariants fail, **do not label any affected execution as verified**; an unbalanced economy can still support a labelled exhibition, an invalid accounting engine cannot support a verification claim.
