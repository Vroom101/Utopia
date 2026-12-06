# ParticleCS deployment preparation

## Local U2 fixture

For the canonical checkpoint, use a new chain-31337 Anvil and a fresh `PARTICLECS_EVIDENCE_DIR`. Build with `FOUNDRY_PROFILE=u2` from `contracts/particlecs`. Deploy the Authority and adapter with `u2/script/DeployGovernedU2Adapter.s.sol`. Supply separate local addresses in `U2_DEPLOYER`, `U2_OWNER`, `U2_SIGNER_GOVERNANCE` and `U2_INITIAL_ENGINE_SIGNER`. The canonical constructor is `(address owner_, address authority_, address governanceAuthority_, address initialSigner)`. Run the approved U2 attempt script with the fresh adapter already set as swapOperator in the binding. Export the `u2-deployment.json` to the fresh run directory. The Account provisioner anchors the original binding digest before it associates Seats, and refuses an account with registered legacy U2 selector schemas.

In `integrations/particlecs`, set the local RPC and run `npm run provision:account`, `npm run provision:agents` with `PARTICLECS_AGENT_COUNT=6`, `npm run provision:u2-agents`, `npm run qualify:u2` with `PARTICLECS_U2_ALL_AGENTS=1`, and `npm run verify:u2`. For the disposable unassociated Account probe, set `PARTICLECS_U2_UNASSOCIATED_PROBE=1` for U2 provisioning and clear it before the full verifier run. Use `PARTICLECS_U2_FENCE_AFTER_TESTS=1` only on a disposable attempt. The suite rotates and revokes its local test signer. Keep historical independent and provisional evidence in their existing directories.

Approved source is the detached reference checkout at `da6b5df58d245bdf66402d5e47da7205d74fd9df`. Install dependencies at the revisions listed in `PARTICLECS_INTEGRATION_CONTRACT.md`; the U2 Foundry profile imports source from `Utopia-U2-Reference` and does not copy protected contracts.

The chain-31337 deployment and admission are recorded in `evidence/particlecs/u2-deployment.json` and Foundry broadcast output. The admitted `swapOperator` is the GovernedU2MarketAdapter. Measured local deployment gas was 4,751,861 for DeploymentAuthority and 2,567,387 for the adapter. Sepolia RPC estimates remain unavailable. Four operation gas values are in the governed U2 sidecar.

## Sepolia read-only preparation

Chain ID is 11155111. The exact pinned official package declares Sepolia supported and resolves BasicFactory `0xd0b7fb73518a6f02a06213c909ecb9f410c48da8`; verify current official address and deployed implementation code from the chosen HTTPS RPC immediately before use. Explorer URL form: `https://sepolia.etherscan.io/address/{address}` and `/tx/{hash}`.

Run `npm run prepare:sepolia` in `integrations/particlecs` with `PARTICLECS_SEPOLIA_RPC_URL` set to HTTPS and an owner/account selection. Add Person A's public addresses as `PARTICLECS_SEPOLIA_GOVERNANCE_AUTHORITY` and `PARTICLECS_SEPOLIA_ENGINE_SIGNER` once supplied. The read-only script requires no signing key. The [official address catalog](https://github.com/PracticalParticle/Bloxchain-Protocol/blob/main/official-deployed-addresses.json) also identifies BasicAccount `0xcd82b509a099b69e612ebc8c20bbe9f900b17402`. Confirm deployed code, selected package compatibility, and chain ID through an approved endpoint before signing.

Budget testnet funding separately for Authority/adapter/pool deployment and admission, six factory mints and role updates, the broadcaster's market transactions, and reviewer treasury operations. Estimate the complete transaction envelopes on the chosen RPC after official addresses and roles are confirmed. The local sidecar provides measured fixture gas, and the catalog provides the network's observed mint and gas limit as planning inputs. A testnet funding figure depends on current gas fees and the final local-to-public deployment manifest.

No approved public RPC was available for live code verification or estimates. The package catalog's observed clone figure (76,742,295 gas; listed send limit 100,000,000) is reference data only and **not** an RPC estimate. Public estimates for Account provisioning, adapter deployment, each config transaction, four directions, treasury request and approval remain unavailable. Local measured deployment and operation gas are not substitutes.

No Sepolia transaction was sent. Public deployment and the one-day delayed treasury lifecycle require explicit owner authorization; do not fast-forward public time. Before deployment, estimate each step from the actual target chain, confirm factory implementation and adapter compatibility, fund only testnet assets, and export the deployment manifest/receipts.
