# Retail 0.9 golden vectors

- `ruleset-0.9.p20.json` is the canonical P20 Ruleset. The schema test fixture copies the same wire object. P20 is uncalibrated.
- `town-dev-seed-{1,2,3}.json` are the B02 layouts. Standalone development vector seeds are SHA-256 of the ASCII labels. `scenario-rng.json` includes traits, wallet shares, allocation, Stream 19 and hash-derived word transcripts. Rejection and exhaustion cases labelled synthetic inject words at the cursor seam.
- The INIT and two Observation frame files include the complete runtime envelope. Canonical payloads exclude the terminal LF. `frame-measurements.json` records 784, 4,554 and 4,678 payload bytes. The maximum-width Observation is a compositional bound. The 4,554-byte frame is the B03 worked Turn 4 witness.
- `event-order.json` contains independent ordered windows, keyed by case name, with Match-wide sequence numbers local to each example. Negative annotations specify which edit and semantic diagnostic later producer and verifier tests should exercise.
- `observation-visibility.json` contains a Turn 1 projection, prior-RECORD examples, a projection-only pending seam and JSON Pointer mutations. Recompute the typed payload digest for each coherent projection mutation before comparing with the authoritative expectation.
- `typed-hashes.json` contains full preimages as JSON objects, expected domains and digests, and event genesis and link vectors. Independently calculated SHA-256 inputs use RFC 8785 object bytes with no LF. The file ends with LF.

The replay fixture under `tests/schema/fixtures/retail/valid` is a structurally bound genesis example. It does not represent an independently verified Match or a calibration run.
