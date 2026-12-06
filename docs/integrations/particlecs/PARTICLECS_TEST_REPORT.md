# ParticleCS test report

## Canonical EIP-712 local checkpoint

- TypeScript `npm run build`, `npm run test:u2-evidence` and `npm run test:u2-canonical` exited 0. Six evidence tests and four canonical tests passed. The canonical suite exercised all 24 signed leaf mutations, both domain separators, modified R1 renewal identity, and raw transaction preparation without broadcasting.
- Default `forge test` passed two independent fixture tests. `FOUNDRY_PROFILE=u2 forge test` passed four tests, including all four candidate vectors against independent Solidity hashing, modified R1 hashes, signer lifecycle and authorization, post-success replay isolation, reentry refusal, and completed status refusal. The completed test uses a unit boundary, while fencing was tested through the actual U2 Authority. Real Bloxchain qualification is recorded below.
- Fresh Anvil `provision:account`, `provision:agents`, `provision:u2-agents`, `qualify:u2`, and `verify:u2` exited 0. The fresh attempt admitted and anchored the canonical adapter before any operation. Six official Accounts used four exact canonical selectors each with narrow targets, and all six had unregistered legacy schemas. Four legacy calls through the official handler reverted at its missing selector schema check. No in-place permissions were migrated on historical Accounts.
- All 24 canonical swaps settled with ordinals 1–24, including the first swap at exactly its inclusive deadline. Measured receipt gas ranged from 1,284,869 to 1,327,762; reserves, ERC-6909 backing, and protected supplies reconciled. A separate renewal completed at ordinal 25 and retained the same R1 request digest.
- The final run captured 31 unique refusals, including four retired-selector calls, cross-Seat substitution, unassociated official Account, legacy Engine signature, high-s/malformed signatures, wrong domain, wrong signer, changed economic data, stale/future/revoked epoch, rotated duplicate, wrong Account and attempt/binding/ordinal, non-exact input, int256 minimum, wrong market, direct Authority, and a fenced attempt. For D6, `AmountMismatch()` selector `0x55e97b0d` yielded outer success and Account ledger ID 9, inner `FAILED=6`, and nonce 6→7. Both consumption keys stayed false, the shared ordinal stayed 24, and protected state matched. The failure receipt was `0x0f4ec0c7fbda9855fd56c3856b4c166da892ce70ce43795029e9112fc985ae4a`.
- Test harness corrections during qualification included importing the lifecycle log decoder and using fresh logical keys for revoke/fence probes after renewal had settled. The final script exited 0. Earlier provisional evidence remains separate. Artifacts in `evidence/particlecs/canonical-local/` are producer evidence.

## Post-commit six-Agent sprint

- Focused checkpoint validation checked each of the 24 operation rows against its Account, operator, broadcaster, Seat, selector, block/hash and matching adapter/Custodian/Hook events. It also checked all 14 unique refusal records, reserve transitions, protected backing/supplies and the D6 nonce/rollback result. Secret and RPC URL checks found no issues. The canonical draft was reconciled separately without changing its implementation or the existing provisional ABI. See [canonical reconciliation](D1_CANONICAL_RECONCILIATION.md).

- `npm run build`: exit 0. `npm run test:u2-evidence`: exit 0, six passed, none failed or skipped.
- On a fresh local Anvil with `PARTICLECS_U2_ALL_AGENTS=1`, official Account provisioning, six-Agent provisioning, U2 association, `npm run qualify:u2` and `npm run verify:u2` each exited 0 for the six-Agent positive suite. The 24 successful swaps are four per Account and include 20 new operations for Agents 2–6. The verifier checked consecutive ordinals, exact signed Account attribution, same-receipt U2 events and terminal backing. See `evidence/particlecs/sprint-six/` for per-operation gas and receipts.
- This uses the provisional test signer against the pinned `da6b5df` U2 fixture. See [D1/D6 handoff](D1_D6_HANDOFF.md) for the source comparison and the outstanding shared-interface decisions. **ABI_PENDING**.
- A second fresh fixture, with `PARTICLECS_U2_FENCE_AFTER_TESTS=1`, passed `npm run verify:u2` (exit 0) after the 24-positive suite. It exercised 12 targeted refusals and the cross-Seat case. Account nonce advanced on the failed inner settlement, while all protected U2 state remained unchanged. See `evidence/particlecs/sprint-six/targeted-denials.json`.
- A separate restored pre-refusal Anvil used `PARTICLECS_U2_UNASSOCIATED_PROBE=1` for `npm run provision:u2-agents` and `npm run verify:u2` (both exit 0). The unassociated official Account produced an outer-success/inner-FAILED `BadAssociation()` refusal. This is a separate chain capture from the fenced fixture. See `evidence/particlecs/sprint-six/unassociated-account-probe.json`.

## Targeted remediation regression

- `npm run test:u2-evidence`: exit 0, six tests passed, zero failed or skipped. Coverage includes configuration-only status, matching attribution, substituted identities, altered signed fields, missing/spoofed/duplicate adapter events, and a failed Account outcome under an outer successful receipt.
- `npm run build`: exit 0. Default and U2-profile `forge fmt --check` and `forge build`: exit 0. Default `forge test`: exit 0, two passed. U2-profile `forge test`: exit 0, zero discovered.
- Fresh isolated Anvil `npm run test:integration`: exit 0. The official Account exercised four independent market directions, the delayed treasury lifecycle, and eight more independent market operations across two Agents. The suite also exercised the existing refusal cases. This run wrote evidence to an ignored review directory via `PARTICLECS_EVIDENCE_DIR`.
- A separate fresh Anvil replayed 28 deployment and admission transactions from the approved fixture. `npm run provision:account`, `npm run provision:agents` (six), `npm run provision:u2-agents`, `npm run qualify:u2`, and `npm run verify:u2` each exited 0. The pre-trade manifest recorded six configurations and zero execution claims, then qualification reused two existing Seat bindings. Four Agent 1 transactions settled and passed the stricter receipt verifier. The cross-Seat and wrong-signer transactions produced inner failures and preserved protected state. Earlier deployment attempts hit an immediate receipt lookup race, and an earlier valid deployment exposed the duplicate Seat association issue. The final run waited for deployment receipts and tested the corrected qualification path.
- Fresh run records are under `evidence/particlecs/remediation/`. The historical sidecar, treasury and independent market evidence remain separate. Use a separate `PARTICLECS_EVIDENCE_DIR` with the SDK scripts when preserving a previous run.

## Commands and actual outcomes

The checkpoint review reran `npm run build` and `forge fmt --check`, `forge build` and `forge test` with both default and U2 Foundry profiles. All exited 0. Default Foundry executed 2 tests, both passed. The U2 profile discovered 0 tests. Offline review decoded all 27 archived admission fields, recomputed the binding digest and matched the four retained U2 settlement records to their corresponding sidecar rows. The historical Anvil is stopped. See the [checkpoint review](PARTICLECS_REVIEW.md) for evidence attribution defects and the negative-case matrix.

| Command / workflow | Outcome |
| --- | --- |
| `forge fmt --check contracts/particlecs/src contracts/particlecs/test` | Exit 0 |
| `forge build --root contracts/particlecs` | Exit 0; Solc 0.8.30 |
| `forge test --root contracts/particlecs` | Exit 0; 2 passed, 0 failed, 0 skipped (independent local fixture) |
| `forge fmt --check --profile u2` | Exit 0 |
| `forge build --profile u2` | Exit 0; Solc 0.8.26, via-IR |
| `forge test --profile u2` | Exit 0, **0 tests discovered**; does not count as U2 coverage |
| `npm run build` | Exit 0; strict TypeScript build |
| `npm run demo:combined` (earlier isolated Anvil) | Exit 0; T12 official Account, market + delayed treasury lifecycle reconciled |
| Earlier six-Agent fixture qualification | Exit 0; six official Accounts, 24 independent-fixture market receipts, cross-Seat rejection; separate from U2 |
| `npm run qualify:u2` (fresh Anvil, chain 31337) | Exit 0; four actual governed U2/Uniswap directions through official BasicAccount; same-receipt U2 events |
| `npm run verify:u2` | Exit 0; decoded four settlement receipts, backing and reserve checks; actual cross-Seat and wrong Engine signer Account requests rejected with unchanged protected state |
| `npm run provision:u2-agents` | Exit 0; six actual Account configs/associations read back; two-Account rerun reused clones |

U2 positive tx hashes: buy RAW `0xb4726dd1c6b2819d935624e50bbe935490e1fb9a2f8a39fdd1146a01f76e84ef`; sell RAW `0xa4c8c303718c4cd0c090db3e7820b76c065d5454c9066e289e140fa18d293a79`; buy PART `0x15411acee3b76d335a17b367af66209d6b580729dce7d4a4958f0788b76268d5`; sell PART `0xda07a234e97c7e36e4d7365662aae75fb5cf165d37ddfcc196b593d4947e7356`. Exact inputs/outputs, reserves, ordinals, receipt events, block hashes and rejection evidence are in `evidence/particlecs/governed-u2-local.json`.

| Local transaction | Gas used |
| --- | ---: |
| DeploymentAuthority deployment | 4,751,861 |
| Governed adapter deployment | 2,567,387 |
| Buy RAW | 1,274,138 |
| Sell RAW | 1,297,118 |
| Buy PART | 1,277,007 |
| Sell PART | 1,297,090 |

The U2 fixture uses the actual approved U2 contracts and PoolManager. Engine authorization is a clearly labeled provisional local EIP-191 signer, not an approved production Engine mechanism. Therefore actual local U2 directions passed, while production combined Engine/Match qualification remains pending.

## Not passed or not executed

- Fresh live regression in this review did not complete. The initial isolated copy's `npm run test:integration` exited -4058 (Windows ENOENT) for its package manifest across sandbox sessions. The workspace retry did not finish preparing the copy and was stopped. A loopback connection to the newly started Anvil also timed out. The owned Anvil was stopped. No fresh U2 qualification or ERC-1271 call is counted.

- The remaining owner-specified U2 negative cases (wrong attempt/digest/payload, replay/ordinal/deadline, direction, direct Authority/Custodian, fenced/completed attempt, and failed underlying settlement) are not yet implemented as an automated suite.
- Agents 2–6 have verified config/Seat associations but no U2 operations executed.
- `forge test --profile u2` discovers no Solidity tests; live SDK/Account workflows are scripts, not a repeatable automated regression harness yet.
- No HTTPS Sepolia RPC estimates or public transaction; no public one-day treasury wait.
- Independent financial review remains pending.

No unavailable or undiscovered tests are counted as passed. Local governance, actual local U2, complete Engine-driven Match integration and public deployment are distinct qualification scopes.
