# Ruleset 0.9 P20

P20 is the uncalibrated implementation candidate. The committed inputs are the canonical [P20 Ruleset](../fixtures/golden/retail/ruleset-0.9.p20.json) and the [0.9 wire contract](../interfaces/RETAIL_0_9_CONTRACT.md). The Ruleset hash is `be40ebe16b9adff3fba42a3f1861b07dfd0754813a476b0c83f0197fa87e1efb`.

## Genesis and reserve limits

| Account | Genesis mGC |
| --- | ---: |
| Six Agent balances | 60,000,000 |
| Individual NPC wallets | 75,000,000 |
| RAW pool | 40,000,000 |
| PART pool | 43,200,000 |
| GENESIS_PART | 10,800,000 |
| Total | **229,000,000** |
| Circulating | **218,200,000** |

Genesis assigns `GENESIS_PART` once. State and terminal balances carry the amount for conservation. Ledger transfers cannot reference it. NPC purchases debit only the purchasing customer's persistent wallet. Genesis divides funding by the drawn wallet weights, floors each share, then allocates the remainder by decreasing remainder and increasing customer ID.

| Reserve leg | Genesis | Inclusive minimum | Inclusive maximum |
| --- | ---: | ---: | ---: |
| RAW quantity | 4,000 | 1,000 | 16,000 |
| RAW cash (mGC) | 40,000,000 | 10,000,000 | 160,000,000 |
| PART quantity | 1,500 | 375 | 6,000 |
| PART cash (mGC) | 43,200,000 | 10,800,000 | 172,800,000 |

Both swap reserve legs must satisfy the inclusive range after the swap. The Python P20 experiment kept PART cash bounds of 13,500,000 through 216,000,000 mGC. The production candidate uses 25% through 400% of its own genesis reserves. The RAW shock drain has a separate 2,000-unit floor.

## Town and Scenario

The 12-by-12 grid has four half-open rectangles. Their lower corners in neighbourhood ID order are (0,0), (6,0), (0,6), (6,6), each six cells wide and six high. Candidate order is ascending y then x. Within each neighbourhood, `(x+y) mod 3` of 0 identifies home candidates and 1 identifies site candidates. The global hub list uses residue 2. Sample six homes and three sites per neighbourhood from 12 candidates of each kind, with stable removal. Choose one hub from 48 candidates. Assign home and site IDs in global row-major order. All six Seats have access to the same 12 sites.

Advancing Ethereum Keccak-256 draw cursors are independent per stream and Turn. At Turn zero, Stream 8 samples homes in neighbourhood order, Stream 9 samples sites in neighbourhood order, and Stream 10 chooses the hub. Streams 11–17 draw neighbourhood, home, wallet weight, base WTP, price sensitivity, convenience sensitivity and channel preference for ascending customer IDs. Neighbourhood weights are all one. Channel ticket order is NEUTRAL, STORE, ONLINE with weights 35, 42, 23. Stream 19 selects the priority base uniformly from Seats 0–5. Seat priority at position p is `(base + turn - 1 + p) mod 6`, with the same base across a Scenario's Tiers and rotations.

For each Turn, Streams 0/1 select the initial or transitioned regime and Stream 2 selects demand. The LOW, NORMAL and HIGH ranges are 5–8, 9–13 and 14–20. Stream 18 assigns each demand unit independently to one of 96 customers, with replacement. Stream 3 is unused. Streams 4–6 supply RAW shock occurrence, direction and magnitude. The adapter draws one internal Forecast signal on Stream 7. P20 disables the Forecast Tool. Every consumed word advances its cursor, including rejected words and singleton ranges. A draw requested after index 4,294,967,295 fails with `RNG_DRAW_EXHAUSTED`.

## Listings, settlement and runtime

A Seat can operate two physical stores and one online outlet. A store costs 210,000 mGC, activates at the next START, and incurs 1,800 mGC upkeep per activated store per Turn. A first online configuration costs 80,000 mGC even with target zero. Online fulfilment costs 4,000 mGC per sale. Each channel accepts asks of 20,000 through 200,000 mGC on a 1,000 mGC tick and stock targets through 30 units. Actions cost 1,000 mGC when the fee is affordable. A target of zero suspends a listing.

Process active customers in cyclic ID order. For each assigned unit, consider activated positive-target listings from ACTIVE Seats with reserved stock, an affordable ask at or below the customer's WTP, and an eligible distance for a store. Physical eligibility uses Manhattan distance through 7 cells and online utility uses inconvenience 6. Maximize positive utility `a * (WTP - ask) - b * distance + preferenceWeight * channelMatch`. Break ties by lowest ask, cyclic Seat priority and then numeric store site ID with online last. The ordered stock returns, replenishment, reservation, purchases, release, charges and bankruptcy are specified in the [event vectors](../fixtures/golden/retail/event-order.json).

One Match has six Seats and 60 Turns. Tier attempt budgets are 50, 100 and 180. Turn caps are three economic intents, one information request and eight Agent messages. P20 uses a 4,678-byte individual payload cap for host and Agent frames, excluding transport delimiters. Agent Turn and Match byte caps are 16,384 and 1,048,576. Host payloads consume no Agent quotas. The 0.8 Ruleset has its own 4,096-byte individual cap. Four-way live Observation agreement, independent transition verification and production calibration require later lane work. P20 has no Ranked authorization, and the retail acceptance thresholds remain proposed policy.

Consumers of 0.9 use the explicit retail validation and typed hashing interfaces. At a versioned seam, the caller supplies its established 0.9 anchor and validation checks nested tags against that anchor. The existing V6 validation and hashing interfaces continue to apply the frozen 0.8 schemas. A 0.9 WAIT delivered to the 0.8 Runtime fails the `MALFORMED` gate after quota checks. The retail Scenario semantic validator is available through the 0.9 request interface. [Retail contract](../interfaces/RETAIL_0_9_CONTRACT.md)
