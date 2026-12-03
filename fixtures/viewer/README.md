# Replay viewer fixture

`replay.json` is a synthetic, six-Seat Exhibition playback spanning Turns 1–60. It uses Schema Revision 3 and the v0.8 candidate Ruleset referenced by `matchManifest.rulesetSha256`. Seat 0 belongs to a Submission. Seats 1–5 follow the fallback Qualification Baseline rotation. The event stream omits observations, waits, Turn state digests and chain evidence. The incomplete calibration report binds the calibration-only IDLE Artifact and synthetic development and held-out seed sets. It records zero held-out runs.

`snapshots.json` gives the expected projection at ten Turns. Run `py -3.13 -B fixtures/viewer/generate.py` to regenerate all four JSON files and add `--check` to compare exact bytes. Run `node --test tests/viewer/fixture.test.mjs` for the independent snapshot reconstruction, schema checks and digest audit. `negative-cases.json` describes two independent mutations of `replay.json`, applied to the event at the given Match-wide sequence.

## Viewer test interface

- `load(input)` accepts a replay-viewer input and replaces the loaded Match on success. The CLI uses `op: "load"`, takes the bare replay document as `input` and returns `{ "ok": true, "output": {} }`.
- `seek(turn)` returns playback state for the loaded Match. `turn` is a decimal string from `"0"` through `"60"`. Turn 0 returns genesis. Other Turns apply all events through the requested Turn, inclusive, in ascending sequence. Each call can seek independently of previous seeks. The CLI starts a process per request, so `op: "seek"` takes `{ "replay": <replay document>, "turn": "4" }` as `input` and returns the snapshot in `output`.
- The adapter follows `interfaces/TEST_ADAPTER_STRATEGY.md`. The viewer is the TypeScript application in `apps/web`, not a Rust crate: set `AGENTCAPITAL_VIEWER_HARNESS` to a Node harness script, or provide `apps/web/replay-harness.mjs`. The request envelope carries `schemaVersion: "0.8"`. Load failures return `{ "ok": false, "error": { "code": "<code>", "reason": "<text>" } }` with process exit code 0.

<!-- SPEC-GAP: The shared register defines load and seek plus the two diagnostic codes. Snapshot shape and inclusive seek behavior are specified here. -->

`snapshots.json` defines the playback output shape. Match metadata is copied from the input. Seats are in physical Seat order. The projection includes cash, attempts, status, facility counts, inventory and open jobs per Seat, along with pools, NPC treasury, sink balances, the Match-wide `nextJobId`, cumulative sales and shocks in event order, and final marks when `MATCH_END` is present.

| Recorded input | Projection |
| --- | --- |
| Genesis and `financialUpdates` | Initialize each Seat from genesis, then apply absolute cash and attempt values at the matching event sequence. Agent endpoints of ledger transfers are already reflected in these rows. |
| `LEDGER_TRANSFER`, `SWAP_EXECUTED` | Apply recorded NPC and sink transfers. Use the recorded reserve values and swap quantities for pool and inventory updates. |
| `FACILITY_BUILT`, `FACILITY_ACTIVATED` | Add the pending facility, then move it to active on activation. |
| `JOB_STARTED`, `JOB_COMPLETED` | On start, add the recorded job, subtract recorded inputs and set `nextJobId` to the recorded id plus one. On completion, remove the job and credit its recorded output quantity. |
| `ACTION_REJECTED` | Leave `nextJobId` unchanged. The absolute rows already include the consumed attempt and charged fee. |
| `SHOCK_APPLIED` | Copy `newReserveQty` into the RAW pool and preserve its cash reserve. Append the payload with its sequence and Turn to `shocks`. |
| `GOODS_FILLED` | Subtract the filled quantity and append the recorded sale. Reserved and released units remain inventory until a fill. |
| `BANKRUPTCY`, `RESOURCE_DESTROYED` | Set status to `BANKRUPT`, clear facilities and jobs, and subtract destroyed completed inventory. The seizure is already reflected in the financial rows and transfers. |
| `MATCH_END` | Copy the published `finalMarks`. |

Turn 1 records a Trader production request rejected with `NO_FACILITY`. Its fee is charged and the next job id stays at 1. Turn 2 starts job 1 and advances the counter to 2. The counter stays at 2 through completion in Turn 4 and bankruptcy in Turn 5. The recorded sale fills 3 of 5 GOODS at 70,000 mGC, credits 210,000 mGC and releases 2 unsold GOODS. The final PART purchase is 1,028,799 mGC and leaves 1 mGC. The bankruptcy sequence seizes that 1 mGC and destroys 209 PART and 2 GOODS.

The Turn 11 `DRAIN` requests 212 RAW and realizes 127, taking the pool from 2,127 to 2,000 units. The Turn 12 `INJECT` requests and realizes 200 RAW, taking it to 2,200 units. The RAW cash reserve stays at 40,000,000 mGC. The playback projection reads these values from the events.

An event identifying Seat `"6"` fails the frozen Seat enum. The viewer reports that specific violation as `UNKNOWN_SEAT`. A schema-valid Turn lower than the preceding event's Turn yields `NON_MONOTONIC_TURN`. The viewer checks input order before projecting state.

## Fixture digests

Each JSON digest is SHA-256 over the UTF-8 bytes of the domain label, one `00` separator byte and the RFC 8785 serialization of the entire source document or named object. Keys use RFC 8785 ordering and arrays keep source order. Integers remain decimal strings under the schema widths. The hash input uses serialized bytes and the result is lowercase hex.

| Domain label | Source | Expected SHA-256 |
| --- | --- | --- |
| `AGENTCAPITAL_RULESET_V1` | `tests/schema/fixtures/valid/ruleset--candidate.json` | `e3f16fb535f17e1e84bc82e6630ce6e2fa9aa8c4223300b557dcdd40362ea2f8` |
| `AGENTCAPITAL_RUNTIME_CONFIGURATION_V1` | `tests/schema/fixtures/valid/runtime-configuration--versioned.json` | `11fce5265cdaa32fd9cf0bcc5cb7d288b6a6fee8ca4e8c9336afab9aa5984b3c` |
| `AGENTCAPITAL_STATE_V1` | `replay.json` → `initialState` | `f2ba6d622007251abf39e886c9807e03a738e8cdbb2a5efd2105fc385482d80e` |
| `AGENTCAPITAL_CALIBRATION_REPORT_V1` | `calibration-report.json` | `1c49ae85d074d13479a98c2ef6bb32d113ecf68f1aeff2753e86bffd66cf3f30` |
| `AGENTCAPITAL_CALIBRATION_SEED_SET_V1` | `tests/schema/fixtures/valid/calibration-seed-set--numeric-order.json` | `f4b53032d3d7deaec94fe456d66e6d2b83c91af701521949c6834ecaef9860be` |
| `AGENTCAPITAL_CALIBRATION_SEED_SET_V1` | `tests/schema/fixtures/valid/calibration-seed-set--held-out.json` | `1fcb92e5262ebfccb103be7fb8f96e3e06d0ac69efaee97f63a91a6480c249a9` |

## Visual direction

The React, TypeScript and PixiJS viewer uses classic isometric pixel art inspired by OpenTTD, Transport Tycoon and RollerCoaster Tycoon, with Seat colours identifying ownership.
