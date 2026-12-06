# ParticleCS integration status

Utopia's ParticleCS integration uses official Bloxchain BasicAccounts, per-selector GuardController permissions, and RuntimeRBAC. On local Anvil (chain ID 31337), a BasicAccount executed a canonical Engine-authorized RAW purchase and settled 100,000 GC units for 9 RAW units. A separate wrong-Engine-signer request returned `FAILED=6` with `BadEngineAuthorization()`; reserves, protected balances, replay flags, and the shared settlement ordinal stayed unchanged. Both transaction records are in the [canonical local evidence](../../../evidence/particlecs/canonical-local/governance-evidence.json).

On Ethereum Sepolia (chain ID 11155111), six genuine BasicAccounts were provisioned through the official BasicFactory. The [public mint handoff](../../../evidence/particlecs/sepolia-prep/sepolia-account-mint-handoff.json) includes the six Account addresses and creation receipts. Public U2 execution, permissions, and Seat associations remain pending. The final ENS manifest is deferred until those checks pass.

Use the [deployment guide](PARTICLECS_DEPLOYMENT.md) to reproduce the local fixture and the [integration handoff](PARTICLECS_HANDOFF.md) for the broader qualification history. The joint authorization ABI declaration and independent financial review remain pending.

Official references: [Bloxchain developer documentation](https://docs.bloxchain.app/developers), [getting started](https://github.com/PracticalParticle/Bloxchain-Protocol/blob/main/docs/getting-started.md), [official deployment catalog](https://github.com/PracticalParticle/Bloxchain-Protocol/blob/main/official-deployed-addresses.json), [protocol repository](https://github.com/PracticalParticle/Bloxchain-Protocol).
