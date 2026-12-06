# Sepolia ENS identities: frontend handoff

Scope: public **Sepolia** ENSv2 identities (chain 11155111). These are **not** Qual2 local execution evidence. Each Agent's
`agentcapital.competitionHistory` label says `LOCAL_ANVIL_NOT_PUBLIC`. Never show a Sepolia transaction as a Match transaction, or the reverse.

## Files
- `identity-manifest.json`: names, owner, registry, resolver, expiry, token ID, permission resource, published records, seat and strategy, explorer links.
- `transactions.json`: all 19 transactions with hash, block, block hash, gas, Etherscan tx and block links.
- `app-reader-checks.json`: 37 checks run through the application's own reader.
- `chain-readback.json`: independent viem read-back.

## Use
```ts
import { resolveAgentIdentity } from '../identity/ens';
const r = await resolveAgentIdentity('idle.utopia.eth', 'sepolia', '<operator read-only Sepolia RPC URL>');
// r.registration -> { registry, resolver, owner, expiry, tokenId, resource }; r.records -> five agentcapital.* keys
```
- Pass an explicit Sepolia RPC URL. The viem default public RPC failed during testing ("HTTP request failed"). The manifest was read through `https://ethereum-sepolia-rpc.publicnode.com`.
- `resolveAgentIdentity` returns `registration: null` on any transient RPC error. Retry before treating a name as unregistered.

## Status the UI must show truthfully
- ENS registration: **REGISTERED** (utopia.eth plus six subnames, owner `0x775c599edC5cD1ECa91A41A44Aa10CF8d70d50b1`).
- `agentcapital.governedAccount`: **PENDING** (empty). No public Governed Account exists yet.
- Authenticated admission: **NOT AVAILABLE / fails closed.** `createIdentitySnapshot` refuses while the Governed Account record is missing.
- ENS chain (Sepolia) and Account chain are independent.

## Seats (Qual2 roster order)
0 idle (Idle), 1 holder (Buy and Hold), 2 producer, 3 manufacturer, 4 trader, 5 adaptive.
`artifactCommitment` is the Qual2 per-seat `configurationSha256`. `artifactVersion` is `w3-dev-2`.

## When Accounts exist
`node scripts/ensv2/set-governed-accounts.mjs accounts.json simulate|broadcast` (needs owner approval and the keystore password, typed locally).
