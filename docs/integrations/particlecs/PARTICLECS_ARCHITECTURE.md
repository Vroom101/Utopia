# ParticleCS architecture

ParticleCS is the internal governance subsystem for the Utopia product. The independent local fixture uses official Bloxchain SDK 2.0.2, contracts 2.0.0, viem 2.58.10, and genuine BasicFactory/BasicAccount contracts. Its local `GovernedMarketAdapter` remains a regression fixture, not Uniswap execution.

The actual local U2 path is `BasicAccount → GovernedU2MarketAdapter → DeploymentAuthority.executeSwap(attemptId,bindingDigest,CustodianOp) → SettlementCustodian → AgentCapitalSwapRouter → Uniswap v4 PoolManager`. The admitted adapter is the binding's `swapOperator`. It authenticates the Account-to-Seat association, reconstructs the exact U2 logical key and payload using U2 `OperationIdentity`, checks the fixed pool/direction and one-use key, then calls the authority. U2 remains responsible for ordinals, deadlines, reserves, routing, actual swap and custody reconciliation.

The local Engine authorization is explicitly test-only: an unlocked Anvil EOA signs the exact operation preimage. It is not an approved production Engine attestation. Production requires Person A to agree the signer/verifier and typed fields. The Account's RuntimeRBAC operator signature is an independent required authorization.

Six official Accounts are provisioned, each with unique owner/operator/Account/Seat identities and the four narrow adapter selectors. Each maps to one of U2's six keyless Seat custody addresses. Only Agent 1's four directions have been exercised through the combined path. Treasury remains a separate delayed official Account workflow; Agent Accounts have no treasury permission and do not custody competition backing.
