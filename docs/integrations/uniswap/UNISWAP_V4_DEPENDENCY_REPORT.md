# Uniswap v4 dependency report

Phase U1 · Retrieved 2026-12-04

## Releases and recommended pins

| Upstream | Latest GitHub release and tag status | Recommended U1 checkout |
| --- | --- | --- |
| Uniswap v4-core | Stable release and only tag `v4.0.0` → `e50237c43811bd9b526eff40f26772152a42daba`. [Releases][core-releases] · [tags and commits][core-tags] | `d153b048868a60c2403a3ef5b2301bb247884d46` (OpenZeppelin's core gitlink, package metadata `1.0.2`). [OZ gitlinks][oz-lib] · [core package][core-package] |
| Uniswap v4-periphery | No GitHub releases or Git tags were listed. Observed HEAD `c6e4754dab11bd38c6f08ac51c3c868569e93d64` reports package version `1.0.4`. [Releases][periphery-releases] · [tag refs][periphery-tags] · [HEAD as observed][periphery-head] | `7ebd04b161745b75ed0c24ba2df3bc7c25f65606` (OpenZeppelin's periphery gitlink, package metadata `1.0.3`). [OZ gitlinks][oz-lib] · [periphery package][periphery-package] |
| OpenZeppelin uniswap-hooks | Latest stable release `v1.1.1` → `bd5287c4a9f5c22c2393f7587a9b357662916115`. Newest prerelease `v1.3.0-rc.0` → `b5f10574f943911635754dd76ed6ce95858b7d93`. GitHub also marks the numerically higher `v1.2.0` and `v1.2.1` releases as prereleases. [Release records][oz-releases] · [tags and commits][oz-tags] | Stable-release commit `bd5287c4a9f5c22c2393f7587a9b357662916115`. Its `package.json` says `1.2.1`. [Stable release][oz-stable] · [package metadata][oz-package] |

OpenZeppelin's stable and newest prerelease Git trees pin the same exact v4-core and v4-periphery commits through submodule gitlinks. The stable npm manifest declares compatible ranges `^1.0.2` and `^1.0.3`, respectively. Periphery carries its own nested v4-core gitlink at `59d3ecf53afa9264a16bba0e38f4c5d2231f80bc`. Use one explicit `@uniswap/v4-core/` remapping to the top-level U1 pin so all imports resolve the same Solidity types. In particular, the core release tag predates `src/types/PoolOperation.sol`, which the stable OpenZeppelin hook imports. [Stable gitlinks][oz-lib] · [prerelease gitlinks][oz-rc-lib] · [manifest][oz-package] · [periphery gitlinks][periphery-lib] · [core tag types][tag-types] · [pinned operation types][operations] · [OZ imports][oz-curve]

## Compiler and licenses

| Dependency | Solidity and EVM requirements | License |
| --- | --- | --- |
| v4-core release and U1 pin | `PoolManager.sol` pins Solidity `0.8.26` exactly. Both upstream default profiles target Cancun and enable `via_ir`. Both also define a debug profile with IR disabled. The manager lock and per-account deltas use transient storage (`TLOAD` and `TSTORE`), so execution needs an EVM supporting those opcodes. [Release manager][tag-manager] · [release profile][tag-foundry] · [pinned manager][manager] · [pinned profile][core-foundry] · [lock][lock] · [delta storage][currency-delta] | File-specific BUSL-1.1 and MIT. PoolManager and the Pool library carry BUSL-1.1. Hooks, IPoolManager, PoolKey and BeforeSwapDelta carry MIT. [License split][core-license-readme] · [manager][manager] · [Pool][pool] · [Hooks][hooks] · [interface][manager-interface] · [PoolKey][pool-key] · [delta type][before-delta] · [MIT text][core-mit] |
| v4-periphery | PositionManager pins `0.8.26` exactly. The U1 HookMiner source uses `^0.8.21`. The U1 pin and observed HEAD default profiles use Solidity `0.8.26`, Cancun and IR. [PositionManager][posm] · [HookMiner][miner] · [pinned profile][periphery-foundry] · [HEAD profile][periphery-head-foundry] | Repository MIT text, with file-specific notices. The selected HookMiner and PositionManager are MIT. The external `IWstETH` interface at the U1 pin declares GPL-3.0. [License][periphery-license] · [HookMiner][miner] · [PositionManager][posm] · [IWstETH][periphery-gpl] |
| OpenZeppelin uniswap-hooks | Both inspected tags use `^0.8.26` on BaseCustomCurve and BaseCustomAccounting, with Solidity `0.8.26`, optimizer enabled at 200 runs, and Cancun in their Foundry profiles. [Stable curve][oz-curve] · [stable accounting][oz-accounting] · [stable profile][oz-foundry] · [RC curve][oz-rc-curve] · [RC accounting][oz-rc-accounting] · [RC profile][oz-rc-foundry] | MIT for the selected bases and both inspected release snapshots. [Stable license][oz-license] · [RC license][oz-rc-license] |

The BUSL-1.1 text in both core snapshots specifies **the earlier of June 15, 2027 and a date specified at `v4-core-license-date.uniswap.eth`**, with MIT as the change license. Its terms also provide for conversion on the fourth anniversary of first public distribution of a specific version if earlier. Before conversion, the text permits non-production use and points to `v4-core-license-grants.uniswap.eth` for additional uses. Any ENS-specified date or applicable additional use grant is **UNVERIFIED**. [Release BUSL text][tag-busl] · [pinned BUSL text][core-busl]

AgentCapital already sets `solc_version = "0.8.26"` and `evm_version = "cancun"` (`contracts/foundry.toml:1–7`). On 2026-12-04, a scratch build under `%TEMP%` used local Forge 1.10.0 (`forge --version`, build commit `083e22994195d6a7e3ad3104d0b57f478c9b9062`) and compiled the pinned PoolManager, a concrete BaseCustomCurve smoke contract, and HookMiner together with IR off and optimizer off, IR off and optimizer on (200 runs), and IR on with optimizer on (200 runs). The release-tag PoolManager also compiled with IR and the optimizer disabled and in a separate IR build with 44,444,444 optimizer runs. [Core default/debug settings][tag-foundry] · [pinned core settings][core-foundry] · [OZ settings][oz-foundry]

IR was optional for those compile targets. For a local fixture that deploys PoolManager, enable the optimizer. The U1 pin's runtime bytecode measured 34,623 bytes with IR and the optimizer disabled. With the optimizer enabled at 200 runs, Forge's `build --sizes` reported 19,766 bytes without IR and 17,151 bytes with IR, both within its 24,576-byte runtime limit. The unoptimized artifact exceeded that limit. Runtime deployment, full upstream suites, deployment bytecode reproduction and compatibility with deployed Sepolia bytecode are **UNVERIFIED**. [Pinned core profile][core-foundry] · [PoolManager source][manager]

## PoolManager, pool identity and permissions

PoolManager is a singleton with a mapping from `PoolId` to concentrated-liquidity pool state, a shared settlement ledger and ERC-6909 currency claims. Pool initialization calls the enabled hook around core initialization and takes a valid `sqrtPriceX96`. The caller supplies the full `PoolKey` on operations. Its ABI encoding is hashed to identify the pool. [Protocol overview][overview] · [PoolManager architecture][manager-identity] · [PoolId][pool-id] · [price bounds][tick-math]

| PoolKey field | Constraint for U1 |
| --- | --- |
| `currency0`, `currency1` | Strict ascending numeric address order. Equal currencies revert. Determine RAW/PART and GC trade direction from their sorted addresses. [PoolKey][pool-key] · [initialization checks][manager-identity] |
| `fee` | `uint24` static LP fee in pips up to `1_000_000`, or exactly `0x800000` for a dynamic fee. Use static `0` for U1. [PoolKey][pool-key] · [LP fee library][lp-fee] |
| `tickSpacing` | `int24`, valid range 1–32,767. Concentrated-liquidity position ticks align to it. Choose a valid value and keep it fixed in the pool key. [PoolKey][pool-key] · [TickMath][tick-math] |
| `hooks` | Hook contract address whose low 14 bits encode the enabled callbacks. The hook address is part of the pool identity. [PoolKey][pool-key] · [PoolId][pool-id] · [flag validation][hooks-flags] |

| Bit | Permission | Bit | Permission |
| ---: | --- | ---: | --- |
| 13 | `BEFORE_INITIALIZE` | 6 | `AFTER_SWAP` |
| 12 | `AFTER_INITIALIZE` | 5 | `BEFORE_DONATE` |
| 11 | `BEFORE_ADD_LIQUIDITY` | 4 | `AFTER_DONATE` |
| 10 | `AFTER_ADD_LIQUIDITY` | 3 | `BEFORE_SWAP_RETURNS_DELTA` |
| 9 | `BEFORE_REMOVE_LIQUIDITY` | 2 | `AFTER_SWAP_RETURNS_DELTA` |
| 8 | `AFTER_REMOVE_LIQUIDITY` | 1 | `AFTER_ADD_LIQUIDITY_RETURNS_DELTA` |
| 7 | `BEFORE_SWAP` | 0 | `AFTER_REMOVE_LIQUIDITY_RETURNS_DELTA` |

The mask is `0x3fff`. A return-delta bit requires its callback bit. The minimal swap-only combination is `0x0088`. BaseCustomCurve also enables before-initialize and before-add/remove liquidity, giving `0x2a88`. BaseHook validates the address against the declared permissions at construction. Mine a CREATE2 salt with HookMiner using the actual deploying contract, final creation bytecode, and ABI-encoded constructor arguments. It looks for an address with the exact desired masked bits and empty code. Recompute for any change to those inputs and assert the deployed address locally. HookMiner is under `src/utils/` at the U1 periphery pin and `test/shared/` at the observed HEAD. [Flags and validation][hooks-flags] · [BaseHook][oz-base] · [curve permissions][oz-permissions] · [pinned HookMiner][miner] · [HEAD HookMiner][miner-head]

## Swap deltas and bypassing the core curve

PoolManager rejects an original `amountSpecified` of zero and checks that the pool is initialized. It calls `beforeSwap` when permitted, passing the manager's immediate swap caller as `sender`. The callback returns its selector, a `BeforeSwapDelta`, and an LP fee override word. Core validates the selector and 96-byte response and uses the returned delta only with `BEFORE_SWAP_RETURNS_DELTA`. It adds the specified field to the original amount and rejects crossing from exact-in to exact-out or vice versa. An adjusted amount of exactly zero is allowed. [Swap entry point][manager-swap] · [hook dispatch and response check][hooks-swap] · [hook interface][hook-interface]

`BeforeSwapDelta` packs two signed `int128` values into one `int256`. The upper half is specified and the lower half unspecified, both sign-extended on extraction. `zeroForOne = true` means currency0 is input and currency1 is output. In a full custom fill, the hook collects input and pays output. Its return values have the following signs. [Packing][before-delta] · [operation types][operations] · [OZ swap implementation][oz-swap]

| Mode | `zeroForOne` | Specified currency | Unspecified currency | Hook return `(specified, unspecified)` |
| --- | --- | --- | --- | --- |
| Exact in, original amount `-in` | true | currency0 input | currency1 output | `(+in, -out)` |
| Exact in, original amount `-in` | false | currency1 input | currency0 output | `(+in, -out)` |
| Exact out, original amount `+out` | true | currency1 output | currency0 input | `(-out, +in)` |
| Exact out, original amount `+out` | false | currency0 output | currency1 input | `(-out, +in)` |

BaseCustomCurve calls the derived `_getUnspecifiedAmount` for the opposite leg and sets the specified delta to `-amountSpecified`. The adjusted core amount is then zero. The manager still enters its core swap function, but the pool returns zero balance delta and zero protocol accrual before price-limit checks and tick traversal. Core maps the hook delta back into currency0/currency1 order and subtracts it from the core swap delta to produce the caller's delta. Caller input is negative (debt), and caller output is positive (credit). If enabled, an `afterSwap` returned delta adds to the unspecified hook field. U1 should leave that permission off. [OZ swap][oz-swap] · [zero-amount branch][pool-zero] · [delta routing][hooks-swap] · [manager posting and core event][manager-swap]

For each swap, OZ's `take(..., true)` mints ERC-6909 claims to the hook for gross input, and `settle(..., true)` burns the hook's output claims. These operations post matching temporary debts and credits for the hook, which the manager offsets with the hook's returned delta. The swap caller separately pays and receives the underlying currencies or uses claims through its settlement path. Core skips the callbacks when the hook itself calls `swap`, so use a separate unlock/swap caller for U1. [OZ swap][oz-swap] · [CurrencySettler][oz-settler] · [dispatch][hooks-swap] · [manager posting][manager-swap] · [claims and settlement][manager-settle]

## Unlock, settlement and liquidity

1. A router or liquidity entry point calls `unlock(data)`. PoolManager opens its transient lock and calls `unlockCallback(data)` on that caller. Nested unlock attempts revert. Swaps and native v4 liquidity modifications require the unlocked state. [Manager lock and callback][manager-identity] · [liquidity and swap entry points][manager-liquidity]
2. During the callback, settle each ERC-20 debt with `sync(currency)`, a transfer of that ERC-20 into PoolManager, then `settle()`. The manager credits the actual increase from the snapshot to the caller. `settleFor(recipient)` credits the designated address. For native currency, reset the synced currency with `sync(address(0))` and pass the payment as ETH value. A claim burn can settle an existing debt without an ERC-20 transfer. [Sync, settle and burn][manager-settle] · [credit calculation][manager-account] · [OZ settlement helper][oz-settler]
3. Withdraw an underlying credit with `take(currency, recipient, amount)`, or mint ERC-6909 claims in its place. Both decrease the calling account's transient delta. Each **account × currency** must reach zero before unlock returns. Offsetting one account's debt with another account's credit, or netting across different currencies, leaves entries outstanding and reverts with `CurrencyNotSettled`. [Take/mint][manager-settle] · [delta storage][currency-delta] · [counter updates][manager-account] · [unlock check][manager-identity]

Core dispatches before/after add for positive `liquidityDelta` and before/after remove for zero or negative `liquidityDelta`. The native v4 modification returns the caller delta and accrued fees. An enabled after-hook return delta is booked to the hook and deducted from the caller. BaseCustomAccounting stores its first pool key, rejects external attempts to modify concentrated liquidity, and uses its own unlock callback to call manager `modifyLiquidity`, handle principal and settle accrued fees. Its self-call bypasses the liquidity callback guard. [Liquidity dispatch][hooks-liquidity] · [core liquidity entry point][manager-liquidity] · [OZ accounting callback][oz-account-callback] · [initialization and guards][oz-account-guards]

BaseCustomCurve inherits those guards and overrides the liquidity path. Its own unlock callback deposits underlying and mints hook claims for adds, and burns claims and transfers underlying for removes. Concentrated-liquidity positions stay untouched on this path. The derived hook supplies liquidity amounts and share mint/burn logic. Use one initialized hook instance per pool for RAW/GC and PART/GC with this base. Bind initialization to the intended key and authorized setup flow since the base records the first key it sees. [OZ curve liquidity][oz-curve-liquidity] · [derived methods][oz-curve-methods] · [initialization guard][oz-account-guards] · [share methods][oz-account-shares]

## Fees, parity and caveats

- **LP and protocol fees.** Core uses the stored LP fee or an eligible override for a dynamic pool. The override requires the `0x400000` marker. The protocol fee is directional, controller-set, initially zero and capped at 1,000 pips per direction. Core combines it with the LP fee as `protocol + LP - floor(protocol × LP / 1_000_000)` and splits fees on the input side of executed core steps. A full custom fill executes zero steps, so neither fee transfers value even if a controller later sets a nonzero protocol rate. Use a static zero LP fee and return a zero override to keep the configuration explicit. A nonzero core remainder changes these economics. [Hooks fee parsing][hooks-swap] · [LP fee flags][lp-fee] · [protocol controller][protocol-fees] · [directional fee math][protocol-math] · [fee initialization][pool-fees] · [core fee split][pool-fee-split] · [zero-amount branch][pool-zero]
- **Hook fee.** In this BaseCustomCurve revision, `_getSwapFeeAmount` supplies the `HookSwap` event's input-side fee field. Amounts actually taken and settled come from the original specified leg and the derived unspecified quote. Apply the native fee in the quote exactly once, with full gross input credited to reserves, and do not introduce a separate surcharge or payout. For U1, return zero for the separate event fee field until its reporting convention is defined. [OZ fee and transfers][oz-swap] · `crates/economy-engine/src/actions.rs:85–96`
- **Native parity.** Begin with the engine's exact-input operation. Port checked integer arithmetic and floor division in their original order, gross reserve updates, and the applicable input/output caps, reserve bounds, minimum output and zero-output rejection. Keep application-level balance and inventory constraints in the parity comparison. The exact-out rows describe v4 semantics. A U1 exact-output policy is **UNVERIFIED**, because the engine swap consumes `amountIn` and `minOut`. Budget for the signed `int128` limits of the hook and manager and verify the mapping from native quantity and milli-GC units before comparing results. Exercise both pool/direction combinations, rounding boundaries and insufficient reserves, and compare output, reserve changes and settlement deltas. [OZ casts][oz-swap] · [manager settlement casts][manager-settle] · `crates/economy-engine/src/actions.rs:58–115` · `crates/native-agent/src/wave3/amm.rs:1`
- **Price limits, quotes and observability.** The zero-core branch skips the concentrated-liquidity price-limit check and leaves core price/tick unchanged. Enforce application slippage with the hook or the swap caller. Core still emits `Swap` with its pre-hook zero amounts and a computed fee field, so use hook events and final deltas to observe the economic fill. StateView exposes core slot and liquidity data. Use the hook's reserve accounting to observe custom reserves. V4Quoter simulates via the swap path, so verify hook sender and hook-data assumptions against the selected caller. Sepolia quoting, routing and token behavior were **UNVERIFIED**. Fee-on-transfer or rebasing tokens need separate validation because settlement observes a balance change and curve math assumes an exact gross input. [Zero-amount branch][pool-zero] · [core event][manager-swap] · [OZ event][oz-swap] · [StateView][state-view] · [V4Quoter][quoter] · [settlement accounting][manager-account]

## Ethereum Sepolia deployment references

Addresses copied on **2026-12-04** from the official v4 deployments page, **Ethereum Sepolia, chain ID 11155111**. The original docs.uniswap.org URL redirects to Uniswap Developers. On-chain code, version equivalence with the source pins and router integration were **UNVERIFIED**. [Original deployments URL][deployments-original] · [official Sepolia table][deployments]

| Contract label in official docs | Address |
| --- | --- |
| PoolManager | `0xE03A1074c86CFeDd5C142C4F04F1a1536e203543` |
| PositionManager | `0x429ba70129df741B2Ca2a85BC3A2a3328e5c09b4` |
| Universal Router | `0x3A9D48AB9751398BbFa63ad67599Bb04e4BdF98b` |
| Universal Router 2.1.1 | `0x7dfd4f31be6814d2906bde155c3e1b146eac1468` |
| Universal Router 2.1.2 | `0x7E4f6c5e954Da5c61B3423D81E2277431Ac043f3` |
| Quoter | `0x68aFa8b853cAa7a2D40B0F6AEE5C4DbC147C8244` |
| StateView | `0xe1dd9c3fa50edb962e442f60dfbc432e24537e4c` |
| Permit2 | `0x000000000022D473030F116dDEE9F6B43aC78BA3` |

## Recommendation and reproducible installation

Use stable OpenZeppelin `BaseCustomCurve` for permission validation, swap-delta packing and claim settlement. Use pinned periphery HookMiner for local address mining. Implement AgentCapital's integer pricing, reserve and liquidity ownership policy, validation and slippage directly in the derived hook and its caller. BaseCustomAccounting on its own still invokes concentrated-liquidity position accounting. A smaller BaseHook implementation is appropriate if the prototype's reserve custody or pool lifecycle cannot fit BaseCustomCurve's single-pool claim model. The stable upstream README describes its hook code as unaudited. Treat runtime reserve parity and settlement tests as required evidence for this prototype. [BaseHook][oz-base] · [OZ curve][oz-curve] · [accounting path][oz-account-callback] · [HookMiner][miner] · [stable README][oz-readme] · `crates/economy-engine/src/actions.rs:58–115`

Commands for a future isolated Foundry project, with exact commit refs. The first three install the recommended graph. The final two expose the exact OZ Contracts and Solmate gitlinks used by the minimal scratch compile as top-level libraries. These install commands were **UNVERIFIED** as an end-to-end install and were not run in AgentCapital. Forge 1.10.0's local `forge install --help` documents `@rev=` and `--no-git`. [OZ gitlinks][oz-lib] · [core gitlinks][core-lib] · [periphery gitlinks][periphery-lib]

```powershell
forge install --no-git Uniswap/v4-core@rev=d153b048868a60c2403a3ef5b2301bb247884d46
forge install --no-git Uniswap/v4-periphery@rev=7ebd04b161745b75ed0c24ba2df3bc7c25f65606
forge install --no-git OpenZeppelin/uniswap-hooks@rev=bd5287c4a9f5c22c2393f7587a9b357662916115
forge install --no-git OpenZeppelin/openzeppelin-contracts@rev=fcbae5394ae8ad52d8e580a3477db99814b9d565
forge install --no-git transmissions11/solmate@rev=4b47a19038b798b4a33d9749d25e570443520647
```

For those top-level paths, use the explicit remappings below. The scratch build disabled automatic remapping detection to keep nested gitlinks from selecting a different core. A build importing the full PositionManager would also need its pinned Permit2 dependency and related remappings. [OZ remappings][oz-remappings] · [core remappings][core-remappings] · [periphery gitlinks][periphery-lib] · [PositionManager imports][posm]

```text
@uniswap/v4-core/=lib/v4-core/
@uniswap/v4-periphery/=lib/v4-periphery/
@openzeppelin/uniswap-hooks/=lib/uniswap-hooks/
@openzeppelin/contracts/=lib/openzeppelin-contracts/contracts/
solmate/=lib/solmate/
```

[core-releases]: https://github.com/Uniswap/v4-core/releases/tag/v4.0.0
[core-tags]: https://api.github.com/repos/Uniswap/v4-core/tags
[periphery-releases]: https://github.com/Uniswap/v4-periphery/releases
[periphery-tags]: https://api.github.com/repos/Uniswap/v4-periphery/git/matching-refs/tags
[periphery-head]: https://github.com/Uniswap/v4-periphery/blob/c6e4754dab11bd38c6f08ac51c3c868569e93d64/package.json#L1-L10
[oz-releases]: https://api.github.com/repos/OpenZeppelin/uniswap-hooks/releases
[oz-tags]: https://api.github.com/repos/OpenZeppelin/uniswap-hooks/tags
[oz-stable]: https://github.com/OpenZeppelin/uniswap-hooks/releases/tag/v1.1.1
[oz-lib]: https://github.com/OpenZeppelin/uniswap-hooks/tree/bd5287c4a9f5c22c2393f7587a9b357662916115/lib
[oz-rc-lib]: https://github.com/OpenZeppelin/uniswap-hooks/tree/b5f10574f943911635754dd76ed6ce95858b7d93/lib
[oz-package]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/package.json#L1-L31
[core-package]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/package.json#L1-L10
[periphery-package]: https://github.com/Uniswap/v4-periphery/blob/7ebd04b161745b75ed0c24ba2df3bc7c25f65606/package.json#L1-L10
[periphery-lib]: https://github.com/Uniswap/v4-periphery/tree/7ebd04b161745b75ed0c24ba2df3bc7c25f65606/lib
[core-lib]: https://github.com/Uniswap/v4-core/tree/d153b048868a60c2403a3ef5b2301bb247884d46/lib
[tag-types]: https://github.com/Uniswap/v4-core/tree/e50237c43811bd9b526eff40f26772152a42daba/src/types
[tag-manager]: https://github.com/Uniswap/v4-core/blob/e50237c43811bd9b526eff40f26772152a42daba/src/PoolManager.sol#L1-L2
[tag-foundry]: https://github.com/Uniswap/v4-core/blob/e50237c43811bd9b526eff40f26772152a42daba/foundry.toml#L1-L24
[tag-busl]: https://github.com/Uniswap/v4-core/blob/e50237c43811bd9b526eff40f26772152a42daba/licenses/BUSL_LICENSE#L8-L36
[core-foundry]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/foundry.toml#L1-L25
[core-busl]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/licenses/BUSL_LICENSE#L8-L36
[core-mit]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/licenses/MIT_LICENSE
[core-license-readme]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/README.md#license
[core-remappings]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/remappings.txt
[periphery-foundry]: https://github.com/Uniswap/v4-periphery/blob/7ebd04b161745b75ed0c24ba2df3bc7c25f65606/foundry.toml#L1-L25
[periphery-head-foundry]: https://github.com/Uniswap/v4-periphery/blob/c6e4754dab11bd38c6f08ac51c3c868569e93d64/foundry.toml#L1-L25
[periphery-license]: https://github.com/Uniswap/v4-periphery/blob/7ebd04b161745b75ed0c24ba2df3bc7c25f65606/LICENSE
[periphery-gpl]: https://github.com/Uniswap/v4-periphery/blob/7ebd04b161745b75ed0c24ba2df3bc7c25f65606/src/interfaces/external/IWstETH.sol#L1-L6
[posm]: https://github.com/Uniswap/v4-periphery/blob/7ebd04b161745b75ed0c24ba2df3bc7c25f65606/src/PositionManager.sol#L1-L40
[miner]: https://github.com/Uniswap/v4-periphery/blob/7ebd04b161745b75ed0c24ba2df3bc7c25f65606/src/utils/HookMiner.sol
[miner-head]: https://github.com/Uniswap/v4-periphery/blob/c6e4754dab11bd38c6f08ac51c3c868569e93d64/test/shared/HookMiner.sol
[state-view]: https://github.com/Uniswap/v4-periphery/blob/7ebd04b161745b75ed0c24ba2df3bc7c25f65606/src/lens/StateView.sol#L14-L73
[quoter]: https://github.com/Uniswap/v4-periphery/blob/7ebd04b161745b75ed0c24ba2df3bc7c25f65606/src/lens/V4Quoter.sol#L32-L155
[overview]: https://developers.uniswap.org/docs/protocols/v4/overview
[deployments-original]: https://docs.uniswap.org/contracts/v4/deployments
[deployments]: https://developers.uniswap.org/docs/protocols/v4/deployments#sepolia-11155111
[manager]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/PoolManager.sol#L1-L30
[manager-identity]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/PoolManager.sol#L80-L142
[manager-liquidity]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/PoolManager.sol#L145-L196
[manager-swap]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/PoolManager.sol#L187-L252
[manager-settle]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/PoolManager.sol#L277-L335
[manager-account]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/PoolManager.sol#L348-L384
[manager-interface]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/interfaces/IPoolManager.sol
[hook-interface]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/interfaces/IHooks.sol
[lock]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/libraries/Lock.sol
[currency-delta]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/libraries/CurrencyDelta.sol
[pool-key]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/types/PoolKey.sol
[pool-id]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/types/PoolId.sol
[operations]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/types/PoolOperation.sol
[before-delta]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/types/BeforeSwapDelta.sol
[tick-math]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/libraries/TickMath.sol#L25-L36
[pool]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/libraries/Pool.sol
[pool-zero]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/libraries/Pool.sol#L279-L344
[pool-fees]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/libraries/Pool.sol#L96-L112
[pool-fee-split]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/libraries/Pool.sol#L362-L406
[hooks]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/libraries/Hooks.sol
[hooks-flags]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/libraries/Hooks.sol#L25-L126
[hooks-liquidity]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/libraries/Hooks.sol#L171-L246
[hooks-swap]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/libraries/Hooks.sol#L131-L315
[lp-fee]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/libraries/LPFeeLibrary.sol
[protocol-fees]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/ProtocolFees.sol#L20-L69
[protocol-math]: https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/libraries/ProtocolFeeLibrary.sol
[oz-license]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/LICENSE
[oz-rc-license]: https://github.com/OpenZeppelin/uniswap-hooks/blob/b5f10574f943911635754dd76ed6ce95858b7d93/LICENSE
[oz-readme]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/README.md#L39-L49
[oz-foundry]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/foundry.toml#L1-L14
[oz-rc-foundry]: https://github.com/OpenZeppelin/uniswap-hooks/blob/b5f10574f943911635754dd76ed6ce95858b7d93/foundry.toml#L1-L14
[oz-remappings]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/remappings.txt
[oz-base]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/src/base/BaseHook.sol#L42-L77
[oz-curve]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/src/base/BaseCustomCurve.sol
[oz-accounting]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/src/base/BaseCustomAccounting.sol
[oz-rc-curve]: https://github.com/OpenZeppelin/uniswap-hooks/blob/b5f10574f943911635754dd76ed6ce95858b7d93/src/base/BaseCustomCurve.sol#L1-L20
[oz-rc-accounting]: https://github.com/OpenZeppelin/uniswap-hooks/blob/b5f10574f943911635754dd76ed6ce95858b7d93/src/base/BaseCustomAccounting.sol#L1-L20
[oz-swap]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/src/base/BaseCustomCurve.sol#L86-L148
[oz-permissions]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/src/base/BaseCustomCurve.sol#L287-L309
[oz-curve-liquidity]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/src/base/BaseCustomCurve.sol#L151-L242
[oz-curve-methods]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/src/base/BaseCustomCurve.sol#L244-L285
[oz-account-callback]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/src/base/BaseCustomAccounting.sol#L224-L312
[oz-account-guards]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/src/base/BaseCustomAccounting.sol#L314-L350
[oz-account-shares]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/src/base/BaseCustomAccounting.sol#L394-L419
[oz-settler]: https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/src/utils/CurrencySettler.sol#L25-L69
