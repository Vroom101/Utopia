# Target buys and rejection precedence

The `EXACT_OUT` label identifies a normal BUY swap whose intent floor is the requested target. The production engine settles its forward output. The inverse helper finds an input for *at least* the target. Its padded variant can buy more. The P20 Ruleset gives post-swap bounds and does not define a separate exact-output action in its AMM section. [Engine swap](../../../crates/economy-engine/src/actions.rs#L58) · [Native inverse and padding](../../../crates/native-agent/src/wave3/amm.rs#L94) · [Ruleset AMM](../../../docs/RULESET_0_9.md#L19)

## Ceiling jumps outside the accepted P20 domain

For RAW, `RAW-BUY-target-ceiling-overshoot-reserve-bound-ceiling` starts at 1,002 RAW and 333 mGC. A target of one RAW has a ceiling input of 1 mGC and a native forward quote of two RAW. The engine rejects that intent with `RESERVE_BOUND`, charges 1,000 mGC, and emits no swap fill. The hypothetical next pool would hold 1,000 RAW and 334 mGC. The requested output, paid swap input and delivered output are separate in the trace. PART reproduces the same shape at 377 PART and 125 mGC. [Vectors](../test/vectors/swap_vectors.json#L1) · [Probe construction](src/targets.rs#L25) · [Reserve guard](../../../crates/economy-engine/src/actions.rs#L82)

A ceiling-only overshoot cannot settle under P20. For any accepted buy, the prior quantity `Q` is at most `maxReserveQty + swapQtyCap` and the prior cash `C` is at least `minReserveMgc - maxBuyInputMgc`. The unfloored forward output rises by at most `997*Q/(1000*C)` per added mGC, which is below one with either pool's limits. Its floor can cross a positive target only one unit at a time. The minimal input reaching a target therefore reaches that target exactly in the accepted domain. [Forward curve](../../../crates/native-agent/src/wave3/amm.rs#L36) · [P20 limits](../../../docs/normative/B04_P20_RULESET_SPEC.md#L55) · [Engine guards](../../../crates/economy-engine/src/actions.rs#L66)

## Rejection precedence

For `RAW-BUY-fee-before-params`, zero input and Seat cash of 999 mGC give `NO_FEE_CASH`. The engine never reaches the swap's parameter guard. With cash for the fee, a one-mGC buy at the cash ceiling with `minOut = 1` gives `ZERO_OUTPUT` before checking the cash bound or slippage. `maskedCodes` records the later guards in each probe. [Probes](src/targets.rs#L112) · [Fee gate](../../../crates/economy-engine/src/actions.rs#L10) · [Curve guard order](../../../crates/economy-engine/src/actions.rs#L66) · [Vectors](../test/vectors/swap_vectors.json#L1)

## Padded target buy with accepted overshoot

The smallest accepted target with an overshoot in this corpus is 52 RAW, case `RAW-BUY-target-random-04-padded-200`. The initial pool is 8,670 RAW and 10,567,155 mGC. The ceiling input is 63,953 mGC. The 200 bps variant requests and pays 65,233 mGC, gets 53 RAW, and leaves 8,617 RAW and 10,632,388 mGC in the pool. The action separately pays 1,000 mGC. This matches the forward engine and the at-least semantics of the quote helper. [Observed case](../test/vectors/swap_vectors.json#L1) · [Padded helper](../../../crates/native-agent/src/wave3/amm.rs#L108) · [Settlement posting](../../../crates/economy-engine/src/actions.rs#L102)
