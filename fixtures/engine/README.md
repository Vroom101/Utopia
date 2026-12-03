# Engine step fixtures

`cases.json` contains worked `step` inputs and expectations for Schema Revision 3. `generate.py` builds them independently of the economy engine. The canonical state and digest use the published `STATE` preimage. The seeded shock cases use the published Keccak-256 `RNG` preimage.

Run `py -3.13 -B fixtures/engine/generate.py` to regenerate and add `--check` to verify the checked-in fixture without writing it. Use the pinned dependencies in `fixtures/golden/gen/requirements.txt`. Run `node --test tests/engine/step.test.cjs` for the fixture and engine seam tests.

The RAW shock vectors cover drains above and at the 2,000-unit drain floor, below it at 1,981 units, and at the 1,000-unit AMM minimum. Injections cover the 16,000-unit ceiling and a synthetic prior state one unit above it. A triggered shock with zero available capacity keeps the reserve and records `realizedQty` of `"0"` in both the event and notice.

`final-calibrated-idle` overrides `match.startingCashMgc` to 12,500,000 mGC. A Seat that only waits ends with 12,500,000 mGC in cash and no salvage, so its final mark is 12,500,000 mGC and its profit is zero. See [CONFLICTS.md](CONFLICTS.md) for wording changes outside the fixture scope.
