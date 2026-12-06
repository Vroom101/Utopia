# Sepolia execution and demo deployment readiness

Status: preparation. No public transaction, no public deployment, no secrets. This document adds to `U2_NEXT_STEPS_NOTES.md` §B (Sepolia migration items) and §C (hosted spectator arena) and does not repeat them. Measured local numbers are filled in from the actual U4 Match in §4. Until then they are marked PENDING.

## 1. Network facts

| Item | Value | Status |
|---|---|---|
| Chain | Ethereum Sepolia, chain ID `11155111` | fixed by owner |
| Official Uniswap v4 PoolManager (Sepolia) | `0xE03A1074c86CFeDd5C142C4F04F1a1536e203543` | **TO VERIFY.** Source: developers.uniswap.org v4 deployments page (redirect from docs.uniswap.org), fetched 2026-12-05. The value came from a model summary of the page, not verbatim text. Before use: re-read the page verbatim, check `eth_getCode` is non-empty on Sepolia, and compare the runtime code against v4-core 1.0.2 (`d153b048…`). |
| Other Sepolia v4 periphery (Universal Router, PositionManager, StateView, Quoter, PoolSwapTest, PoolModifyLiquidityTest, Permit2) | listed on the same page | not used by AgentCapital. Our router/hook/custodian path does not use them |
| Deterministic CREATE2 factory `0x4e59b448…956C` | not mentioned on the Uniswap page | **TO VERIFY** with `eth_getCode` on Sepolia. The hook salt mining in `DeployU2Attempt.s.sol` depends on it |
| Uniswap guidance | "should no longer assume that they are deployed to the same addresses across chains" | quoted from the verbatim part of the page |

**Decision required (owner):** use the official Sepolia PoolManager, or deploy the pinned v4-core 1.0.2 PoolManager as the local script does today. With the official manager, the U3 runtime-identity check must allowlist its code hash, and the binding's `poolManager` changes. Both options keep ExecutionBindingV2 unchanged.

## 2. Required changes before any Sepolia run

All already listed in U2_NEXT_STEPS_NOTES §B. Owner per item:

| Item | Owner | Blocking? |
|---|---|---|
| Protected signer: keystore or remote signer. No mnemonic on argv. Role addresses read from config, not constants (`chain/anvil/mod.rs` hard-codes the Anvil keys and chain 31337) | Session 2 (new `chain/sepolia` port variant) + owner (key custody) | yes |
| HTTPS RPC transport with authentication from the environment (today `rpc.rs` is loopback HTTP only) | Session 2 | yes |
| Chain-ID enforcement 11155111 at connect, at signing (EIP-155) and at deploy | Session 2 | yes |
| Nonce manager per signer; journal raw tx + nonce + replacement lineage before broadcast (U2 journal already writes signed bytes first) | Session 2 | yes |
| EIP-1559 fee estimation with an owner-set cap (today legacy `eth_gasPrice`) | Session 2 | yes |
| Confirmation policy: N confirmations or `safe`/`finalized` before economic apply. Today LOCAL_INSTANT expects single-tx blocks at tx index 0 | Session 2 + owner (choose N) | yes |
| Deadlines: derived from the time budget at ~12 s per block. Today head+16 is local | Session 2 | yes |
| Reorg detection: re-check the canonical block hash of every applied receipt before the next Turn's commit; on mismatch, fence (fail closed). Full reorg *recovery* is **not** claimed | Session 2 | yes |
| Deployment manifest: network, confirmation locators, official/pinned PoolManager, factory | Session 2 | yes |
| Testnet ETH funding for owner, swap operator, shock operator; budget | owner | yes |

### Configuration example (placeholders only)

Secrets come only from the environment or a keystore file outside the repo. Never from argv, Git, evidence or frontend variables.

```toml
# match-integration.sepolia.toml  (NOT YET SUPPORTED: design target)
network            = "sepolia"
chain_id           = 11155111
rpc_url_env        = "AGENTCAPITAL_SEPOLIA_RPC_URL"     # https://<provider>/<key> lives only in env
owner_signer       = { kind = "keystore", path_env = "AGENTCAPITAL_OWNER_KEYSTORE", password_env = "AGENTCAPITAL_OWNER_KEYSTORE_PASSWORD" }
swap_signer        = { kind = "keystore", path_env = "AGENTCAPITAL_SWAP_KEYSTORE",  password_env = "AGENTCAPITAL_SWAP_KEYSTORE_PASSWORD" }
shock_signer       = { kind = "keystore", path_env = "AGENTCAPITAL_SHOCK_KEYSTORE", password_env = "AGENTCAPITAL_SHOCK_KEYSTORE_PASSWORD" }
pool_manager       = { source = "official", address = "<VERIFIED_ADDRESS>" }  # or { source = "deploy-pinned" }
confirmations      = 3              # owner decision
deadline_blocks    = 25             # owner decision (~5 min)
max_fee_per_gas_gwei = 50           # owner cap
```

## 3. Demo application deployment (what exists, what is feasible)

What exists:
- `apps/web`: React 18 + PixiJS viewer. Build: `pnpm build` (esbuild → `out/app.js`) next to `index.html`. It loads a replay and an optional verifier report through a file picker. It has no network fetch.
- Rust CLIs: `match-runner`, `tournament-runner`, `verifier`, `native-policy`. Also, after U4, `agentcapital-match`.

What does not exist:
- No backend API service.
- No Dockerfile, Compose, or hosting config.
- No database.
- No live spectator streaming.

**Feasible controlled demonstration (Option A):**
1. The operator runs the genuine 60-Turn contract-backed Match locally. That needs a Rust release build, the `native-policy` binary, Anvil and Foundry.
2. Run U3: capture, then verify.
3. Publish the static files: `index.html`, `out/app.js`, `out/app.css`, plus `replay-viewer-input.json`, the verification report and `contract-evidence-ref.json`.
4. Host them on any static host. Label the result: "Recorded local-chain Match; TRUSTED_LOCAL_RPC verification; not a live Match; UNCALIBRATED; RANKED_NOT_AUTHORIZED".

One-click loading of a default replay needs a viewer change: fetch a bundled JSON on load. That is Person C's code, so it is a request to them, not done here.

A hosted live Match API is a separate product. It needs a settlement worker with durable journal storage, a signer service, a Match lifecycle API and read-only spectator endpoints. None of that exists, and none is claimed.

## 4. Gas and latency (from the actual local Match)

PENDING. Filled from `runtime/gas.json` and `runtime/timings.json` of the U4 Match:
- Counts: market operations, shocks (including zero-realized), total transactions.
- Gas by class.
- Match wall time and per-Turn settlement time.

Sepolia estimate method (it is labeled an estimate when filled in):
- Per-tx gas comes from Anvil, because the EVM gas is the same.
- Latency is at least `tx_count × (confirmations + 1) × 12 s` if operations are strictly sequential. U2 allows one outstanding operation, so this applies.
- ETH = Σ gas × an owner-chosen gwei assumption.
- ParticleCS overhead is not included until the governed adapter exists and is measured.
