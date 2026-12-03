# B06 · 0.9 Observation visibility

Produce one full SNAPSHOT payload for each current ACTIVE Seat after START (facility and store activation, job completion, shock, regime/demand and counter reset), before any current information or Action processing. Freeze it for the whole Turn. The current Seat-visible payload has the REV4 0.9 field list and all the retained fields in B03. Own cash, completed inventory, facilities, jobs, attempt allowance, warehouse, outlets, current pool state and the realized current shock notice reflect this SNAPSHOT. Order jobs by numeric Match-wide job ID and `seatStatuses` by numeric Seat. No Observation issues for an INACTIVE or BANKRUPT Seat.

## Exact projection

| Field | Inclusion and order |
| --- | --- |
| `warehouseGoodsQty` | Own warehouse bucket. Inventory GOODS is total completed GOODS, including stock at all outlets. |
| `ownOutlets` | Include every saved own outlet, including pending, active and suspended, sorted by numeric store site ID then online last. Row fields are `outlet,status,askMgc,stockQty,stockTargetQty,unmetTargetQty,location`. If activationTurn > current Turn set PENDING even if target is zero. Otherwise zero target is SUSPENDED, positive target is ACTIVE. Unmet = max(0,target − stock). Pending stock is zero. A legally built store normally activates before the next live SNAPSHOT, so this pending branch is exercised at a projection seam. |
| `eligibleSites` | All canonical retail sites, even one the Seat already occupies or after its cap is full. Rows `{siteId,x,y,householdCatchmentCount}` sorted by numeric site ID. Catchment counts distinct occupied homes at inclusive Manhattan distance ≤7. |
| `neighbourhoodResidents` | Every neighbourhood, including zero counts, by numeric ID. Rows `{neighbourhoodId,residentCount}`; count individuals, not homes. |
| `previousCompetitorOutlets` | Read the previous committed RECORD before mutating START. Exclude self. Require that the competitor Seat was ACTIVE at that RECORD, the outlet had `activationTurn <= priorTurn` and target >0. Stock is irrelevant. Include only `{seat,outlet,askMgc,location}`. Order numeric Seat, then numeric store ID, online last. |
| `previousCompetitorChannels` | Exactly one `{seat,channels}` per competitor with at least one included outlet. Order by numeric Seat. Deduplicate channels and order STORE then ONLINE. Omit the Seat row entirely when its channel set is empty. |
| `previousChannelSales` | From prior RECORD, global STORE and ONLINE aggregate rows `{filledQty,lowestAcceptedAskMgc,highestAcceptedAskMgc}`. Every completed RECORD yields both rows. Zero fills encode `"0"` and two null prices. Positive fills have numeric-string extrema. |

Store `location` is the site's exact `{x,y}`; online location is JSON null, including for own outlets. The shared hub is sealed from this payload. The approved competitor listing test is activation and positive target, so a stocked-out listing remains visible. A store that activates at current START was still pending at the previous RECORD. Own status can change at START, while a competitor's same activation is first visible on the next Turn if active at the current RECORD. A competitor with zero attempts still qualifies while its Seat and listing are active. Fees, shopping, a fatal failure, suspension and bankruptcy during the current Turn cannot rewrite the frozen frame.

The frozen `docs/RULESET.md` §15 describes “the previous Turn's public NPC results (filled quantity, lowest and highest accepted ask)”. `schemas/runtime-message.schema.json#/$defs/observation` requires `previousNpcResult` under 0.8. Its replacement and widening of public data are exclusive to 0.9. `VERSIONED_INTERFACE_CHANGES_REV4.md` §Runtime, Tools and Observations leaves empty channel rows and catchment detail implicit. This contract omits empty channel rows and uses occupied homes per the REV4 economy and verifier designs. Current public Seat statuses are distinct from the prior-RECORD inclusion predicate. The codec binds the full tagged payload. Runner projection, Engine commitment, captured delivered payload and independent verifier reconstruction must agree.

## Positive projections

Each JSON snippet shows exact fields under the `observation` member of the frame. Omitted retained fields remain required in a full wire frame. Values use the dev-seed-1 town's coordinates.

**Turn 1, any ACTIVE Seat.** Required empty arrays are literal empty arrays. Eligible sites and resident counts are already populated. No prior RECORD exists.

```json
{
  "schemaVersion":"0.9",
  "warehouseGoodsQty":"0",
  "ownOutlets":[],
  "previousCompetitorOutlets":[],
  "previousCompetitorChannels":[],
  "previousChannelSales":null
}
```

**Turn 4, observer Seat 0.** At Turn 3 RECORD, Seat 1's store 2 was active with a positive target and zero stock; online was also active. Seat 2's site 1 was active. Seat 3's store 3 was pending with activationTurn 4. Seat 4 was INACTIVE with an activated positive-target shop. Seat 5 was BANKRUPT, with outlets already cleared. Seat 0's own store 0 activates on Turn 4 START, and its online outlet is suspended. This example uses no prior sales.

```json
{
  "schemaVersion":"0.9",
  "ownOutlets":[
    {"outlet":{"channel":"STORE","siteId":"0"},"status":"ACTIVE","askMgc":"119000","stockQty":"0","stockTargetQty":"12","unmetTargetQty":"12","location":{"x":"1","y":"0"}},
    {"outlet":{"channel":"ONLINE"},"status":"SUSPENDED","askMgc":"120000","stockQty":"0","stockTargetQty":"0","unmetTargetQty":"0","location":null}
  ],
  "previousCompetitorOutlets":[
    {"seat":"1","outlet":{"channel":"STORE","siteId":"2"},"askMgc":"119000","location":{"x":"6","y":"1"}},
    {"seat":"1","outlet":{"channel":"ONLINE"},"askMgc":"120000","location":null},
    {"seat":"2","outlet":{"channel":"STORE","siteId":"1"},"askMgc":"119000","location":{"x":"3","y":"1"}}
  ],
  "previousCompetitorChannels":[{"seat":"1","channels":["STORE","ONLINE"]},{"seat":"2","channels":["STORE"]}],
  "previousChannelSales":{
    "STORE":{"filledQty":"0","lowestAcceptedAskMgc":null,"highestAcceptedAskMgc":null},
    "ONLINE":{"filledQty":"0","lowestAcceptedAskMgc":null,"highestAcceptedAskMgc":null}
  }
}
```

Projection seam given an own STORE at site 0 that activates next Turn, with zero target: include `{"outlet":{"channel":"STORE","siteId":"0"},"status":"PENDING","askMgc":"119000","stockQty":"0","stockTargetQty":"0","unmetTargetQty":"0","location":{"x":"1","y":"0"}}`. Pending status overrides the target for own projection. In an alternate Turn 3 RECORD where Seat 1 had a suspended store 0 alongside its active listings, the positive Turn 4 competitor arrays above remain exact.

## Negative fixtures

Independently apply each mutation to the appropriate positive case. An illegal field/type fails the closed schema (`SCHEMA`), while a well-typed wrong projection fails `OBSERVATION_MISMATCH` when compared to the authoritative reconstruction. Recompute the sidecar and digest in semantic negatives to exercise reconstruction.

| Mutation (JSON snippets) | Expected |
| --- | --- |
| Turn 1: `{"previousCompetitorOutlets":null,"previousCompetitorChannels":null}`, or omit either field | Schema failure. Initial arrays must be present and empty. |
| Turn 1: `{"previousChannelSales":{"STORE":{"filledQty":"0","lowestAcceptedAskMgc":null,"highestAcceptedAskMgc":null},"ONLINE":{"filledQty":"0","lowestAcceptedAskMgc":null,"highestAcceptedAskMgc":null}}}` | Semantic failure. At Turn 1 it must be null. On Turn 4, replacing the shown zero rows with null also fails. |
| Append `{"seat":"3","outlet":{"channel":"STORE","siteId":"3"},"askMgc":"119000","location":{"x":"11","y":"2"}}` and channel row `{"seat":"3","channels":["STORE"]}` | Wrong visibility. Current START activation must not leak. |
| In the suspended alternate RECORD append `{"seat":"1","outlet":{"channel":"STORE","siteId":"0"},"askMgc":"119000","location":{"x":"1","y":"0"}}` | Wrong visibility. A suspended listing cannot appear even if the same Seat's other listings are visible. |
| Append any otherwise plausible outlet for Seat 4 or 5, or append `{"seat":"4","channels":[]}` | Wrong visibility or required nonempty row shape. INACTIVE, BANKRUPT and empty channel rows are excluded. |
| Remove Seat 1's positive-target site 2 row because it has zero stock, or reorder `["ONLINE","STORE"]` | Wrong projection. Positive target survives the stockout and the channel order is canonical. |
| Add `{"stockQty":"0"}` to an opponent row, add `{"walletMgc":"781250"}` or `{"previousNpcResult":null}` at payload root | Closed shapes reject. No opponent stock, per-customer data or legacy aggregate in the payload. |
| Use `{"status":"SUSPENDED"}` in the pending own seam row or exclude it entirely | Wrong projection. Pending has priority over zero target and own outlets remain visible. |
| Replace Seat 1 online ask with `"121000"` from its current intent, expose future draws, or add the current seed/demand | Wrong projection for the ask and closed shape failures for sealed fields. |

The initial and populated cases must be compared byte-for-byte across all four producers/consumers. The size checkpoint in B03 supplies a full legal envelope with stockout visibility and all retained fields.
