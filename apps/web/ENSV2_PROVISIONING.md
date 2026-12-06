# Utopia ENSv2 provisioning on Sepolia

The proposed parent is `utopia.eth`. Run `node scripts/ensv2/check-namespace.mjs utopia.eth` from `apps/web` with an approved `UTOPIA_SEPOLIA_RPC_URL`. This reads ownership, expiry, resolver, subregistry, registrar availability and a one-year MockUSDC quote, including draft ERC-20 approval calldata. See the recorded results in [Utopia ENSv2 qualification](UTOPIA_ENS_QUALIFICATION.md).

## Owner-approved setup

1. Register the parent through the official Sepolia ENS interface or the ENSv2 ETH Registrar. Use test ETH for gas and the supported MockUSDC token for the fee. Requote immediately before registering. For direct calls, privately generate and retain a random 32-byte secret, call `makeCommitment` over the final name, owner, resolver, child registry, duration and referrer, submit `commit`, wait the registrar's required commitment age, approve the registrar for the quoted amount, and reveal the identical inputs with the payment token. Use the registrar's on-chain commitment age limits.
2. Deploy and initialize the reviewed ENSv2 UserRegistry proxy using the official factory. Assign a registrar account with `ROLE_REGISTRAR`, and review which root roles the operator retains. Use separate Permissioned Resolvers with explicitly authorized record writers for the independently owned names.
3. Run `node scripts/ensv2/prepare-subnames.mjs ownership.json`. The manifest supplies `parentName`, `userRegistry`, `parentController`, `registrar` and an `identities` array of objects with `label`, `owner`, `resolver` and `expiry` (decimal Unix seconds). The script reads live registry state and simulates attachment or individual registrations. Once the registry is attached, rerun to prepare registration calldata. The new owners receive the name-level resolver management and transfer roles.
4. Start with one of the proposed labels: `idle`, `holder`, `producer`, `manufacturer`, `trader` or `adaptive`. Once that identity qualifies, repeat for up to six. Future participants can bring authorized names. Recheck the resolved name, resolver and records after each write.

The scripts prepare and simulate calls. Public registration, deployment and record updates require owner authorization. [ENSv2 registrar](https://docs.ens.domains/ensv2/eth-registrar/) · [UserRegistry](https://docs.ens.domains/ensv2/registry-template/) · [Subnames](https://docs.ens.domains/ensv2/subnames/)

## Record configuration

Run `node scripts/ensv2/prepare-record-calls.mjs records.json --check-live`. The manifest supplies `chainId` (11155111), `parentName`, `recordWriter`, and one to six `identities` with `label`, `participant`, `governedAccount`, `artifactCommitment`, `artifactVersion` and `competitionHistory`. It discovers each resolver through the Universal Resolver and simulates the DNS-encoded text setters from the declared writer. The offline mode takes an explicit `resolver` and labels its output as draft calldata. Pass the live plan back through the check immediately before authorizing a transaction, since resolver pointers can change. Configure forward addresses through the ENS App where needed. [Permissioned Resolver](https://docs.ens.domains/ensv2/permissioned-resolver/)

## Staged record-key migration

The team interface still specifies `agentcapital.*` for all five keys. The current readers, writers and signed admission proofs use that contract. The proposed transition is to agree a versioned `utopia.*` profile with Person A and Person B, read it by explicit version, preserve legacy reads, and introduce dual writes only once the team has agreed on equality checks and precedence. Bind the profile version in any new proof format. Keep existing snapshots and signed bytes verifiable with their original rules.
