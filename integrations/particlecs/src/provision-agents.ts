import { readFileSync, writeFileSync, mkdirSync, existsSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { BasicFactory, SecureOwnable, assertOwnedAccount } from '@bloxchain/sdk';
import type { Address, Chain } from 'viem';
import { createPublicClient, defineChain, http } from 'viem';
import { localActors, localWallet } from './local-actors.js';

type ProvisionEvidence = { chainId: number; deployments: Record<string, { address: Address }>; account: { address: Address } };
const root = resolve(fileURLToPath(new URL('..', import.meta.url)), '../..');
const evidenceDir = process.env.PARTICLECS_EVIDENCE_DIR ?? resolve(root, 'evidence/particlecs');
const source = JSON.parse(readFileSync(resolve(evidenceDir, 'basic-account.json'), 'utf8')) as ProvisionEvidence;
const rpcUrl = process.env.PARTICLECS_RPC_URL ?? 'http://127.0.0.1:18545';
const chainId = 31337;
const chain: Chain = defineChain({ id: chainId, name: 'ParticleCS local agent provisioning', nativeCurrency: { name: 'Anvil Ether', symbol: 'ETH', decimals: 18 }, rpcUrls: { default: { http: [rpcUrl] } } });
const publicClient = createPublicClient({ chain, transport: http(rpcUrl) });
const count = Number(process.env.PARTICLECS_AGENT_COUNT ?? '2');
if (!Number.isInteger(count) || count < 2 || count > 6) throw new Error('PARTICLECS_AGENT_COUNT must be between 2 and 6; qualify two first, then extend to six');
const actors = await localActors(publicClient, 30);
const accountFor = (index: number) => actors[index]!;
const reviewer = accountFor(28);
const broadcaster = accountFor(1);
const recovery = accountFor(4);

async function main() {
  if (source.chainId !== chainId || await publicClient.getChainId() !== chainId) throw new Error('Refusing non-local or mismatched chain evidence');
  const factoryAddress = source.deployments.BasicFactory.address;
  if ((await publicClient.getCode({ address: factoryAddress })) === '0x') throw new Error('Official factory from evidence is not deployed on this RPC; run provision:account first');
  const factory = new BasicFactory(publicClient, undefined, factoryAddress, chain, 16_777_216n);
  const manifestPath = resolve(evidenceDir, 'agent-provisioning.json');
  const previous = existsSync(manifestPath) ? JSON.parse(readFileSync(manifestPath, 'utf8')) as { agents?: Array<{ account: Address; creationTransaction?: string | null }>; twoAccountRerun?: unknown } : undefined;
  const agents: Array<Record<string, unknown>> = [];
  for (let i = 0; i < count; i += 1) {
    const owner = accountFor(10 + i);
    const operator = accountFor(16 + i);
    const seat = accountFor(22 + i);
    const index = 0n;
    const predicted = await factory.predictClone({ deployer: owner, initialOwner: owner, index });
    let txHash: string | null = null;
    if (!(await factory.isClone(predicted))) {
      const ownerWallet = localWallet(owner, chain, rpcUrl);
      const ownerFactory = new BasicFactory(publicClient, ownerWallet, factoryAddress, chain, 16_777_216n);
      const pending = await ownerFactory.cloneBloxDeterministic({ initialOwner: owner, broadcaster, recovery, timeLockPeriodSec: 86_400n, index }, { from: owner, gas: 16_777_216n });
      const receipt = await pending.wait();
      if (receipt.status !== 'success') throw new Error(`Official deterministic clone failed for Agent ${i + 1}`);
      txHash = receipt.transactionHash;
    }
    if (!(await factory.isClone(predicted))) throw new Error(`Predicted Account ${predicted} is not an official factory clone`);
    await assertOwnedAccount(publicClient, predicted, owner);
    const config = new SecureOwnable(publicClient, undefined, predicted, chain, owner);
    if ((await config.owner()).toLowerCase() !== owner.toLowerCase() || (await config.getTimeLockPeriodSec()) !== 86_400n) throw new Error(`Account readback mismatch for Agent ${i + 1}`);
    const priorTransaction = previous?.agents?.find((item) => item.account.toLowerCase() === predicted.toLowerCase())?.creationTransaction;
    agents.push({ agentId: `agent-${i + 1}`, account: predicted, owner, ownerReadback: await config.owner(), operator, seat, reviewer, broadcaster, recovery, chainId, factory: factoryAddress, timelockSeconds: '86400', creationTransaction: txHash ?? priorTransaction ?? null, reusedOnThisRun: txHash === null, cloneVerified: true, permissionScopeStatus: 'PENDING: market adapter deployment and per-account GuardController/RuntimeRBAC configuration', marketPermissions: 'NOT_CONFIGURED', treasuryPermissions: 'NOT_CONFIGURED; no treasury authority assigned' });
  }
  if (new Set(agents.map((x) => (x.operator as string).toLowerCase())).size !== agents.length || new Set(agents.map((x) => (x.seat as string).toLowerCase())).size !== agents.length || new Set(agents.map((x) => (x.account as string).toLowerCase())).size !== agents.length) throw new Error('Agent operator, Seat, or Account identities collided');
  const output = { evidenceVersion: 'particlecs-agent-provisioning-v1', environment: 'LOCAL_ANVIL_ONLY; ACCOUNTS_ONLY_NOT_GOVERNANCE_QUALIFIED', chainId, factory: factoryAddress, requestedCount: count, provisionedCount: agents.length, twoAccountRerun: count === 2 ? { requestedCount: 2, secondRunReusedExisting: agents.every((item) => item.reusedOnThisRun), creationTransactionsOnRerun: agents.filter((item) => !item.reusedOnThisRun).length } : previous?.twoAccountRerun, rerunBehavior: 'predict deterministic clone and reuse it only after official factory clone and owner checks; preserve first creation transaction in manifest', agents };
  mkdirSync(evidenceDir, { recursive: true });
  writeFileSync(resolve(evidenceDir, 'agent-provisioning.json'), `${JSON.stringify(output, (_key, value) => typeof value === 'bigint' ? value.toString() : value, 2)}\n`);
  console.log(JSON.stringify(output, (_key, value) => typeof value === 'bigint' ? value.toString() : value, 2));
}
main().catch((error: unknown) => { console.error(error); process.exitCode = 1; });
