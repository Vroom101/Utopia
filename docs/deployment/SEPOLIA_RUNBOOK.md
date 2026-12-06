# Sepolia runbook

## Preflight

1. Use Python 3.10+. Copy `deployment/sepolia.example.json` to `deployment/sepolia.local.json`. Populate the contract fields and identity references from the real authority admission manifest and catalog. Resolve all paths relative to that configuration file. Provision the private evidence and journal directories. For catalog checks before admission, use `catalog-check`.
2. Inject `AGENTCAPITAL_SEPOLIA_RPC` through a protected environment. Inject each role's signer handle as named in the config. The preflight checks references and public balances. The signing backend must prove address control and capabilities. For governed mode populate BasicFactory and GovernedMarketAdapter. ENS config is an optional Sepolia resolver/root pair.
3. Run these read-only commands.

```powershell
python -B tools/deployment/deploy.py catalog-check AGENTCAPITAL_SEPOLIA_RPC
python -B tools/deployment/deploy.py validate deployment/sepolia.local.json
python -B tools/deployment/deploy.py preflight deployment/sepolia.local.json
python -B tools/deployment/deploy.py readiness deployment/sponsor-references.local.json
```

`PREFLIGHT_PASSED` exits 0, `PREFLIGHT_BLOCKED` exits 1 for a definite mismatch or failed local prerequisite, and `PREFLIGHT_UNVERIFIED` exits 2 when RPC checks cannot establish evidence. JSON goes to stdout and the summary to stderr. Public execution still requires the integrations below.

## Source-level request for Person A

- In `market-settlement/src/chain/anvil/{mod,rpc}.rs`, retain the local port and provide a supported Sepolia implementation of the existing chain port. Set explicit HTTPS transport, chain ID 11155111, genesis anchor and role-bound protected signer. Replace the loopback TCP client and local-only chain guard in connection and ongoing identity checks for the new profile. Pass the expected address, role, configured chain, target, value, calldata, nonce, gas, EIP-1559 fee caps and deadline into the protected signer. It returns signed bytes and hash for the existing submission path. Validate decoded signed envelope, chain, authorized address and allowed target before submission. Authenticate signer capabilities without exposing credentials to Agent processes.
- In `script/Deploy-U2Attempt.ps1`, `DeployU2Attempt.s.sol` and U4 `deploy.rs`/`run.rs`, replace public use of unlocked owner/deployer/mining assumptions with role-scoped submission, including completion. Re-read the admitted authority, operators, attempt and V2 binding. Establish public factory and manager code provenance, supported hardfork, hook salt, two pools and custody. Hand off actual manifest, receipt costs and an operator-supplied trust anchor.
- Set configurable confirmations, timeout and block deadline from canonical head and network inclusion latency. Remove one-transaction-per-block attribution assumptions from public verification. Read transaction index, logs and authoritative state across shared blocks. Public U3 capture/verification needs a separately qualified HTTPS/archive profile and same-block reconciliation. Return the actual public profile and artifact layout before widening the packager's local profile.

## Transaction lifecycle

Keep the existing settlement journal authoritative and preserve its runtime files and sealed evidence across restarts. Inside the existing recovery lifecycle, persist the operation identity, nonce, signed envelope/hash and fee/deadline metadata before broadcast. Use one controlled nonce writer per signer and explicit latest/pending nonce reconciliation. Record receipt status, block number/hash/index and canonical confirmations before advancing the START gate or committed state.

On timeout/transport loss keep the operation unresolved. Inspect known hashes, receipts, canonical block membership, pending and confirmed nonce, replacement lineage, and on-chain consumed operation identity. Fence publication and further dependent work while an outcome is unknown. A missing receipt alone cannot authorize a replacement. If replacement is permitted by the owner, use the same nonce and intended operation with bounded fees and recorded lineage. On reorg, invalidate affected confirmation, recheck state and hand off to existing recovery. Public-chain recovery and machine-restart recovery remain unqualified.

