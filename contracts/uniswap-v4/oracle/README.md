# Uniswap v4 native swap oracle

Run the following from the repository root in PowerShell. This tests the genesis settlements, generates the vectors twice, and compares the SHA-256 digest for each file. SplitMix64 starts from global seed `6138792565126750020` (`0x55315F5032305F44`). Each row's seed is the first SplitMix64 draw from the global seed XOR the FNV-1a hash of its UTF-8 ID. Random target requests share a draw across quote variants, using the target ID without the quote suffix. Sequence requests use the seeds of their own action IDs. [Seed derivation](src/main.rs#L190) · [Arithmetic sampling](src/coverage.rs#L29) · [Target sampling](src/targets.rs#L25) · [Sequence sampling](src/sequences.rs#L9) · [Lockfile](Cargo.lock#L1)

```powershell
$ErrorActionPreference = 'Stop'
$env:CARGO_TARGET_DIR = Join-Path $env:TEMP 'agentcapital-uniswap-v4-oracle'
$env:CARGO_INCREMENTAL = '0'
$manifest = 'contracts/uniswap-v4/oracle/Cargo.toml'
$paths = 'swap_vectors.json','arithmetic_vectors.json','sequence_vectors.json' | ForEach-Object { Join-Path 'contracts/uniswap-v4/test/vectors' $_ }
cargo test --release --locked --offline --manifest-path $manifest
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo run --release --locked --offline --manifest-path $manifest
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$first = @((Get-FileHash -Algorithm SHA256 -LiteralPath $paths).Hash)
cargo run --release --locked --offline --manifest-path $manifest
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$second = @((Get-FileHash -Algorithm SHA256 -LiteralPath $paths).Hash)
for ($i = 0; $i -lt $paths.Count; $i++) {
    if ($first[$i] -ne $second[$i]) { throw "SHA-256 changed for $($paths[$i])" }
    Write-Output "$($paths[$i]) $($second[$i].ToLowerInvariant())"
}
```

Each isolated request uses a fresh 0.9 RECORD state derived from the retail fixtures and the golden P20 ruleset. The state carries the selected reserve and Seat balances, with the FEE sink adjusted to conserve total mGC. The scenario supplies no RAW shock. Public `economy_engine::step` collects each swap INTENT and calls the private swap through action resolution. The trace reads admission and reason from the outcome event, fill amounts and reserves from `SWAP_EXECUTED`, and the separate fee from `LEDGER_TRANSFER` with reason `ACTION_FEE`. The quote comparison for funded exact-input cases is a cross-check. [Request and extraction](src/settlement.rs#L28) · [Public step](../../../crates/economy-engine/src/lib.rs#L248) · [Native resolution](../../../crates/economy-engine/src/actions.rs#L4) · [Cross-check](src/main.rs#L87)

`EXACT_OUT` labels a **target-buy experiment**. Its action is the native exact-input swap with `minOut = requestedOut`. The debit requested in the intent is selected by `buy_input_ceiling` or `buy_exact_units` at 0 or 200 bps. `requiredInput` is the ceiling, `actualInput` and `actualOut` are the settled amounts, and `overshoot` is the accepted delivery minus the target. On rejection the settled amounts are `"0"` and overshoot is null. `candidateOut` is an `out_for` cross-check, including where the engine short-circuits. There is no separate native exact-output action. No provisional-rule rows are included. [Target construction](src/targets.rs#L64) · [Quote helpers](../../../crates/native-agent/src/wave3/amm.rs#L94) · [Native intent](../../../schemas/retail/common.schema.json#L345) · [Counterexamples](COUNTEREXAMPLES.md)

## Vector encoding

- Each settled row retains the original reserve, request and `expect` fields. `request` supplies the action type, and the pool, direction, amount and floor come from `pool`, `direction`, `amountIn` and `minOut`. The native direction is lowercase. All integer values, including seeds, are decimal strings. [Vector encoding](src/main.rs#L118) · [Intent encoding](src/main.rs#L144) · [File encoding](src/main.rs#L215)
- `seats` contains the Seat immediately before action resolution, immediately after resolution, and at the Turn's RECORD. Each is `[cashMgc, RAW, PART, GOODS]`. The first two are replayed from initial state and the observed fee, cash transfer and swap payload. The last comes from the returned state, after mandatory charges or bankruptcy. `feeMgc` is the separate action fee and `feeOnReject` says whether the action was rejected after it paid the fee. [Trace extraction](src/settlement.rs#L166) · [Mandatory charges](../../../crates/economy-engine/src/charges.rs#L4)
- `events` lists per-action economic event types in order. A `SWAP_EXECUTED` entry is the tuple `[type, seat, intentIndex, pool, direction, amountIn, amountOut, previousQty, previousMgc, newQty, newMgc]`, preserving all native payload values. A `LEDGER_TRANSFER` before the swap is the action fee, followed by the swap cash transfer if accepted. In a multi-intent Turn, all collection events precede settlement. `unreachable` lists quote attempts that could not produce an intent and precedence probes whose later code was masked, with the reason and the observed controlling code where applicable. [Event encoding](src/settlement.rs#L199) · [Collection](../../../crates/economy-engine/src/collection.rs#L103) · [Guard probes](src/targets.rs#L112)
- The 200 sequences each carry 3 to 12 actions against a single pool with both directions in each sequence. Batches honor the P20 cap of three economic intents per Seat per Turn and consume the preceding RECORD on the next Turn. The trace checks every accepted reserve product for non-decrease, reconciles action-level balances against the RECORD, and records the separate per-Turn mandatory charges. [Sequence construction](src/sequences.rs#L9) · [P20 caps](../../../docs/RULESET_0_9.md#L42) · [Reconciliation](src/settlement.rs#L234)

## Coverage

The isolated files contain 11,328 settled requests. That includes 10,000 random arithmetic cases, 1,000 additional accepted settlements, 120 exact-input boundary and funding probes, and 208 target buys. The 200 sequences contributed 1,500 additional settled actions. [Isolated vectors](../test/vectors/swap_vectors.json#L1) · [Arithmetic vectors](../test/vectors/arithmetic_vectors.json#L1) · [Sequence vectors](../test/vectors/sequence_vectors.json#L1)

| Status or rejection code | Isolated | Sequence actions |
| --- | ---: | ---: |
| ACCEPTED | 6,667 | 1,149 |
| REJECTED | 4,661 | 351 |
| INPUT_CAP | 436 | 0 |
| INSUFFICIENT_BALANCE | 6 | 0 |
| NO_FEE_CASH | 4 | 0 |
| OUTPUT_QTY_CAP | 1,417 | 0 |
| PARAMS | 800 | 200 |
| QTY_CAP | 472 | 0 |
| RESERVE_BOUND | 644 | 0 |
| SLIPPAGE | 635 | 151 |
| ZERO_OUTPUT | 247 | 0 |
| UNREACHABLE | 88 | 0 |

Four isolated `INSUFFICIENT_BALANCE` cases are buys and two are sells. Each paid the action fee. The four `NO_FEE_CASH` cases paid zero and the earlier fee guard masked `PARAMS` or `QTY_CAP`. All 351 sequence rejections paid the action fee. [Funding probes](src/targets.rs#L112) · [Isolated vectors](../test/vectors/swap_vectors.json#L1) · [Sequence vectors](../test/vectors/sequence_vectors.json#L1)

| UNREACHABLE code | Native quote stopped before submission | Earlier native guard masked the code |
| --- | ---: | ---: |
| INPUT_CAP | 28 | 0 |
| INSUFFICIENT_BALANCE | 0 | 2 |
| OUTPUT_QTY_CAP | 6 | 0 |
| PARAMS | 18 | 2 |
| QTY_CAP | 0 | 2 |
| RESERVE_BOUND | 16 | 6 |
| SLIPPAGE | 0 | 8 |
| Total | 68 | 20 |

The `unreachable` array lists all 88 IDs and their reasons. The quote-stage and masked-guard columns count probes independently of the engine admission totals. [Unreachable probes](../test/vectors/swap_vectors.json#L1) · [Quote-stage recording](src/targets.rs#L64) · [Masked guards](src/targets.rs#L112)

| Target-buy quote | Accepted | Rejected by engine | Accepted overshoots |
| --- | ---: | ---: | ---: |
| Ceiling | 62 | 22 | 0 |
| Padded, 0 bps | 62 | 0 | 0 |
| Padded, 200 bps | 62 | 0 | 8 |
| Total | 186 | 22 | 8 |

The ceiling submissions that rejected returned 14 `INPUT_CAP` and eight `RESERVE_BOUND` results. There were no funded exact-input quote cross-check mismatches. [Target vectors](../test/vectors/swap_vectors.json#L1) · [Arithmetic vectors](../test/vectors/arithmetic_vectors.json#L1) · [Counterexamples](COUNTEREXAMPLES.md)

## Reproducibility

Both release runs produced the same SHA-256 digest for each file. Together the three compact JSON files use 7,729,646 bytes.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| [swap_vectors.json](../test/vectors/swap_vectors.json#L1) | 902,433 | `a4965ba999148b8d0b7a0b5602568dbc7e4f965feffcd0594a93f17988038177` |
| [arithmetic_vectors.json](../test/vectors/arithmetic_vectors.json#L1) | 5,842,832 | `54bb4c1e2c506ffeb0ba803e417194d0537d55efee114bafc1c3a514c16eda0d` |
| [sequence_vectors.json](../test/vectors/sequence_vectors.json#L1) | 984,381 | `7729e92e1ef11752645fa7ca722ce27d77ab1cd033c5b7ee475dcc8f47f65fac` |


## RAW reserve shocks

Run this PowerShell block from the repository root. It checks the three existing vectors against their supplied baselines, generates `shock_vectors.json` twice, and compares all four SHA-256 digests. The example writes only the shock vector file, so the swap generator and its normal entry point stay separate. [Shock example](examples/shock_vectors.rs#L6) · [Swap generator](src/main.rs#L236)

```powershell
$ErrorActionPreference = 'Stop'
$env:CARGO_TARGET_DIR = Join-Path $env:TEMP 'agentcapital-uniswap-v4-oracle'
$env:CARGO_INCREMENTAL = '0'
$manifest = 'contracts/uniswap-v4/oracle/Cargo.toml'
$dir = 'contracts/uniswap-v4/test/vectors'
$baseline = [ordered]@{
    'swap_vectors.json' = 'a4965ba999148b8d0b7a0b5602568dbc7e4f965feffcd0594a93f17988038177'
    'arithmetic_vectors.json' = '54bb4c1e2c506ffeb0ba803e417194d0537d55efee114bafc1c3a514c16eda0d'
    'sequence_vectors.json' = '7729e92e1ef11752645fa7ca722ce27d77ab1cd033c5b7ee475dcc8f47f65fac'
}
foreach ($name in $baseline.Keys) {
    if ((Get-FileHash -LiteralPath (Join-Path $dir $name)).Hash -ne $baseline[$name]) {
        throw "$name differs from the supplied baseline"
    }
}
$names = @($baseline.Keys) + 'shock_vectors.json'
$paths = $names | ForEach-Object { Join-Path $dir $_ }
cargo run --release --locked --offline --manifest-path $manifest --example shock_vectors
if ($LASTEXITCODE -ne 0) { throw 'First shock generation failed' }
$first = @((Get-FileHash -LiteralPath $paths).Hash)
cargo run --release --locked --offline --manifest-path $manifest --example shock_vectors
if ($LASTEXITCODE -ne 0) { throw 'Second shock generation failed' }
$second = @((Get-FileHash -LiteralPath $paths).Hash)
for ($i = 0; $i -lt $names.Count; $i++) {
    $name = $names[$i]
    if ($first[$i] -ne $second[$i] -or ($baseline.Contains($name) -and $second[$i] -ne $baseline[$name])) {
        throw "SHA-256 mismatch for $name"
    }
    Write-Output "$name $($second[$i].ToLowerInvariant())"
}
```

The generator bootstraps a retail RECORD through `economy_engine::step` with the golden P20 ruleset. Each shock is supplied as resolved `scenarioContext.rawShock`, the same input shape produced by the retail Scenario runner. The engine applies it during START, before observations and settlement. Shock quantities come from the emitted `SHOCK_APPLIED` payload. The generator checks the requested floor division and both B01 clamps against the observed payloads. [Request construction](examples/shock_vectors/generator.rs#L61) · [Scenario runner](../../../crates/match-runner/src/retail_scenario.rs#L172) · [START ordering](../../../crates/economy-engine/src/lib.rs#L185) · [Shock checks](examples/shock_vectors/generator.rs#L345) · [B01](../../../docs/normative/B01_POOL_BOUNDS.md#L3)

`cases` contains 144 boundary cases covering both directions at every integer magnitude from 5% to 10%, plus 100 random shocks. `sequences` contains 100 pairs of consecutive Turns, each carrying a START shock and one to four swaps. Four-swap Turns distribute the intents across two Seats to respect the cap of three intents per Seat. The second Turn consumes the first Turn's RECORD. The trace captures both pools and all Seat cash and inventories, checks that shock-only requests preserve RAW cash, PART reserves and Seat balances, and reconciles total cash supply and swap reserve transitions in every Turn. [Coverage construction](examples/shock_vectors/generator.rs#L397) · [Sequences](examples/shock_vectors/generator.rs#L290) · [Turn cap](../../../docs/normative/B04_P20_RULESET_SPEC.md#L62) · [Trace checks](examples/shock_vectors/generator.rs#L155)

The seed is `6138792565126750020`. Case and Turn IDs use the same UTF-8 FNV-1a plus SplitMix64 seed derivation as the swap vectors. All JSON integers are decimal strings. [Shock seeds](examples/shock_vectors/generator.rs#L254) · [Swap seeds](src/main.rs#L208)

| Scope | DRAIN | INJECT | Realized positive | Realized zero |
| --- | ---: | ---: | ---: | ---: |
| Isolated | 121 | 123 | 211 | 33 |
| Sequence Turns | 100 | 100 | 193 | 7 |
| Total | 221 | 223 | 404 | 40 |

All 40 zero-realized shocks emitted `SHOCK_APPLIED`. There were 356 non-exact request divisions, and the sequences settled 476 accepted and 24 rejected swaps. Both directions at 4% and 11% are recorded as four `UNREACHABLE` probes because the retail validator returned `RULESET_RANGE` before START. Every emitted shock agreed with the documented P20 clamps. [Shock vectors](../test/vectors/shock_vectors.json#L1) · [Retail range validation](../../../crates/economy-engine/src/retail.rs#L56) · [P20 limits](../../../docs/normative/B04_P20_RULESET_SPEC.md#L58)

The two shock runs produced the same 1,744,574-byte file. All four hashes matched across the runs, including the supplied baseline hashes for the three swap files listed above. [Swap baselines](#reproducibility)

| File | SHA-256 |
| --- | --- |
| [shock_vectors.json](../test/vectors/shock_vectors.json#L1) | `e0ce89165b15b36b6fa82ed5fd1f1d3dde30aafe0cdd2d0c4b0ef692c1ca361d` |
