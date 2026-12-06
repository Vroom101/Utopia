# ParticleCS deployment preparation

## Local U2 fixture

Approved source is the detached reference checkout at `da6b5df58d245bdf66402d5e47da7205d74fd9df`. Install dependencies at the revisions listed in `PARTICLECS_INTEGRATION_CONTRACT.md`; the U2 Foundry profile imports source from `Utopia-U2-Reference` and does not copy protected contracts.

The chain-31337 deployment and admission are recorded in `evidence/particlecs/u2-deployment.json` and Foundry broadcast output. The admitted `swapOperator` is the GovernedU2MarketAdapter. Measured local deployment gas was 4,751,861 for DeploymentAuthority and 2,567,387 for the adapter. Sepolia RPC estimates remain unavailable. Four operation gas values are in the governed U2 sidecar.

## Sepolia read-only preparation

Chain ID is 11155111. The exact pinned official package declares Sepolia supported and resolves BasicFactory `0xd0b7fb73518a6f02a06213c909ecb9f410c48da8`; verify current official address and deployed implementation code from the chosen HTTPS RPC immediately before use. Explorer URL form: `https://sepolia.etherscan.io/address/{address}` and `/tx/{hash}`.

Run `npm run prepare:sepolia` in `integrations/particlecs` with `PARTICLECS_SEPOLIA_RPC_URL` set to HTTPS and an owner/account selection. Optional protected signing uses `PARTICLECS_SEPOLIA_PRIVATE_KEY`; never echo it or write it to evidence. The script performs read-only factory/config resolution and does not broadcast.

No approved public RPC was available for live code verification or estimates. The package catalog's observed clone figure (76,742,295 gas; listed send limit 100,000,000) is reference data only and **not** an RPC estimate. Public estimates for Account provisioning, adapter deployment, each config transaction, four directions, treasury request and approval remain unavailable. Local measured deployment and operation gas are not substitutes.

No Sepolia transaction was sent. Public deployment and the one-day delayed treasury lifecycle require explicit owner authorization; do not fast-forward public time. Before deployment, estimate each step from the actual target chain, confirm factory implementation and adapter compatibility, fund only testnet assets, and export the deployment manifest/receipts.
