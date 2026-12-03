# Scheduler fixtures

Schema Revision 3, wire and Ruleset version `0.8`. Seam 6 uses nine synthetic Submissions across three Participants.

| Policy | Qualification | Final | Total | Qualification Seats per Submission per Tier |
| --- | ---: | ---: | ---: | --- |
| Preferred | 162 | 36 | 198 | All six |
| Fallback | 108 | 36 | 144 | Four of six, in Scenario order `[0,3,1,4]` |

The Python generator constructs the fixtures and their commitments using the standard library. Node independently checks the counts, Match identities, exposure, placements, seed pairing, typed SHA-256 commitments and hand-worked ranks. The scheduler adapter compares returned seeds with the generated expectations.

```powershell
py -3.13 -B fixtures/scheduler/gen/generate.py --check-vectors
py -3.13 -B fixtures/scheduler/gen/generate.py --check
node --test tests/scheduler/scheduler.test.mjs
```

The generator verifies both [seed chains](../golden/seeds.json), reconstructs the applicable [domain preimages](../golden/domains.json) and verifies the supplemental roster vectors before generating either schedule. The encodings come from [HASH_PREIMAGES.md](../../interfaces/HASH_PREIMAGES.md).

Both fixtures take the synthetic chain ID, registry address, Season ID, Exhibition mode, Ruleset and Calibration Report commitments, target height and target hash from `exhibition-qualification`. The target hash is 32 bytes of `66` in hex. The Season Manifest configuration comes from the matching `SEASON_MANIFEST` golden vector. Each fixture computes its own Season commitment over its canonical Approved Roster, ordered Baseline Set and Schedule Policy digests, then hashes the commitment with the target hash to derive its master seed. These fixtures contain synthetic Artifact and external source references.

All scheduled rows carry derived seeds. Scenario seeds are shared across Submissions and Tiers in a Stage. Every Match uses its Stage's Scenario seed, Tier and Match index. Every Seat gets an Agent seed. Baseline Seats also bind their exact Baseline ID and Artifact to the committed Baseline Set for Baseline seed derivation. The Final Matrix repeats the Final rows from the Schedule Manifest. The fixture's `digests` object records the typed Season Manifest, Schedule Manifest and Final Matrix hashes and the ABI Final Roster commitment.

The three Participant groups isolate stage score, worst Tier, attempt count and Submission sequence in Qualification selection. Final cases cover tied ranks, both secondary keys and a four-Participant `1,1,3,4` finish with unranked Baselines.
