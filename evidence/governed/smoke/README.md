# Canonical governed Anvil smoke

Both live cases passed on `127.0.0.1:18678`, chain `31337`. The run deployed a fresh Authority and Person B’s canonical adapter, admitted the adapter as `swapOperator` in the initial binding, and provisioned six official BasicAccounts with six distinct Seat associations. [Deployment](deployment.json) · [Account provisioning](agent-provisioning.json)

| Live case | Outer receipt | Account terminal result | Account nonce | Custodian ordinal | Transaction hash |
| --- | --- | --- | --- | --- | --- |
| RAW buy, in `20000`, out `1` | Success | `COMPLETED=5` | `0 → 1` | `0 → 1` | `0x5701e3e423d6214f692753cfbf7d3f9a5427e550a73041f63a75c586ab7b45c7` |
| RAW buy, in `20000`, signed expected out `2` | Success | `FAILED=6`, `0x55e97b0d` (`AmountMismatch()`) | `1 → 2` | `1 → 1` | `0xb005d2b5d1f6b310b846ffb10cc2cdc1210d8d49ea7248d6f76d5de8f92e6479` |

The success receipt has matching Adapter, Custodian and Hook settlement events. For the failed buy, an `eth_call` pinned to block `61` returned the correct output of `1`. The submitted canonical EIP-712 authorization signed `2`. Both replay keys stayed `false`, and the RAW/PART reserves, token supply and custody balances, ERC-6909 backing, and ordinal were identical at blocks `61` and `62`. The failure has `RESERVED`, `SUBMITTED` and `FAILED` entries and zero `APPLIED` entries in the live smoke journal. [Success receipt](canonical-settlement.json) · [Failure receipt and state](amount-mismatch.json) · [Smoke journal](ts-smoke-journal.jsonl)

### Rust path

The Rust port independently calculated both authorization digests, broadcast the persisted ParticleCS SDK envelopes and reconciled the two receipts after the test observed mining. Rust’s own preparation of the valid swap failed at the official Account simulation with `InvalidSignature(bytes)` (`0x2adfdc30`). It signed an EIP-191-prefixed digest where BasicAccount 2.0.0 verifies the raw EIP-712 digest. The port also rejected the deliberate mismatch at its direct preflight, so the test used the valid SDK signature to reach the terminal Account failure on-chain. Dev signing derived the standard Anvil keys in memory. [Success Rust test](rust-canonical-settlement-run.json) · [Failure Rust test](rust-amount-mismatch-run.json)

The live journal was the smoke driver’s receipt-gated journal. The production Rust R1 journal was exercised separately by `outer_success_inner_failed_spends_account_nonce_without_economic_application` using its existing fixture. It passed `1/1`, exit `0`, with zero economic checkpoints after the inner failure. [Rust build and R1 test](rust-build-and-journal.json)

### Exact commands

Run from the repository root with a unique run name and unused loopback port. `CanonicalPlan` is the existing local `DeployU2Attempt.s.sol` broadcast plan and Solidity artifact directory. The driver checked the compiler metadata against current sources, allowing Windows line endings, then submitted the plan as fresh local transactions after creating the Authority and canonical adapter. The deployment, admission, implementation, factory and association hashes are in the evidence files above.

```powershell
powershell.exe -NoProfile -File contracts/uniswap-v4/script/governed-smoke/Build-RustSmoke.ps1 -BuildName rust-build-mined
$binary = (Get-Content contracts/uniswap-v4/script/governed-smoke/runs/rust-build-mined/executable.txt -Raw).Trim()
powershell.exe -NoProfile -File contracts/uniswap-v4/script/governed-smoke/Run-GovernedSmoke.ps1 -Port 18678 -RunName worker-n-06 -CanonicalPlan contracts/uniswap-v4/script/governed/runs/worker-k-canonical -RustTestBinary $binary
```

The build and smoke commands exited `0`. All five Node steps and both Rust live test processes exited `0`. The runner verified Anvil’s executable, start time and listener ownership for PID `55964` before stopping it. Process termination reported `-1`, and the listener was confirmed closed. The earlier TypeScript-only smoke on port `18675` also exited `0`. Earlier setup attempts exited `1` on the source line-ending check and a TypeScript transform error. The first two Rust runs exited `101` at Account preparation and immediate reconciliation, respectively. [Final commands and exit codes](run.json) · [Earlier attempts](prior-runs.json)

The strict TypeScript check initially exited `2`. Type annotations fixed the errors, and the recheck exited `0`. An esbuild comparison confirmed byte-identical JavaScript output for the final source and the live-tested source. [TypeScript check](typescript-check.json)

HEAD `7e507e45e5a970fbe010e1322954fd7b7d9f0783`. Anvil `1.10.0`, Solidity artifact compiler `0.8.26+commit.8a97fa7a`, Node `23.8.0`, Bloxchain contracts `2.0.0`, SDK `2.0.2`, viem `2.58.10`, tsx `4.20.6`, Rust and Cargo `1.100.0`. [Versions](versions.json)

Not run in this smoke were a fresh Forge compile, the full market-settlement or verifier suites, Person B’s full qualification matrix, and a full governed match through the production R1 orchestrator. The only edit to an existing file was the test module declaration in `contracts/uniswap-v4/market-settlement/tests/anvil_live.rs`.
