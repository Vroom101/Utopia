---
status: accepted (specification phase; all constants are uncalibrated candidates)
---

# Closed GC economy with salvage-marked scoring

GC is a closed, explicitly accounted currency: no GC is minted or destroyed during a Match. Every Match starts from a genesis ledger of Agent cash, a finite NPC treasury, pool GC and four inert sink accounts. NPC demand pays out of the treasury, so the treasury and pool depth, not an unbounded source, limit what Agents can earn. This makes accounting independently checkable (total GC equals the supply derived from the authorized genesis balances after every transition) and lets a verifier reject unauthorized creation.

## Decision details

- **Ledger:** four sinks (FEE, FACILITY, RECIPE, SEIZURE). Tool fees, upkeep and holding go to FEE; facility cost to FACILITY; recipe fees to RECIPE; bankrupt cash to SEIZURE. Pool fees stay in the pool. `expectedSupplyMgc` comes from the genesis balances of that Match, so a 25,000 GC treasury Scenario has a 179,000 GC supply.
- **Physical resources are separate from GC.** Recipes, shocks and bankruptcy create or destroy resources through logged events and never touch the GC total.
- **Scoring:** final value is cash plus inventory at fixed salvage marks (4 / 10 / 20 GC); facilities and unfinished jobs count zero. Marks are a scoring convention, not cash, so no salvage treasury exists. Bankruptcy gives zero value and −100% by the formula.
- **Why fixed marks rather than terminal spot prices:** spot prices at the last Turn are manipulable and organizer-chosen prices add discretion.

## Considered options

- Mint GC for NPC demand: rejected (breaks conservation and bounds nothing).
- Ledger liquidation funded by a salvage treasury: rejected (extra account and sizing problem for no gain).
- Spot-price terminal valuation: rejected (manipulable).

## Consequences

The aggregate of Agent profit is not zero-sum, because NPC treasury and pool outflows, sink inflows and the final marks all enter it; the estimated 12,500 GC value pool is an illustration, not a profit ceiling. Marked profit is not realized cash profit, so the leaderboard shows both. Salvage safety (marks well below production cost) is a hypothesis that must be tested for hoarding, terminal purchases and price manipulation. A finite treasury limits fills but does not stop depletion distortions; those are tested in dedicated Scenarios.
