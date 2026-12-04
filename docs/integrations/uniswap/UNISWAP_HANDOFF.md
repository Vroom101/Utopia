# Uniswap v4 Phase U1 handoff

Branch: `feat/uniswap-v4-market`, started from `98cd82a417d1d3c339973b5539fe52b21158aafa` (main, clean). Nothing is committed. Commits need owner approval; author only the repository owner, with no trailers.

## Final state

Phase U1 verdict: UNISWAP_V4_PHASE_U1_PASSED. 118 Foundry tests pass; identity-rs 12 of 12; independent security review found no material defect (`UNISWAP_SECURITY_REVIEW.md`). Final results and limitations: `UNISWAP_PHASE_U1_FINAL_REPORT.md`. The checkpoint sections below are historical records. Nothing is committed; no U2 work started.

## Historical checkpoint (superseded by the final state)

Basic-settlement parity PASSED. **U1-E (reserve shocks) accepted** (orchestrator re-run: forge 54 passed / 0 failed; fmt ok; vectors unchanged; hook 8,455 B runtime). Shock vectors: 244 isolated + 100 two-Turn sequences, 444 applied shocks (221 drain, 223 inject, 404 moved RAW, 40 zero-realized), 4 unreachable magnitude probes revert PARAMS, 1,148 backing invariant checks; `shock_vectors.json` SHA-256 e0ce8916...361d. Interface: `applyRawShock(PoolKey,bytes32,bool,uint256)` (only immutable `shockController`; moves RAW between PoolManager and immutable `vault`; mints/burns ERC-6909 claims; duplicate shockId reverts; ShockApplied event). In progress: **U1-F security** (operation identity and replay binding mandatory), then independent high-effort security review, then final reports. The complete U1 phase is NOT passed until those finish.

### Shock vector population accounting (exact, from shock_vectors.json)

Isolated: 244 shock events (211 positive realized, 33 zero; 121 drain, 123 inject). Sequences: 100 sequences x 2 Turns = 200 START shock events (193 positive, 7 zero; 100 drain, 100 inject) plus 500 swap intents (476 accepted, 24 rejected). Total 444 shock events (404 positive, 40 zero; 221 drain, 223 inject). Unreachable: 4 probes (magnitude 4 and 11, both directions, RULESET_RANGE).

### Owner clarifications recorded (shock stage)

Native target buys stay exact-input operations with minOut; padded buys are NOT converted to exact-output; contract exact-output is an optional extension. The test-side fee/funding harness is not production ledger integration: **U2 requirement**. Vault-backed shock design approved. Shock identity must bind match, scenario, turn, RAW pool, direction, magnitude and operation type; a logical shock cannot be repeated under a different caller-selected ID; zero-realized shocks consume identity; controller trust is distinct from independently verified scenario authorization. No additional workers authorized (planned independent security reviewer withdrawn unless the owner authorizes it).

### Basic-settlement acceptance result

- Foundry: 41 passed, 0 failed (orchestrator re-run). forge fmt --check ok. Vector hashes unchanged (swap a4965ba9..., arithmetic 54bb4c1e..., sequence 7729e92e...); `src/` unchanged by the rework; historical file untouched.
- Build: forge 1.10.0, solc 0.8.26+commit.8a97fa7a, cancun, via_ir = true, optimizer 200 runs. Runtime sizes: hook 6,864 B, router 3,129 B, token 2,353 B, PoolManager 17,151 B (limit 24,576). No size-limit override; default 1,073,741,824 test gas limit (largest parity batch about 862M gas).
- Coverage (`test-results/parity_summary.json`): arithmetic comparisons 10,000; hook executions 11,818; contract-backed PoolManager settlements 7,816 (total incl. other tests 7,942); accepted 7,816; rejected 5,012 (PARAMS 1,000, QTY_CAP 472, INPUT_CAP 436, INSUFFICIENT_BALANCE 6, ZERO_OUTPUT 247, OUTPUT_QTY_CAP 1,417, RESERVE_BOUND 644, SLIPPAGE 786, NO_FEE_CASH 4); stateful sequence steps 1,500; provisional exact-out comparisons 126 (all equal). Excluded from hook execution: 1,000 router zero-input rejections, 10 game-ledger rejections (6 funding, 4 fee cash); 88 unreachable probes.
- Mismatches: none.
- Invariants verified: RAW/PART reserves independent; aggregate hook GC claim = RAW pool mgc + PART pool mgc, resource claims = pool qty, PoolManager ERC-20 balances = claims; no residual deltas; short settlement reverts CurrencyNotSettled; revert atomicity; one pool cannot use the other's GC backing; donate and core liquidity changes revert; permission mask exactly 0x2a88.

### Limitations of this PASS

1. Exact-output rule is PROVISIONAL. It matches the Engine only in the accepted P20 domain via ceiling-funded target buys (126 cases); the hook rejects exact-output sells as PARAMS (no native analogue). Native has no exact-output action.
2. The 1 GC action fee, NO_FEE_CASH and INSUFFICIENT_BALANCE are modeled in a test-side game-ledger boundary harness (`test/GameLedgerBoundaryHarness.sol`), not in production code. The real Rust-side integration is later work.
3. Zero-input swaps are rejected by the router before the hook (1,000 cases) and are not hook-settlement coverage.
4. P20_PRICE_IMPACT_ENFORCEMENT_GAP unchanged; no impact check in hook.
5. No replay/operation-identity binding yet; no shocks yet; local EVM only; licensing (BUSL-1.1) unqualified for production.

### Checkpoint evidence so far

- E1 first run (against the OLD vectors): 22/22 Foundry tests, 11,318 old vectors through a real PoolManager. Historical only. Old vector file preserved read-only at `contracts/uniswap-v4/test/vectors/historical/swap_vectors.v0_provisional_exact_out.json` (SHA-256 71c429ac...6602). Its exact-out cases used the provisional rule and are not Engine-derived.
- Oracle (worker F) now uses the production Engine public API: `economy_engine::step` at `oracle/src/settlement.rs:185`; expected values are read from the step's events and returned state; agent helpers are secondary cross-checks/input selectors only.
- Independent regeneration (orchestrator, mirror of the needed repo files under %TEMP%, separate target dir, PowerShell cargo): hashes match the worker's. swap_vectors.json a4965ba9...8177 (902,433 B), arithmetic_vectors.json 54bb4c1e...a0d (5,842,832 B), sequence_vectors.json 7729e92e...fac (984,381 B). Seed 6138792565126750020.
- Oracle coverage (isolated): 6,667 accepted, 4,661 rejected (INPUT_CAP 436, INSUFFICIENT_BALANCE 6, NO_FEE_CASH 4, OUTPUT_QTY_CAP 1,417, PARAMS 800, QTY_CAP 472, RESERVE_BOUND 644, SLIPPAGE 635, ZERO_OUTPUT 247), 88 unreachable. Sequences: 200 sequences, 1,149 accepted, 351 rejected (PARAMS 200, SLIPPAGE 151), every rejection paid the fee, product never decreased.
- Exact-output finding (`oracle/COUNTEREXAMPLES.md`): the native Engine has no exact-output action. A target buy is a normal BUY exact-input with minOut = target. The unpadded ceiling input delivers exactly the target in the accepted P20 domain; overshoot occurs only for padded inputs (8 of 186 accepted target buys, all at 200 bps). Outside the accepted domain (RAW 1,002 qty / 333 mGC, target 1) the ceiling forward-quote overshoots and the Engine rejects RESERVE_BOUND but still charges the 1 GC fee. The hook's v4 exact-out rule (deliver exactly target, charge ceiling) remains PROVISIONAL; consistent with native in the accepted domain, to be confirmed by the E1 comparison.
- Hook review (orchestrator reading): permission bits 0x2a88 = bits 13,11,9,7,3 = beforeInitialize, beforeAddLiquidity, beforeRemoveLiquidity, beforeSwap, beforeSwapReturnDelta; all implemented; donate reverts when liquidity is zero (to be tested). The two pools' GC backing is ONE aggregate ERC-6909 GC claim balance held by the hook; isolation relies on per-pool reserves bounding outputs, so the invariant (GC claims = RAW pool mgc + PART pool mgc; resource claims = pool qty) is being tested after every case.
- Sizes (forge build --sizes, optimizer 200 runs, solc 0.8.26, cancun, no override): hook 8,471 B, router 3,941 B, token 2,663 B, PoolManager 19,766 B runtime (limit 24,576).

## Completed

| Item | File |
| --- | --- |
| Native AMM specification | `NATIVE_AMM_SPECIFICATION.md` |
| Dependency report | `UNISWAP_V4_DEPENDENCY_REPORT.md` |
| Custody design (Option B recommended) | `ECONOMIC_LEDGER_CUSTODY_DESIGN.md` |
| Backend interface | `MARKET_BACKEND_INTERFACE.md` |

## Pinned dependencies

- v4-core `d153b048868a60c2403a3ef5b2301bb247884d46`
- v4-periphery `7ebd04b161745b75ed0c24ba2df3bc7c25f65606`
- OpenZeppelin uniswap-hooks v1.1.1 `bd5287c4a9f5c22c2393f7587a9b357662916115`
- Foundry 1.10.0, solc 0.8.26, evm cancun. PoolManager needs the optimizer to fit the size limit.

## Design decisions

1. Custody Option B: Rust ledger is authoritative; the chain holds settlement assets and reserve books.
2. Exact-input is the native oracle. Exact-output rule (deliver exactly the target, charge `ceil(1000*C*t/(997*(Q-t)))`) is PROVISIONAL and not an authorized amendment: worker F must establish actual Engine behaviour via the public step API (requested vs required input vs delivered output vs charged input, reserves, action fee, rejection precedence, ceiling-overshoot cases). The contract must match actual accepted native behaviour; mismatches are retained as counterexamples and escalated to the owner.
3. Native swap has no price-impact enforcement (engine and verifier swap/replay paths read in full: neither reads the field or does any reserve-ratio/bps comparison; agent bps values are planning tolerances only). Documented in `P20_PRICE_IMPACT_ENFORCEMENT_GAP.md`. The hook adds none. No silent fix.
4. The 1 GC action fee and seat balance checks are game-level, outside the hook.
5. Zero LP, protocol and hook fees. The 0.3% fee stays in reserves.
6. Oracle crate is standalone (its own empty `[workspace]`), under `contracts/uniswap-v4/oracle/`, so the root workspace is untouched.

## Owner interim review (accepted)

E1 and F allocation accepted; no replacement workers. Option B custody approved for prototype design. Rejected swaps: an EVM revert cannot preserve the 1 GC action fee, so the fee and rejection event stay in the Rust ledger boundary (to be designed and tested, no double charge). Custody state machine must distinguish: not submitted / submitted-unknown / confirmed-success / confirmed-failed / applied / released; never release on RPC timeout; never repeat a confirmed swap. Full pinned hashes: v4-core d153b048868a60c2403a3ef5b2301bb247884d46, v4-periphery 7ebd04b161745b75ed0c24ba2df3bc7c25f65606, OZ hooks bd5287c4a9f5c22c2393f7587a9b357662916115. Contract size limit must not be disabled. Licensing is not established by a successful build (BUSL-1.1 terms to be inspected before public use). Shock and security workers start only after the acceptance checkpoint.

## Known issues

- `dropping_the_handle_kills_the_child` (crates/native-agent/tests/process.rs:234). Observed failing twice (pre-drop `pid_alive` assertion) when run by the Codex audit worker inside its `workspace-write` sandbox. NOT reproduced outside that sandbox: on a pristine detached worktree of 98cd82a (separate target dir), the test passed in isolation, and the whole `process` test file passed 15/15 in 3 consecutive runs (unsandboxed, Windows, this host). Owner-accepted record: isolated pristine test PASS; three full process-suite runs 45/45 PASS; sandboxed failures observed; root cause UNDETERMINED; no Runtime modifications; do not reopen in U1. (Detail:) not a pre-existing failure of 98cd82a under normal conditions; failure is specific to the Codex sandbox run, root cause undetermined (possibly sandbox process visibility). Not reproduced under the sandbox by me. Runtime supervision is not modified in U1. Worktree removed after the check.

## Next action

When E1 finishes: re-run the full Foundry suite, inspect the parity summary (test-results/parity_summary.json), reconcile every mismatch, review the stable hook/router interfaces, then report U1_BASIC_SETTLEMENT_PARITY_PASSED or _BLOCKED. Only after PASSED: U1-E shocks, U1-F security (operation identity and replay binding are mandatory).
