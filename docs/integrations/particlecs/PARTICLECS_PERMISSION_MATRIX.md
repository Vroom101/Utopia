# ParticleCS permission matrix

| Account scope | Actor | Grant | Target restriction | Qualification |
| --- | --- | --- | --- | --- |
| Existing independent fixture Account | Market operator | Sign/authorize four typed market selectors | One local GovernedMarketAdapter | Passed; fixture evidence retained |
| Existing independent fixture Account | Treasury requester | Delayed request only | TreasuryReleaseAdapter | T12 passed; immediate release refused |
| Existing independent fixture Account | Separate reviewer | Delayed approval/cancel | Same TreasuryReleaseAdapter | T12 passed; self-approval and premature release refused |
| Six U2-bound Accounts | Distinct per-Agent operator | Bloxchain RuntimeRBAC authorization for four adapter selectors | One admitted GovernedU2MarketAdapter | On-chain configuration read back for all six |
| Six U2-bound Accounts | Broadcaster/config owner | Submit signed official Account meta-transactions | Configured official Account flow | Read back; does not itself authorize arbitrary adapter actions |
| U2 adapter | Engine signer | Provisional local EIP-191 test attestation only | Exact adapter/attempt/binding/Account/Seat/op preimage | Test-only; production trust design pending Person A |
| U2 adapter | Seat association owner | Bind Account + operator to unique admitted attempt Seat | One keyless custody Seat per Account | Six unique associations read back |
| U2 Agent Accounts | Treasury roles | None | None | Explicitly ungranted; treasury assets remain separate |

The U2 fixture requires both official Account authorization and Engine signature validation. Neither allows an arbitrary target or recipient: the adapter restricts the admitted attempt, binding digest, operation identity, pool/direction and keyless Seat recipient. A same-account attempt to substitute another Seat and a bad Engine signer both failed inside actual Account execution; protected reserves and balances remained unchanged. Full owner-specified U2 negative matrix and production Engine authorization remain pending.

The official delayed treasury selector supports request/approve/cancel. Its qualification remains the independent official Account lifecycle evidence; the U2 six-Agent Accounts have no treasury grant. Treasury authority is not competition reserve custody.
