# P20_PRICE_IMPACT_ENFORCEMENT_GAP

Status: finding confirmed by semantic inspection of the Engine and verifier swap paths; owner review requested. No economic change is made or proposed in U1.

## Finding

The P20 Ruleset declares `amm.genesisImpactLimitBps = 350`. No executable component enforces a percentage price-impact limit.

## Evidence (revision 98cd82a417d1d3c339973b5539fe52b21158aafa)

| Component | Result | How checked |
| --- | --- | --- |
| Rust sources under `crates/` (engine, native agent, verifier, runner, shared schema) | The words "impact" and "Impact" occur in no `.rs` file. | Case-sensitive search of `crates/**/*.rs` for `impact|Impact`: no matches. A search for `genesis_impact` / `ImpactLimit` also found no Rust match. |
| Engine swap | Checks, in order: fee cash, params, quantity/input cap, balance, zero output, output cap, reserve bounds, slippage (`minOut`). No impact check. | `crates/economy-engine/src/actions.rs:58-122`, see `NATIVE_AMM_SPECIFICATION.md` rejection table. |
| Native agent quote helpers | Same curve, caps and bounds only. | `crates/native-agent/src/wave3/amm.rs`, `rules.rs`. |
| Independent verifier | `Replay::swap` mirrors the engine; no impact check. | `crates/verifier/src/replay/settlement.rs:165-223`. |
| Normative documents | `B04_P20_RULESET_SPEC.md:55` lists the field under "Accounting" with no enforcement rule. A case-insensitive search of `docs/` for "impact" found no other normative mention. | grep |
| Schemas and fixtures | The field is required and carried (`schemas/retail/ruleset.schema.json`, golden Ruleset fixtures) but only validated as a value. | grep |

## Semantic inspection (beyond lexical search)

A lexical search alone cannot show absence, so the swap and replay paths were read in full.

- `Engine::swap` (`crates/economy-engine/src/actions.rs:58-123`) reads from `rules["amm"]` only `feeMultiplier`, `feeDenominator` and, per pool, `swapQtyCap`, `maxBuyInputMgc`, `minReserveQty`, `maxReserveQty`, `minReserveMgc`, `maxReserveMgc`. It computes the output, then tests `output == 0`, output cap, post-swap reserve bounds and `output < minimum`. There is no comparison of reserves or price against genesis values, no reserve-ratio arithmetic and no basis-point arithmetic.
- `Replay::swap` (`crates/verifier/src/replay/settlement.rs:165-224`) reads the same set of fields and applies the same checks in the same order, plus a post-swap `k` non-decrease check. It has no impact test either.
- `shared-schema::ruleset::validate` touches `amm.pools.*` bounds only (`crates/shared-schema/src/ruleset.rs:40-65,167`); it does not read `genesisImpactLimitBps`.
- The only basis-point arithmetic in `crates/` is in the native agent (`tolerance_bps`, `haircut_bps`, `fixed_cover_bps`, `swapToleranceBps`), used for the agent's own padding and planning, not for admission.

## Agreement

Engine, agent helpers and verifier agree: none enforces the field. The Engine and verifier do not disagree, so this is not a compatibility blocker for U1. The disagreement is between the declared parameter and all executable components.

## Effective guards

The pool quantity and cash bounds (25% to 400% of genesis per leg), the per-direction caps, and `minOut` limit single-swap price movement in practice.

## U1 treatment

The hook reproduces the actual native behaviour and adds no impact check. Adding one would change accepted fills and rejection precedence, which needs an owner-approved Ruleset decision.

## Open questions for the owner

1. Is `genesisImpactLimitBps` intended to be enforced, or is it a vestigial accounting parameter?
2. If it is to be enforced, which price reference and rejection precedence apply? That requires a Ruleset amendment and changes to the Engine, verifier and agent helpers together.
