// Verified Sepolia ENS identity directory for the six Qual2 Agents (public ENS only; never Qual2 execution evidence).
import { sha256Hex } from './strategy-roster.ts';

export const SEPOLIA_CHAIN_ID = 11155111;
export const ENS_MANIFEST_SHA256 = '2efb5c7e1899b9fd2c25961bfbf88a4fa64bd5a8964b38cb9bfeeb5cea44c9e7';
export const ENS_TRANSACTIONS_SHA256 = '25d28307e21013d24770d60648574071e3cbd4979858f807e02bc7d853e55b26';
export const PARENT_NAME = 'utopia.eth';
export const EXPECTED_LABELS = ['idle', 'holder', 'producer', 'manufacturer', 'trader', 'adaptive'] as const;

export type EnsCityErrorCode = 'DIGEST' | 'FORMAT' | 'NETWORK' | 'PARENT' | 'AGENTS' | 'STRATEGY' | 'TRANSACTIONS' | 'RECORDS';
export class EnsCityError extends Error {
  readonly code: EnsCityErrorCode;
  constructor(code: EnsCityErrorCode, message: string) { super(message); this.code = code; }
}

export interface EnsTx { step: string; hash: string; block: string; functionName: string; url: string; blockUrl: string }
export interface EnsAgent {
  name: string; label: string; seat: string; strategy: string; owner: string; expiryUtc: string; expiry: string; tokenId: string;
  registry: string; resolver: string; participant: string; artifactCommitment: string; artifactVersion: string; competitionHistory: string;
  /** Always PENDING: no public Governed Account exists, and admission fails closed until one is published. */
  governedAccount: 'PENDING'; admission: 'NOT_AVAILABLE';
  registerTx: EnsTx; recordsTx: EnsTx; readAtBlock: string;
}
export interface EnsCity {
  parent: string; chainId: number; network: string; wallet: string; registry: string; ethRegistrar: string; resolver: string; userRegistry: string;
  parentExpiryUtc: string; agents: EnsAgent[]; transactions: EnsTx[]; manifestSha256: string; transactionsSha256: string;
  readerChecks: { total: number; passed: number }; verifiedAt: string;
}

const HASH = /^0x[0-9a-f]{64}$/;
const ADDRESS = /^0x[0-9a-fA-F]{40}$/;
const parse = (bytes: Uint8Array, what: string) => {
  try { return JSON.parse(new TextDecoder().decode(bytes)); } catch { throw new EnsCityError('FORMAT', `${what} is not valid JSON.`); }
};
const txUrl = (hash: string) => `https://sepolia.etherscan.io/tx/${hash}`;

interface Inputs {
  manifestBytes: Uint8Array; transactionsBytes: Uint8Array; checksBytes?: Uint8Array;
  /** Verified native strategy names by Seat (from the Qual2 roster). When supplied each Seat's strategy must agree. */
  strategies?: Map<string, string>;
  expectedManifestSha256?: string; expectedTransactionsSha256?: string;
}

export async function verifyEnsCity(input: Inputs): Promise<EnsCity> {
  const manifestSha = await sha256Hex(input.manifestBytes), txSha = await sha256Hex(input.transactionsBytes);
  if (manifestSha !== (input.expectedManifestSha256 ?? ENS_MANIFEST_SHA256)) throw new EnsCityError('DIGEST', 'ENS identity manifest digest does not match the pinned digest.');
  if (txSha !== (input.expectedTransactionsSha256 ?? ENS_TRANSACTIONS_SHA256)) throw new EnsCityError('DIGEST', 'Sepolia transaction list digest does not match the pinned digest.');
  const m = parse(input.manifestBytes, 'Manifest'), t = parse(input.transactionsBytes, 'Transactions');
  if (m?.schema !== 'utopia.sepolia-ens-identity-manifest.v1' || !Array.isArray(m.identities)) throw new EnsCityError('FORMAT', 'Unsupported ENS manifest.');
  if (m.chainId !== SEPOLIA_CHAIN_ID || t?.chainId !== SEPOLIA_CHAIN_ID) throw new EnsCityError('NETWORK', 'ENS evidence is not for Ethereum Sepolia (11155111).');
  if (m.parent !== PARENT_NAME) throw new EnsCityError('PARENT', `Parent namespace must be ${PARENT_NAME}.`);
  if (!ADDRESS.test(m.wallet)) throw new EnsCityError('FORMAT', 'Invalid wallet address.');

  const txs: EnsTx[] = (t.transactions ?? []).map((x: any): EnsTx => {
    if (!HASH.test(x?.hash) || x.etherscanTx !== txUrl(x.hash)) throw new EnsCityError('TRANSACTIONS', `Transaction ${String(x?.step)} has an invalid hash or explorer link.`);
    return { step: String(x.step), hash: x.hash, block: String(x.block), functionName: String(x.functionName), url: x.etherscanTx, blockUrl: String(x.etherscanBlock) };
  });
  const step = (name: string) => {
    const found = txs.find((x) => x.step === name);
    if (!found) throw new EnsCityError('TRANSACTIONS', `Missing transaction ${name}.`);
    return found;
  };

  const parent = m.identities.find((i: any) => i?.name === PARENT_NAME);
  if (!parent || parent.owner !== m.wallet || !parent.resolver || !parent.registry) throw new EnsCityError('PARENT', 'Parent namespace is not registered to the approved wallet.');
  const agents: EnsAgent[] = EXPECTED_LABELS.map((label, seatIndex) => {
    const name = `${label}.${PARENT_NAME}`;
    const id = m.identities.find((i: any) => i?.name === name);
    if (!id) throw new EnsCityError('AGENTS', `Missing identity ${name}.`);
    if (id.ensChainId !== SEPOLIA_CHAIN_ID || id.seat !== seatIndex) throw new EnsCityError('AGENTS', `${name} is not bound to Seat ${seatIndex} on Sepolia.`);
    if (id.owner !== m.wallet) throw new EnsCityError('AGENTS', `${name} is not owned by the approved wallet.`);
    const r = id.records ?? {};
    if (r.participant !== m.wallet) throw new EnsCityError('RECORDS', `${name} participant record does not match its owner.`);
    if (!HASH.test(r.artifactCommitment) || typeof r.artifactVersion !== 'string' || !r.artifactVersion) throw new EnsCityError('RECORDS', `${name} has no artifact commitment.`);
    if (typeof r.competitionHistory !== 'string' || !r.competitionHistory.includes('LOCAL_ANVIL_NOT_PUBLIC') || !r.competitionHistory.includes(`seat${seatIndex}`)) {
      throw new EnsCityError('RECORDS', `${name} competition history is not labelled as the local Qual2 run for Seat ${seatIndex}.`);
    }
    if (r.governedAccount) throw new EnsCityError('RECORDS', `${name} unexpectedly lists a Governed Account; this build only supports the pending state.`);
    if (id.admission !== 'FAILS_CLOSED_UNTIL_GOVERNED_ACCOUNT_PUBLISHED') throw new EnsCityError('RECORDS', `${name} admission status is not fail-closed.`);
    const strategy = input.strategies?.get(String(seatIndex));
    if (input.strategies && strategy !== id.strategy) throw new EnsCityError('STRATEGY', `${name} strategy "${String(id.strategy)}" disagrees with the verified Qual2 Seat ${seatIndex} policy "${String(strategy)}".`);
    const up = label.toUpperCase();
    return {
      name, label, seat: String(seatIndex), strategy: String(id.strategy), owner: id.owner, expiry: String(id.expiry), expiryUtc: String(id.expiryUtc),
      tokenId: String(id.tokenId), registry: id.registry, resolver: id.resolver, participant: r.participant, artifactCommitment: r.artifactCommitment,
      artifactVersion: r.artifactVersion, competitionHistory: r.competitionHistory, governedAccount: 'PENDING', admission: 'NOT_AVAILABLE',
      registerTx: step(`S9_REGISTER_${up}`), recordsTx: step(`S10_RECORDS_${up}`), readAtBlock: String(id.readAtBlock),
    };
  });
  let readerChecks = { total: 0, passed: 0 };
  if (input.checksBytes) {
    const c = parse(input.checksBytes, 'Reader checks');
    const list: Array<{ pass?: boolean }> = Array.isArray(c?.checks) ? c.checks : [];
    readerChecks = { total: list.length, passed: list.filter((x) => x.pass === true).length };
  }
  return {
    parent: PARENT_NAME, chainId: SEPOLIA_CHAIN_ID, network: 'Ethereum Sepolia', wallet: m.wallet, registry: parent.registry, ethRegistrar: m.ethRegistrar,
    resolver: parent.resolver, userRegistry: m.userRegistry, parentExpiryUtc: String(parent.expiryUtc), agents, transactions: txs,
    manifestSha256: manifestSha, transactionsSha256: txSha, readerChecks, verifiedAt: String(m.verifiedAt ?? ''),
  };
}

/** Seat -> ENS name map used for labels. Only verified identities contribute; nothing is inferred. */
export const ensNamesBySeat = (city: EnsCity | undefined): Record<string, string> =>
  city ? Object.fromEntries(city.agents.map((a) => [a.seat, a.name])) : {};
