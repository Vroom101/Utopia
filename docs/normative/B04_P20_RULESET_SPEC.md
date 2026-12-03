# B04 · Ruleset 0.9 P20 field resolution

**DRAFT · UNCALIBRATED.** [ruleset-0.9.p20.draft.json](ruleset-0.9.p20.draft.json) is the single proposed wire object. Its filename and this document carry the draft label because the closed root has no metadata field. Validate against the new closed branch in Lane B0. `ref/derive_p20.py` derives it from the pinned local baseline, D registry, P20 accounting and the B0 amendments. All integers below serialize as canonical decimal strings. Booleans remain JSON booleans. All listed ranges are inclusive unless identified as exclusive rectangle bounds.

Source shorthand in the tables: **Accounting** = `econ/P20_CANDIDATE_ACCOUNTING.md` §Complete parameter table (Genesis ledger where indicated). **D** = `econ/parameter_sets.json` `sets.D.parameters.*.value`. **Ruleset** = frozen `ETHWorld/docs/RULESET.md`. The exact 0.8 input fields are also present in `econ/baseline_ruleset.json`.

| Wire path | Value | Unit | Source and mapping |
| --- | --- | --- | --- |
| `schemaVersion`, `runtime.schemaVersion` | both `"0.9"` | tag | REV4 §Dispatch and enforcement. Accounting's 0.8 values are provenance only. |
| `match.seats`, `match.turns`, `match.startingCashMgc` | 6, 60, 10,000,000 | Seats, Turns, mGC/Seat | Accounting; Ruleset §§2–3; D `starting_cash_mgc`. |
| `genesis.npcTreasuryMgc` | 75,000,000 | mGC | Accounting Genesis ledger and D `treasury_mgc`. Wallet allocation only. |
| `genesis.pools.RAW.{reserveQty,reserveMgc}` | 4,000, 40,000,000 | RAW, mGC | Accounting Genesis ledger; Ruleset §3. |
| `genesis.pools.PART.{reserveQty,reserveMgc}` | 1,500, 43,200,000 | PART, mGC | Accounting Genesis ledger; P20 cash-leg override. |
| `genesis.sinks.GENESIS_PART` | 10,800,000 | mGC | Accounting Genesis ledger and owner directive §3 B04. |
| `npc.initialRegimeWeights.{LOW,NORMAL,HIGH}` | 20, 60, 20 | weights | Accounting; Ruleset §6. |
| `npc.transitionWeights.LOW.{LOW,NORMAL,HIGH}` | 70, 25, 5 | weights | Accounting; Ruleset §6. |
| `npc.transitionWeights.NORMAL.{LOW,NORMAL,HIGH}` | 15, 70, 15 | weights | Same. |
| `npc.transitionWeights.HIGH.{LOW,NORMAL,HIGH}` | 5, 25, 70 | weights | Same. |
| `npc.demand.LOW.{minQty,maxQty}` | 5, 8 | units/Turn | Accounting active values; D `quantity_low`. |
| `npc.demand.NORMAL.{minQty,maxQty}` | 9, 13 | units/Turn | D `quantity_normal`. |
| `npc.demand.HIGH.{minQty,maxQty}` | 14, 20 | units/Turn | D `quantity_high`. |
| `npc.retail.town.{width,height}` | 12, 12 | cells | D; B02. |
| `npc.retail.town.neighbourhoods[].{neighbourhoodId,xMin,yMin,xMaxExclusive,yMaxExclusive}` | IDs 0..3 and B02 rectangle rows | ID, cells | `harness/scenario.py:134–146`, B02 lists exact rectangles. |
| each local `homeCount`, `siteCount`, `residentWeight` | 6, 3, 1 | homes, sites, relative weight | Accounting, D, and `harness/scenario.py:149–169` uniform area. |
| local `homeCandidateCells[]`, `siteCandidateCells[]`; global `hubCandidateCells[]` | B02 congruence lists, each item `{x,y}` | cells | `harness/scenario.py:149–162`, with B02 ordering amendment. |
| `npc.retail.customers.count` | 96 | customers | Accounting; D `population`. |
| `npc.retail.customers.budgetWeight.{min,max}` | 3, 5 | relative weight | D `wallet_weights`, uniform integer over 3, 4, 5. |
| `npc.retail.customers.baseWtpMgc.{min,max}` | 123,000, 155,000 | mGC | D `base_wtp_mgc`, uniform integer. |
| `npc.retail.customers.priceSensitivity.{min,max}` | 1, 2 | utility multiplier | D `price_sensitivity`, uniform integer. |
| `npc.retail.customers.convenienceSensitivity.{min,max}` | 1,600, 3,200 | utility mGC/cell | D `convenience`, uniform integer. |
| `npc.retail.customers.channelPreferenceWeights.{NEUTRAL,STORE,ONLINE}` | 35, 42, 23 | weights | D vector `[42,35,23]` is STORE/NEUTRAL/ONLINE per `harness/scenario.py:170–172`; production traversal is NEUTRAL/STORE/ONLINE. |
| `npc.retail.wtpDeltaMgc.{LOW,NORMAL,HIGH}` | −15,000, 0, 14,000 | signed mGC | D `wtp_shift_mgc`, applied to individual base with floor zero. |
| `npc.retail.preferenceWeight` | 3,800 | utility mGC | D `preference_bonus`. |
| `npc.retail.{physicalTravelLimit,onlineInconvenience}` | 7, 6 | Manhattan cells and equivalent inconvenience | D `travel_limit,online_distance`. |
| `npc.retail.listing.STORE.{minAskMgc,maxAskMgc,askTickMgc,maxStockTargetQty}` | 20,000, 200,000, 1,000, 30 | mGC, mGC, mGC, units | Accounting; `harness/config.py:31–33`, `model.py:316–319`; Ruleset §6 for inherited ask values, D for target. |
| `npc.retail.listing.ONLINE.{minAskMgc,maxAskMgc,askTickMgc,maxStockTargetQty}` | 20,000, 200,000, 1,000, 30 | mGC, mGC, mGC, units | Same independent 0.9 branch. Target zero permitted on both. |
| `npc.retail.{storeLimitPerSeat,storeConstructionMgc,storeUpkeepMgc}` | 2, 210,000, 1,800 | stores/Seat, mGC/store, mGC/activated store/Turn | D `stores_per_seat,store_cost_mgc,store_upkeep_mgc` and Accounting. |
| `npc.retail.{onlineSetupMgc,onlineFulfilmentMgc}` | 80,000, 4,000 | mGC/first creation, mGC/unit sold | D `online_setup_mgc,online_fee_mgc` and Accounting. |
| `priority.{rule,streamId,turn}` | `SCENARIO_SEEDED_V1`, 19, 0 | enum, stream, Turn | Owner directive §§1, 4 and REV4 §Scenario boundary and priority. |

For the production tuple table the column order corresponds to the wire paths in the header. Caps and in-flight values are per facility. Rates aggregate over active facilities.

| `production` role | `inputsPerUnit.{RAW,PART}` (units/output) | `feePerUnitMgc` (mGC/output) | `durationTurns` (Turns) | `capacityPerTurn` (units) | `maxInFlight` (units) | `maxFacilities` (count) | `facilityCostMgc` (mGC) | `upkeepMgc` (mGC/Turn) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Producer | 0, 0 | 5,500 | 1 | 40 | 40 | 3 | 500,000 | 5,000 |
| Manufacturer | 2, 0 | 9,500 | 2 | 24 | 48 | 3 | 500,000 | 5,000 |
| Trader | 0, 2 | 6,500 | 2 | 12 | 24 | 3 | 500,000 | 5,000 |

Accounting pins the roles, inputs, durations and facility counts from Ruleset §4. Fees, capacities and facility costs are D `recipe_mgc,capacity,factory_cost_mgc,factory_upkeep_mgc`. In-flight caps are capacity × duration as in `econ/harness/config.py:64–80`.

| Wire path | Value | Unit | Source |
| --- | --- | --- | --- |
| `holdingMgc.{RAW,PART,GOODS}` | 100, 125, 225 | mGC/completed unit/Turn | Accounting, D `holding_mgc`. |
| `salvageMgc.{RAW,PART,GOODS}` | 4,000, 10,000, 20,000 | mGC/unit final mark | Accounting; Ruleset §§4, 12. WIP and outlets have zero terminal marks. |
| `amm.{feeMultiplier,feeDenominator,genesisImpactLimitBps}` | 997, 1,000, 350 | ratio terms, bps | Accounting; Ruleset §5. |
| `amm.pools.RAW.{swapQtyCap,maxBuyInputMgc,minReserveQty,maxReserveQty,minReserveMgc,maxReserveMgc}` | 80, 1,000,000, 1,000, 16,000, 10,000,000, 160,000,000 | units, mGC, units, units, mGC, mGC | Accounting; Ruleset §5; B01. |
| `amm.pools.PART.{swapQtyCap,maxBuyInputMgc,minReserveQty,maxReserveQty,minReserveMgc,maxReserveMgc}` | 40, 2,000,000, 375, 6,000, 10,800,000, 172,800,000 | same | Accounting; Ruleset §5; override old cash bounds per owner/B01. |
| `shock.{occurrencePct,drainPct,minMagnitudePct,maxMagnitudePct,minDrainReserveQty}` | 6, 50, 5, 10, 2,000 | %, %, %, %, RAW units | Accounting; Ruleset §6; `fixtures/engine/CONFLICTS.md` §A01 for clamp. |
| `forecastEnabled`; `forecast.{feeMgc,accuracyPct,projectionTurns}` | false; 8,000, 80, 3 | boolean, mGC, %, Turns | Accounting; Ruleset §7. Fields are required configuration; Tool unavailable for P20. |
| `actionFeeMgc` | 1,000 | mGC/resolved Action if affordable | Accounting; Ruleset §10. |
| `attemptBudgets.{Constrained,Standard,Expanded}` | 50, 100, 180 | attempts/Seat/Match | Accounting; Ruleset §8; owner directive. |
| `turnCaps.{economicIntents,infoRequests,agentMessages}` | 3, 1, 8 | counts/Seat/Turn | Accounting; Ruleset §8. Info cap stays committed while forecast is disabled. WAIT is free and uses a message. |
| `runtime.byteLimits.{maxMessageBytes,maxTurnBytes,maxMatchBytes}` | 4,678, 16,384, 1,048,576 | payload bytes | Accounting; Ruleset §8; B03 0.9-only individual cap. |
| `runtime.{initTimeoutMs,messageTimeoutMs,turnTimeoutMs,matchCpuMs,memoryBytes}` | 10,000, 1,000, 2,000, 120,000, 268,435,456 | ms, ms, ms, ms, bytes | Accounting; Ruleset §11. Native runtime facts and best-effort limits retain their frozen meaning. |
| `tournament.exhibitionMinParticipants` | 1 | people | Accounting; Ruleset §13. |

The frozen ruleset schema permits optional `tournament.confirmDepth` and `tournament.challengeWindow`. The candidate omits them and uses the Season configuration for those values.

## Generator and ledger semantics

- Commit town as B02. The local quota fields imply one generation pass, four neighbourhoods, 24 homes and 12 sites, with no separate aggregate or retry fields. Inventory cap 1,000,000 units/resource/Seat is the shared `inventoryQty` contract from Ruleset §1 and D `inventory_limit`. Stock targets are 0–30. No per-outlet or WIP salvage. All Seats start ACTIVE with no facilities, jobs, inventory or outlets. **FEE, FACILITY, RECIPE and SEIZURE start at zero** in state without new Ruleset fields.
- Visit ascending customer IDs on each Turn-zero stream. Streams 11/12 use B02. Streams 13/14/15/16 draw budget weight, WTP, price sensitivity and convenience sensitivity in the stated inclusive ranges. Stream 17 draws an integer 0–99 and maps tickets 0–34 to NEUTRAL, 35–76 to STORE and 77–99 to ONLINE. Weight selection is independent per stream. Compute floor treasury shares, then distribute residual mGC by decreasing remainder and increasing customer ID. The derived mean 781,250 mGC and possible arithmetic support bounds 470,711–1,293,104 mGC are properties, with no second wallet draw or extra field.
- Draw initial regime on Stream 0, transitions on Stream 1, in LOW/NORMAL/HIGH order; Stream 2 draws quantity; Stream 18 assigns one draw per demand unit with replacement to IDs 0–95, and the allocation array retains zeros. Stream 3 unused. Stream 4 triggers shock, then Streams 5/6 choose drain or inject and magnitude only when triggered. Clamp in the Engine on live RAW reserves. Adapter supplies exactly one internal `forecastSignal` each Turn by RNG spec §1.7 and REV4’s required field. Draw Stream 7 over 0–99, use the true regime for 0–79, then the first and second wrong regimes in LOW/NORMAL/HIGH order for 80–89 and 90–99. P20 exposes no forecast Tool or signal. Use Stream 19 uniform Seat at genesis and priority `(base + turn - 1 + position) mod 6`. Schedule-policy format is legacy and the Ruleset digest binds the rule.
- Omit optional `npc.retail.acceptance` in the candidate. Owner directive keeps all eight thresholds proposed. Same scoring, ranks, Tool precedence, ABI and conserved balances as applicable under Ruleset §§8–13.

| Genesis mGC account | Derived | Accounting Genesis ledger |
| --- | ---: | ---: |
| Six Agents | 60,000,000 | 60,000,000 |
| NPC wallets | 75,000,000 | 75,000,000 |
| RAW pool | 40,000,000 | 40,000,000 |
| PART pool | 43,200,000 | 43,200,000 |
| GENESIS_PART | 10,800,000 | 10,800,000 |
| Total | **229,000,000** | **229,000,000** |
| Circulating | **218,200,000** | **218,200,000** |

The computed ledger matches Accounting. Initial PART spot is 28,800 mGC and product 64,800,000,000 PART·mGC. Include `GENESIS_PART` in expected supply and all post-transition conservation checks. Fund it at genesis once. It has no allowed ledger endpoint or later mutation path. See [p20-arithmetic.json](ref/p20-arithmetic.json).

## Reference-value traps

- Frozen Ruleset §2 “0 in every ranked Match”: 0.9 uses Stream 19, never fixed zero and never the trial's SHA-256 phase. §3 “PART pool GC” at 54,000 GC is 0.8/D. Keep the P20 override and inert sink.
- Frozen §4 recipe fees 8,000/12,000/15,000, capacity 40/20/10, in-flight 40/40/20, holding 100/400/900 and old integrated recipe costs cannot supply active P20 values. Map roles with the table above. Durations, input recipes, facility cap and salvage are the explicitly inherited values.
- Frozen §5 PART 13,500,000/216,000,000 is the tested bound and 0.8 branch. P20 production uses B01. Old spot, reserve product and worked genesis prices apply to the old reserves.
- Frozen §6 “Demand `(q, cap)` is sealed until clearing.” Old quantities 3–5/6–10/11–17 and all min/max demand caps are historical references. Drop `minCapMgc,maxCapMgc,offers` in 0.9. Standing listings use per-channel asks, zero targets and wallet debits. Old offers' lower quantity of one does not carry forward.
- Frozen §§8, 14, 15 and `schemas/common.schema.json#/$defs/version` specify the 4,096-byte default, legacy RNG/cap stream, aggregate results and `"0.8"`. Use the B03 limit, new advancing RNG and B06 retail projection only on the 0.9 branch. Forecast's archived fee and signal describe configuration, with the Tool disabled. Historical baseline tags and old aggregate evidence stay valid on their own branch.
- REV4's town global site fields are superseded by B02. Registry exploration bounds are research inputs. Use the declared D values with the P20 overrides, and exclude optional release policy thresholds.
