// Tests utopia.eth and the six Agent names through the application's own ENS reader, checks fail-closed behaviour,
// and writes SANITIZED public evidence (no secrets: the commitment secret in state.json is never copied).
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createPublicClient, http, isAddressEqual } from 'viem';
import { sepolia } from 'viem/chains';
import { resolveAgentIdentity } from '../../src/identity/ens.ts';
import { readEnsAuthority } from '../../src/identity/ens-authority.ts';
import { createIdentitySnapshot } from '../../src/identity/snapshot.ts';

const RPC = process.env.UTOPIA_SEPOLIA_RPC_URL ?? 'https://ethereum-sepolia-rpc.publicnode.com';
const WALLET = '0x775c599edC5cD1ECa91A41A44Aa10CF8d70d50b1';
const OUTSIDER = '0x000000000000000000000000000000000000dEaD';
const here = (p) => new URL(p, import.meta.url);
const state = JSON.parse(readFileSync(here('../../evidence/sepolia-provision/state.json')));
const outDir = here('../../evidence/sepolia-provision/public/'); mkdirSync(outDir, { recursive: true });
const client = createPublicClient({ chain: sepolia, transport: http(RPC) });
const names = ['utopia.eth', ...['idle', 'holder', 'producer', 'manufacturer', 'trader', 'adaptive'].map(l => `${l}.utopia.eth`)];
const SEAT = { idle: 0, holder: 1, producer: 2, manufacturer: 3, trader: 4, adaptive: 5 };
const STRATEGY = ['Idle', 'Buy and Hold', 'Producer', 'Manufacturer', 'Trader', 'Adaptive'];
const explorer = (kind, v) => `https://sepolia.etherscan.io/${kind}/${v}`;
const rows = []; const checks = [];
const check = (name, ok, detail) => { checks.push({ name, pass: !!ok, detail }); console.log(ok ? 'PASS' : 'FAIL', name); };

for (const name of names) {
  let r; // the application's actual reader; it returns registration=null on any RPC error, so retry transient nulls
  for (let i = 0; i < 4; i++) { r = await resolveAgentIdentity(name, 'sepolia', RPC); if (r.registration) break; await new Promise(x => setTimeout(x, 1500)); }
  const reg = r.registration;
  const label = name.split('.')[0];
  const row = { name, ensChainId: r.chainId, network: 'Sepolia (ENSv2)', readAtBlock: r.blockNumber, readAtBlockHash: r.blockHash,
    registry: reg?.registry ?? null, resolver: reg?.resolver ?? null, owner: reg?.owner ?? null, expiry: reg?.expiry ?? null,
    expiryUtc: reg ? new Date(Number(reg.expiry) * 1000).toISOString() : null, tokenId: reg?.tokenId ?? null, permissionResource: reg?.resource ?? null,
    resolvedAddress: r.resolvedAddress, records: r.records, etherscanOwner: reg ? explorer('address', reg.owner) : null };
  if (label in SEAT) Object.assign(row, { seat: SEAT[label], strategy: STRATEGY[SEAT[label]] });
  check(`${name}: registered, owned by approved wallet, resolver set`, reg && isAddressEqual(reg.owner, WALLET) && reg.resolver !== '0x0000000000000000000000000000000000000000');
  if (label in SEAT) {
    check(`${name}: participant/artifactCommitment/artifactVersion/competitionHistory published`,
      r.records.participant && r.records.artifactCommitment && r.records.artifactVersion && r.records.competitionHistory);
    check(`${name}: governedAccount remains PENDING (empty)`, r.records.governedAccount === null);
    // Fail closed 1: the application refuses to create an identity snapshot without a matching Governed Account record.
    let refused = false;
    try { await createIdentitySnapshot({ participantId: WALLET, agentName: name, governedAccount: '0x' + '22'.repeat(20),
      submittedArtifactCommitment: r.records.artifactCommitment, submittedArtifactVersion: r.records.artifactVersion, network: 'sepolia' }, r); } catch { refused = true; }
    check(`${name}: snapshot/admission REFUSED while governedAccount is pending`, refused);
    // Authority reader: owner accepted, unrelated controller rejected.
    const snap = { agentName: name, ens: r };
    const asOwner = await readEnsAuthority(client, snap, WALLET);
    const asOutsider = await readEnsAuthority(client, snap, OUTSIDER);
    check(`${name}: authority reader accepts the owner`, !!asOwner);
    check(`${name}: authority reader rejects an unauthorised controller`, asOutsider === null);
    if (asOwner) row.authority = { registry: asOwner.current.registry, resolver: asOwner.current.resolver, tokenId: asOwner.current.tokenId, resource: asOwner.current.resource };
    row.governedAccountStatus = 'PENDING_PERSON_B';
    row.admission = 'FAILS_CLOSED_UNTIL_GOVERNED_ACCOUNT_PUBLISHED';
  }
  rows.push(row);
}
const allPass = checks.every(c => c.pass);
const txs = state.txs.map(({ step, note, to, functionName, hash, block, blockHash, gasUsed }) => ({ step, note, to, functionName, hash, block, blockHash, gasUsed,
  etherscanTx: explorer('tx', hash), etherscanBlock: explorer('block', block) }));
const manifest = {
  schema: 'utopia.sepolia-ens-identity-manifest.v1', network: 'Sepolia (ENSv2)', chainId: 11155111,
  scope: 'PUBLIC_SEPOLIA_ENS_ONLY. These are NOT Qual2 local execution evidence; competitionHistory records label the Qual2 link as LOCAL_ANVIL_NOT_PUBLIC.',
  parent: 'utopia.eth', wallet: WALLET, ensRegistry: '0xd4ebcbbdf463c9c45784603db0ddd499bc44a8b4', ethRegistrar: '0xf633e7fc17e2bbe0d0965d18ec1821dcb754a3d3',
  paymentToken: { symbol: 'MockUSDC', address: '0x240b0316df57887dbbe58b586508b19e633a14aa' },
  permissionedResolver: state.resolver, userRegistry: state.userRegistry, userRegistryFactory: '0xda70306c98e97ece36f997a21368e53298572991',
  recordKeys: ['agentcapital.participant', 'agentcapital.governedAccount', 'agentcapital.artifactCommitment', 'agentcapital.artifactVersion', 'agentcapital.competitionHistory'],
  governedAccountStatus: 'PENDING: no public Governed Account exists yet (Person B). Authenticated admission is NOT claimed and fails closed.',
  identities: rows, checks: { allPass, total: checks.length }, verifiedAt: new Date().toISOString(),
};
writeFileSync(new URL('identity-manifest.json', outDir), JSON.stringify(manifest, null, 2));
writeFileSync(new URL('transactions.json', outDir), JSON.stringify({ chainId: 11155111, network: 'Sepolia', transactions: txs }, null, 2));
writeFileSync(new URL('app-reader-checks.json', outDir), JSON.stringify({ reader: 'apps/web/src/identity/ens.ts resolveAgentIdentity + ens-authority.ts readEnsAuthority', rpc: 'public RPC (no credentials)', checks }, null, 2));
console.log(`\n${checks.filter(c => c.pass).length}/${checks.length} checks passed`);
process.exit(allPass ? 0 : 1);
