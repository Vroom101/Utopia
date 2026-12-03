# B01 · P20 pool bounds

**Resolution.** Commit genesis-relative inclusive bounds of 25% through 400% independently on each reserve leg in the P20-derived production Ruleset. Apply the existing post-swap check and `RESERVE_BOUND` precedence. Keep the RAW START shock's separate drain floor and use the committed RAW quantity ceiling for injection.

| Pool and leg | P20 genesis | Tested P20 min–max | Production 0.9 min–max |
| --- | ---: | ---: | ---: |
| RAW quantity (RAW units) | 4,000 | 1,000–16,000 | 1,000–16,000 |
| RAW cash (mGC) | 40,000,000 | 10,000,000–160,000,000 | 10,000,000–160,000,000 |
| PART quantity (PART units) | 1,500 | 375–6,000 | 375–6,000 |
| PART cash (mGC) | 43,200,000 | 13,500,000–216,000,000 | **10,800,000–172,800,000** |

P20 selects the PART reserve in [part_price.py](../../econ/part_price.py#L32). The run supplies `pools` and `genesis_sink` to `OverrideEconomy` at [part_price.py](../../econ/part_price.py#L101). That constructor replaces live reserves and recomputes supply and resource accounting at [variants.py](../../econ/harness/variants.py#L38). Swap validation reads the module-level `LIMITS`, sourced from the baseline AMM table through `BASE`, and compares both post-swap legs at [model.py](../../econ/harness/model.py#L15), [model.py](../../econ/harness/model.py#L275), and [config.py](../../econ/harness/config.py#L27). The genesis override never changes that table. Its values are in [baseline_ruleset.json](../../econ/baseline_ruleset.json) under `amm.pools`.

`ref/derive_p20.py` independently reads the base table and computes the production endpoints with integer `genesis / 4` and `genesis * 4`. See [p20-arithmetic.json](ref/p20-arithmetic.json). Relative to the experiment, production allows another 2,700,000 mGC at the low end and removes 43,200,000 mGC at the high end of the PART cash range. A positive-output trade can therefore differ at `RESERVE_BOUND` even with identical pre-trade state and inputs. Replay and development calibration must use the committed candidate limits. The effect frequency and size are unmeasured.

**Frozen text.** `ETHWorld/docs/RULESET.md` §5 “Reserve bounds” gives “PART pool GC | 13,500 | 216,000.” `NPC_ECONOMY_PROPOSAL_REV4.md` §Exact P20 candidate parameter table carries those values in mGC. Owner directive §3 B01 overrides them on the 0.9 branch. Keep the 0.8 table and its evidence bytes.
