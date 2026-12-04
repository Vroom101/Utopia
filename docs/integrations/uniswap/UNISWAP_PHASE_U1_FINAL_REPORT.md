# Phase U1 final report: Uniswap v4 custom market

Verdict: **UNISWAP_V4_PHASE_U1_PASSED** (local EVM, prototype scope). Production integration is not complete. Nothing is committed.

## Final test results

| Check | Result |
| --- | --- |
| `forge fmt --check` | Clean |
| Foundry suite | 118 passed, 0 failed, 14 suites (about 107 s wall) |
| `identity-rs` (offline, `--locked`) | 12 of 12 passed |
| Arithmetic comparisons against the Engine oracle | 10,000, no mismatch |
| Accepted swaps through a real PoolManager | 7,816 (7,942 settlements including the exact-output episode) |
| Rejected swaps | 5,012: PARAMS 1,000, QTY_CAP 472, INPUT_CAP 436, INSUFFICIENT_BALANCE 6, ZERO_OUTPUT 247, OUTPUT_QTY_CAP 1,417, RESERVE_BOUND 644, SLIPPAGE 786, NO_FEE_CASH 4 |
| Stateful sequence steps | 1,500 |
| Provisional exact-output comparisons | 126, all equal |
| Unreachable probes | 88 swap, 4 shock |
| Shocks | 444 (404 moved, 40 zero-realized; 221 drain, 223 inject) |
| Backing invariant checks | 1,148 |
| Security tests | 54 |

Evidence files: `test-results/parity_summary.json`, `shock_summary.json`, `security_summary.json` under `contracts/uniswap-v4/`.

## Security findings

An independent high-effort review found no material defect. Six low or informational items (L1 to L6) are documented, not changed. See `UNISWAP_SECURITY_REVIEW.md`. Same-domain redeployment is a double-settlement vector that only a coordinator can prevent (U2 requirement).

## Contract sizes (runtime, limit 24,576; initcode limit 49,152; no override)

| Contract | Runtime | Initcode |
| --- | ---: | ---: |
| Hook | 10,757 B | 12,281 B |
| Router | 4,477 B | 4,785 B |
| Controlled token | 2,353 B | 3,310 B |
| PoolManager (reference) | 17,151 B | 17,336 B |

## Vector SHA-256

| File | SHA-256 |
| --- | --- |
| swap | `a4965ba999148b8d0b7a0b5602568dbc7e4f965feffcd0594a93f17988038177` |
| arithmetic | `54bb4c1e2c506ffeb0ba803e417194d0537d55efee114bafc1c3a514c16eda0d` |
| sequence | `7729e92e1ef11752645fa7ca722ce27d77ab1cd033c5b7ee475dcc8f47f65fac` |
| shock | `e0ce89165b15b36b6fa82ed5fd1f1d3dde30aafe0cdd2d0c4b0ef692c1ca361d` |
| historical (non-authoritative) | `71c429acc4f74b57e082f79e238b7f4375038abecf1fe197d21bf66d1b806602` |

## Gas (local EVM, Foundry)

Measured: `executeSwap` 89,616 (single sample). `applyRawShock` min 67,057, average 117,559, median 139,514, max 146,108.
Not measured: seeding, deployment, pool initialization and rejected-swap gas. Public Sepolia figures: UNVERIFIED. See `UNISWAP_PERFORMANCE_REPORT.md` for which timings were measured and which were reported by the implementation engineer.

## Changed files

All additions, under `contracts/uniswap-v4/` and `docs/integrations/`; no tracked file modified. See `CHANGED_FILE_INVENTORY.md`.

## Remaining limitations

1. EXECUTION_NOT_VERIFIED stays in force; U1 does not verify contract-backed execution in the independent verifier.
2. P20 stays UNCALIBRATED; no economic amendment. P20_PRICE_IMPACT_ENFORCEMENT_GAP (350 bps declared, enforced nowhere) remains an owner question.
3. Exact-output is an optional, provisional extension that matches the Engine only in the accepted P20 domain; exact-output sells are rejected; `minOut` is inert for it.
4. The custody fixture uses registered Seat accounts as payer and recipient; the production custody decision is U2.
5. The 1 GC action fee, NO_FEE_CASH and funding checks are modeled in a test-side harness; the production fee and funding boundary is U2.
6. Deployment authorization is coordinator-enforced: one authoritative hook per `matchDomain`, an attempt ledger and allowance revocation are future requirements.
7. Public-chain finality, reorganization and recovery are not tested; an EVM rollback is not public-chain recovery.
8. v4-core is BUSL-1.1; a licensing review is required before production use. The `v4.0.0` tag lacks a file the OZ hook imports, so a newer commit is pinned.
9. Seed bounds (L1), seat registry overlap (L3), per-address token allow-list (L5) and the unchecked token freeze (L6) are documented.
10. The runtime test `dropping_the_handle_kills_the_child` failed only in the sandboxed worker run; the root cause is UNDETERMINED, with no Runtime modification.
11. Compile time is reported by the implementation engineer, not independently measured.

No U2 or U3 work, no policy change and no new genuine native Matches were made.
