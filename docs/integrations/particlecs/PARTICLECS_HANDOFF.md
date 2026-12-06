# ParticleCS handoff

## State

Canonical implementation candidate on top of ParticleCS `1720443b11afab404beebe1b8d3fb783b402fab0`. See the [compiled canonical ABI](../../../evidence/particlecs/canonical-local/canonical-adapter-abi.json) and [cross-language vector candidate](../../../evidence/particlecs/canonical-local/canonical-authorization-vectors.json), SHA-256 `e7cb0aa89cff1c2663641c2485277a16fbf420e63327e036528e7c7ef17860d8`. Reproduce the artifacts with the U2 Foundry build and `npm run export:u2-canonical` in `integrations/particlecs`. Keep **ABI_PENDING** pending Person A's independent Rust reproduction and joint ABI confirmation. The sections below retain the preceding provisional handoff and addresses for historical reference.

The live canonical sidecar is [governance-evidence.json](../../../evidence/particlecs/canonical-local/governance-evidence.json). The [Account manifest](../../../evidence/particlecs/canonical-local/agent-provisioning.json) and [deployment receipts](../../../evidence/particlecs/canonical-local/deployment-receipts.json) record the original admitted binding and six permission configurations. Final local scope is 24 six-Agent settlements, one separately reported epoch-2 renewal, and 31 refusals. The D6 terminal failure consumed the official Account nonce and did not consume economic replay state.

Lifecycle producer interface is `rotateSigner(address)`, `revokeEpoch(uint64)`, `activeSigner()`, `currentEpoch()`, `epochSigner(uint64)`, `epochActivatedBlock(uint64)`, `epochRevokedBlock(uint64)`, and `epochRevoked(uint64)`. The immutable authority used to change signers is exposed by `governanceAuthority()`. Events are `SignerRotated(uint64,address,address,uint256)`, `EpochRevoked(uint64,uint256)`, and `GovernedOperation(bytes32,address,address,uint8,bytes32,bytes32,bytes32,uint64,uint256,uint256,uint8,uint64,bytes32)`. The ABI export includes topics, indexing, and the official Account terminal event topics. Verify same-block changes by canonical transaction and log order.

Person A's port should use the TypeScript [preparation reference](../../../integrations/particlecs/src/canonical-authorization.ts) for the modified R1 request commitment and Account envelope. Keep the signed authorization, Account meta digest/nonce and broadcaster raw transaction durable together before any broadcast. At reconciliation, require the official Account terminal status plus same-receipt U2 evidence, and learn the actual Account ledger ID from the receipt. Renewal is an Engine decision after reconciliation. The local test checks adapter compatibility only. Public governance and Engine signer addresses require Person A's input, and a full governed 60-Turn Match and independent capture remain pending.

Checkpoint review verdict: **PASS_WITH_FINDINGS / CHECKPOINT_READY** for the provisional local fixture. Provisioning reports configuration only, and the receipt verifier checks governance attribution against canonical transaction and receipt data. A fresh local run verified four Agent 1 settlements and two refusals. See the [review and comparison packet](PARTICLECS_REVIEW.md) and [compiled provisional ABI](authorization-abi.provisional.json). The exact canonical shared specifications and Person A's complete draft remain outstanding. **AUTHORIZATION_ABI_PROVISIONAL**.

Workspace `C:/Users/HP/OneDrive/Desktop/Utopia`; branch `ParticleCS`; base `98cd82a417d1d3c339973b5539fe52b21158aafa`. Approved U2 source: `da6b5df58d245bdf66402d5e47da7205d74fd9df`, detached read-only at `C:/Users/HP/OneDrive/Desktop/Utopia-U2-Reference`. No commit, push, merge or public deployment. Tracked shared files are unchanged.

Actual local U2 path reached and exercised using official Bloxchain BasicAccounts, a fresh admitted U2 deployment, the actual PoolManager/Hook/Router/Custodian, and the ParticleCS adapter admitted as `swapOperator`. Four directions and two actual Account-mediated refusals are evidenced. This is a local integration test with provisional test-only Engine authorization, not production Engine approval or a complete Engine-driven Match.

## ParticleCS source inventory

- Existing independent contracts: `contracts/particlecs/src/GovernedMarketAdapter.sol`, `LocalMarketFixture.sol`, `FixedRouteToken.sol`, `TreasuryReleaseAdapter.sol`; regression `contracts/particlecs/test/LocalMarketFixture.t.sol`.
- U2 adapter: `contracts/particlecs/u2/src/GovernedU2MarketAdapter.sol`; deployment script `contracts/particlecs/u2/script/DeployGovernedU2Adapter.s.sol`; isolated Foundry profile `contracts/particlecs/foundry.toml` (`--profile u2`).
- SDK entry points: `npm run provision:account`, `provision:agents`, `qualify:agents`, `qualify:u2`, `verify:u2`, `provision:u2-agents`, `demo:governance`, `demo:treasury`, `prepare:sepolia`.
- Actual evidence: historical `evidence/particlecs/u2-deployment.json` and `governed-u2-local.json`, plus independent Account/market/treasury evidence. The fresh configuration manifest, verified U2 sidecar and deployment receipt references are under `evidence/particlecs/remediation/`. The earlier manifest with unsupported execution labels remains a local historical record.

## Current actual U2 fixture

Chain 31337; attempt `0xd7ab6e3cae22a6858cac39fe9222b58435c2fb7e5c7f6c95be1792c88c137040`; binding digest `0x16d9eea076631ad57a34d6968c4b6b6990003c1a37a8099c515738daa19ddbf4`; Authority `0xed17543171C1459714cdC6519b58fFcC29A3C3c9`; adapter/swapOperator `0x677df0cb865368207999F2862Ece576dC56D8dF6`; PoolManager `0x0Cf17D5DcDA9cF25889cEc9ae5610B0FB9725F65`; Hook `0x91e2998FEC62e606E270360450a8F60Edba1EA88`; Router `0xCf66440425bB62bFC727D7143A6C9B6a2D2EaC7C`; SettlementCustodian `0x26812E14457D7Ff2a1F4B02105b42e3705D5da90`. Authority deployment gas 4,751,861; adapter deployment gas 2,567,387. Admission receipt/hash is recorded in Foundry broadcast evidence; read actual binding from the `u2-deployment.json` manifest.

| Direction | Account | Input → output | Ordinal | Transaction |
| --- | --- | ---: | ---: | --- |
| Buy RAW | `0x85FdC019CED2E45cf702ecc3ccBdfd01C7D78269` | 100,000 → 9 | 1 | `0xb4726dd1c6b2819d935624e50bbe935490e1fb9a2f8a39fdd1146a01f76e84ef` |
| Sell RAW | same | 10 → 99,925 | 2 | `0xa4c8c303718c4cd0c090db3e7820b76c065d5454c9066e289e140fa18d293a79` |
| Buy PART | same | 100,000 → 3 | 3 | `0x15411acee3b76d335a17b367af66209d6b580729dce7d4a4958f0788b76268d5` |
| Sell PART | same | 5 → 143,710 | 4 | `0xda07a234e97c7e36e4d7365662aae75fb5cf165d37ddfcc196b593d4947e7356` |

Actual input/output, reserves, block hashes, gas, payload commitments and decoded same-receipt U2 settlement events are in the JSON sidecar. Rejected Account operations returned `BadAssociation()` (`0x2c6ee68d`) for Seat substitution and `BadEngineAuthorization()` (`0x875a5be9`) for a wrong test signer. Neither changed the shared ordinal (stayed 4), reserves, custody, or Seat balances. ERC-6909 claims equal live hook reserve backing; protected ERC-20 total supplies reconcile between custodian and PoolManager.

## Six-Agent and Account configuration

Six genuine clones are verified against BasicFactory `0x5fc8d32690cc91d4c39d9d3abcbd16989f875707`; factory-lineage events and clone creation transactions are read from chain. Six unique owners, operators, Accounts and keyless U2 Seat custody addresses have exact owner/role/target readback. All six Accounts allow only the four adapter selectors; each has its own operator and no treasury permissions. Two-Account rerun reused both deterministic clones. Only Agent 1's U2 operation suite is exercised; five remaining Account U2 operation suites are pending. Earlier independent fixture evidence has 24 operations across six Accounts and remains a separate qualification.

## Engine authorization proposal and trust boundary

Local implementation uses the exact provisional preimage in `PARTICLECS_INTEGRATION_CONTRACT.md`, signed by local Anvil actor 5. This is test-only. Proposed production interface: Engine-authorized EIP-712 attestation binding chain ID/execution domain, Account, logical Match, attempt ID, binding digest, Seat, direction, U2 logical operation key and payload commitment, exact input/min-output and expected pre/post reserves, ordinal, and inclusive deadline/valid-until. It should be verified on-chain by an Engine-authorized signer/verifier with an explicit rotation/trust policy. Person A must agree to the production type hash, signer authority, and verification boundary before this test mechanism is replaced or treated as production.

## ERC-1271 / Person C

The installed official BasicAccount ABI omits `isValidSignature(bytes32,bytes)`. A real clone call reverted with official `NotSupported()` (`0xa0387940`). ENS admission must not assume ERC-1271. Supported evidence is owner readback plus official RuntimeRBAC role membership, GuardController selector/target readback, and verification of the Bloxchain meta-transaction authorization that successfully executed the Account action. Trust must include the queried chain/factory and official Bloxchain signature workflow. No Person C source was changed; ENS redesign requires their agreement.

## Commands and test results

Start owned local Anvil: `anvil --host 127.0.0.1 --port 18562 --chain-id 31337 --accounts 30 --balance 1000000`.

Then from `integrations/particlecs`: `PARTICLECS_RPC_URL=http://127.0.0.1:18562 npm run provision:account`; `PARTICLECS_AGENT_COUNT=6 npm run provision:agents`; `npm run qualify:u2`; `npm run verify:u2`; `npm run provision:u2-agents`. (On PowerShell set variables with `$env:...`.) The U2 deployment is launched from `contracts/particlecs` by `forge script '../../../Utopia-U2-Reference/contracts/uniswap-v4/script/DeployU2Attempt.s.sol:DeployU2Attempt' --profile u2 --sig 'run(string,string)' './u2/attempt-input.json' '../../evidence/particlecs/u2-deployment.json' --rpc-url http://127.0.0.1:18562 --unlocked --sender <controller-deployer> --broadcast`.

Results this sprint: `npm run build` passed; default Foundry build passed; default Foundry tests 2/2 passed; `forge fmt --check --profile u2` passed; U2-profile build passed; U2-profile `forge test` compiled and reported **no tests found**; live TS U2 qualification executed four positive settlements and two negative Account operations. The earlier independent local treasury and 24-operation fixture evidence is retained; it was not replayed on the fresh integration chain.

## Remaining requirements and Person A integration

1. Person A must approve production Engine authorization and the final U3/U4 evidence encoding; the supplied `TEAM_INTEGRATION_INTERFACE.md` and `U3U4_SHARED_EVIDENCE_PROFILE.md` were not present in either checkout.
2. Exercise all four operations and negative authorization cases for Agents 2–6, including wrong attempt/digest/payload, replay/ordinal/deadline, unauthorized direction/recipient, direct Authority/Custodian access, fenced/completed attempt, and underlying settlement failure. These are not claimed passed here.
3. Add/execute a full Engine-driven Match port preserving Start ordering, shared shock/swap ordinal, native fees, exactly-once application and unknown-outcome reconciliation. This isolated fixture is not that Match.
4. Run public HTTPS Sepolia RPC gas estimates when an approved endpoint is available; no public transaction was broadcast.

Proposed uncommitted checkpoint groups: (1) pinned U2 profile and adapter, (2) SDK provisioning/configuration/qualification scripts, (3) actual evidence and regression docs. Scoped ignored dependency/build/log paths remain untracked. No commit, push or merge was made.
