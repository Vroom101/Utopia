import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  BasicFactory, GuardController, MetaTransactionSigner, RuntimeRBAC, SecureOwnable, TxAction,
  GuardConfigActionType, RoleConfigActionType, GUARD_CONTROLLER_FUNCTION_SELECTORS,
  GUARD_CONTROLLER_OPERATION_TYPES, RUNTIME_RBAC_FUNCTION_SELECTORS, RUNTIME_RBAC_OPERATION_TYPES,
  encodeRegisterFunction, encodeAddTargetToWhitelist, guardConfigBatchExecutionParams,
  encodeCreateRole, encodeAddWallet, encodeAddFunctionToRole, roleConfigBatchExecutionParams,
} from '@bloxchain/sdk';
import type { Abi, Address, Chain, Hex } from 'viem';
import { createPublicClient, decodeEventLog, defineChain, http, keccak256, stringToBytes, toFunctionSelector } from 'viem';
import { formatAbiItem } from 'viem/utils';
import { canonicalEvidenceDirectory } from './canonical-authorization.js';
import { configurationOnlyU2Status } from './u2-configuration-status.js';
import { localActors, localWallet } from './local-actors.js';

const root = resolve(fileURLToPath(new URL('..', import.meta.url)), '../..');
const evidenceDir = canonicalEvidenceDirectory(root, process.env.PARTICLECS_EVIDENCE_DIR);
const rpcUrl = process.env.PARTICLECS_RPC_URL ?? 'http://127.0.0.1:18562';
const chainId = 31337;
const chain: Chain = defineChain({ id: chainId, name: 'ParticleCS six-Agent U2 local config', nativeCurrency: { name: 'Anvil Ether', symbol: 'ETH', decimals: 18 }, rpcUrls: { default: { http: [rpcUrl] } } });
const client = createPublicClient({ chain, transport: http(rpcUrl) });
const actors = await localActors(client, 30);
const admin = actors[0]!; const broadcaster = actors[1]!;
const adminWallet = localWallet(admin, chain, rpcUrl); const broadcasterWallet = localWallet(broadcaster, chain, rpcUrl);
const seed = JSON.parse(readFileSync(resolve(evidenceDir, 'basic-account.json'), 'utf8')) as any;
const manifest = JSON.parse(readFileSync(resolve(evidenceDir, 'agent-provisioning.json'), 'utf8')) as any;
const deployment = JSON.parse(readFileSync(resolve(evidenceDir, 'u2-deployment.json'), 'utf8')) as any;
const adapter = deployment.binding.swapOperator as Address;
const adapterAbi = JSON.parse(readFileSync(resolve(root, 'contracts/particlecs/out-u2/GovernedU2MarketAdapter.sol/GovernedU2MarketAdapter.json'), 'utf8')).abi as Abi;
const routerAbi = JSON.parse(readFileSync(resolve(root, 'contracts/particlecs/out-u2/AgentCapitalSwapRouter.sol/AgentCapitalSwapRouter.json'), 'utf8')).abi as Abi;
const functions = ['buyRaw', 'sellRaw', 'buyPart', 'sellPart'].map((name) => {
  const item = adapterAbi.find((entry) => entry.type === 'function' && entry.name === name);
  if (!item || item.type !== 'function') throw new Error(`Missing adapter ABI function ${name}`);
  return { name, item, signature: formatAbiItem(item), selector: toFunctionSelector(item) };
});
const roleHash = keccak256(stringToBytes('AGENT_U2_MARKET_OPERATOR'));
const legacySelectors = ['0x90bf7ee4', '0xe209c36e', '0x9579b8a8', '0xfe175c0e'] as const;
const serialize = (_key: string, value: unknown) => typeof value === 'bigint' ? value.toString() : value;
const wallet = (address: Address) => localWallet(address, chain, rpcUrl);

async function write(address: Address, abi: Abi, functionName: string, args: readonly unknown[], signer = adminWallet) {
  const hash = await signer.writeContract({ address, abi, functionName, args } as never);
  const receipt = await client.waitForTransactionReceipt({ hash });
  if (receipt.status !== 'success') throw new Error(`${functionName} reverted: ${hash}`);
  return receipt;
}

async function configure(agent: any) {
  const ownerGuard = new GuardController(client, wallet(agent.owner), agent.account, chain);
  const broadcasterGuard = new GuardController(client, broadcasterWallet, agent.account, chain);
  const rbac = new RuntimeRBAC(client, wallet(agent.owner), agent.account, chain);
  const guardDefinitions = seed.deployments.GuardControllerDefinitions.address as Address;
  const rbacDefinitions = seed.deployments.RuntimeRBACDefinitions.address as Address;
  let configured = false;
  try { await rbac.getRole(roleHash); configured = true; }
  catch (error) { if (!(error instanceof Error) || !error.message.includes('ResourceNotFound')) throw error; }
  const txs: string[] = [];
  if (!configured) {
    const guardActions = functions.flatMap((fn) => [
      { actionType: GuardConfigActionType.REGISTER_FUNCTION, data: encodeRegisterFunction(client, guardDefinitions, fn.signature, `PARTICLECS_U2_${fn.name.toUpperCase()}`, [TxAction.SIGN_META_REQUEST_AND_APPROVE, TxAction.EXECUTE_META_REQUEST_AND_APPROVE]) },
      { actionType: GuardConfigActionType.ADD_TARGET_TO_WHITELIST, data: encodeAddTargetToWhitelist(client, guardDefinitions, fn.selector, adapter) },
    ]);
    const guardParams = guardConfigBatchExecutionParams(client, guardDefinitions, guardActions);
    const guardMeta = await ownerGuard.createMetaTxParams(agent.account, GUARD_CONTROLLER_FUNCTION_SELECTORS.GUARD_CONFIG_BATCH_META_SELECTOR, TxAction.SIGN_META_REQUEST_AND_APPROVE, 3600n, 0n, agent.owner);
    const guardUnsigned = await ownerGuard.generateUnsignedMetaTransactionForNew(agent.owner, agent.account, 0n, 8_000_000n,
      GUARD_CONTROLLER_OPERATION_TYPES.CONTROLLER_CONFIG_BATCH, GUARD_CONTROLLER_FUNCTION_SELECTORS.GUARD_CONFIG_BATCH_EXECUTE_SELECTOR, guardParams, guardMeta);
    const guardSigned = await new MetaTransactionSigner(client, wallet(agent.owner), agent.account, chain).signMetaTransactionWithWallet(guardUnsigned);
    const guardResult = await broadcasterGuard.guardConfigBatchRequestAndApprove(guardSigned as never, { from: broadcaster, gas: 10_000_000n });
    const guardReceipt = await client.waitForTransactionReceipt({ hash: guardResult.hash });
    const guardOutcomes = ownerGuard.readInnerOutcomes(guardReceipt, { address: agent.account });
    if (guardReceipt.status !== 'success' || !guardOutcomes.some((item) => item.statusName === 'COMPLETED') || guardOutcomes.some((item) => item.statusName === 'FAILED')) throw new Error(`Guard config failed: ${agent.agentId}`);
    txs.push(guardReceipt.transactionHash);

    const base = JSON.parse(readFileSync(resolve(evidenceDir, 'basic-account.json'), 'utf8')) as any;
    const broadcasterRole = base.account.roles.find((item: any) => item.role[0] === 'BROADCASTER_ROLE')?.role[1] as Hex | undefined;
    if (!broadcasterRole) throw new Error('Broadcaster role hash missing');
    const roleActions = [
      { actionType: RoleConfigActionType.CREATE_ROLE, data: encodeCreateRole(client, rbacDefinitions, 'AGENT_U2_MARKET_OPERATOR', 1n) },
      { actionType: RoleConfigActionType.ADD_WALLET, data: encodeAddWallet(client, rbacDefinitions, roleHash, agent.operator) },
      { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(client, rbacDefinitions, roleHash, { functionSelector: GUARD_CONTROLLER_FUNCTION_SELECTORS.REQUEST_AND_APPROVE_EXECUTION_SELECTOR, grantedActionsBitmap: 1 << TxAction.SIGN_META_REQUEST_AND_APPROVE }) },
      ...functions.flatMap((fn) => [
        { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(client, rbacDefinitions, roleHash, { functionSelector: fn.selector, grantedActionsBitmap: 1 << TxAction.SIGN_META_REQUEST_AND_APPROVE }) },
        { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(client, rbacDefinitions, broadcasterRole, { functionSelector: fn.selector, grantedActionsBitmap: 1 << TxAction.EXECUTE_META_REQUEST_AND_APPROVE }) },
      ]),
    ];
    const roleParams = roleConfigBatchExecutionParams(client, rbacDefinitions, roleActions);
    const roleMeta = await ownerGuard.createMetaTxParams(agent.account, RUNTIME_RBAC_FUNCTION_SELECTORS.ROLE_CONFIG_BATCH_META_SELECTOR, TxAction.SIGN_META_REQUEST_AND_APPROVE, 3600n, 0n, agent.owner);
    const roleUnsigned = await ownerGuard.generateUnsignedMetaTransactionForNew(agent.owner, agent.account, 0n, 8_000_000n,
      RUNTIME_RBAC_OPERATION_TYPES.ROLE_CONFIG_BATCH, RUNTIME_RBAC_FUNCTION_SELECTORS.ROLE_CONFIG_BATCH_EXECUTE_SELECTOR, roleParams, roleMeta);
    const roleSigned = await new MetaTransactionSigner(client, wallet(agent.owner), agent.account, chain).signMetaTransactionWithWallet(roleUnsigned);
    const roleResult = await new RuntimeRBAC(client, broadcasterWallet, agent.account, chain).roleConfigBatchRequestAndApprove(roleSigned as never, { from: broadcaster, gas: 10_000_000n });
    const roleReceipt = await client.waitForTransactionReceipt({ hash: roleResult.hash });
    const roleOutcomes = ownerGuard.readInnerOutcomes(roleReceipt, { address: agent.account });
    if (roleReceipt.status !== 'success' || !roleOutcomes.some((item) => item.statusName === 'COMPLETED') || roleOutcomes.some((item) => item.statusName === 'FAILED')) throw new Error(`RBAC config failed: ${agent.agentId}`);
    txs.push(roleReceipt.transactionHash);
  }
  const operators = await rbac.getAuthorizedWallets(roleHash);
  if (operators.length !== 1 || operators[0]!.toLowerCase() !== agent.operator.toLowerCase()) throw new Error(`Operator readback failed ${agent.agentId}`);
  const legacySchema = keccak256(stringToBytes('ResourceNotFound(bytes32)')).slice(0, 10);
  for (const selector of legacySelectors) {
    try {
      await rbac.getFunctionSchema(selector, agent.owner);
      throw new Error(`Legacy U2 selector ${selector} is registered. Use a fresh canonical Account instead of mutating live permissions.`);
    } catch (error) {
      if (!(error instanceof Error) || (!error.message.includes('ResourceNotFound') && !error.message.includes(legacySchema))) throw error;
    }
  }
  const targets = await Promise.all(functions.map((fn) => ownerGuard.getFunctionWhitelistTargets(fn.selector, agent.owner)));
  if (targets.some((row) => row.length !== 1 || row[0]!.toLowerCase() !== adapter.toLowerCase())) throw new Error(`Guard target scope mismatch ${agent.agentId}`);
  const ownable = new SecureOwnable(client, undefined, agent.account, chain, agent.owner);
  const ownerReadback = await ownable.owner();
  if (ownerReadback.toLowerCase() !== agent.owner.toLowerCase()) throw new Error(`Owner mismatch ${agent.agentId}`);
  return { roleHash, operatorReadback: operators, selectorTargetsReadback: targets, legacySelectorsUnregistered: legacySelectors,
    transactionHashes: txs, ownerReadback };
}

async function main() {
  if (await client.getChainId() !== chainId || manifest.requestedCount !== 6 || deployment.binding.chainId !== chainId) throw new Error('Expected six-agent manifest and local U2 chain');
  const readAnchor = () => client.readContract({ address: adapter, abi: adapterAbi, functionName: 'anchoredBinding',
    args: [deployment.attemptId] }) as Promise<Hex>;
  let bindingAnchorTransaction: Hex | null = null;
  if (BigInt(await readAnchor()) === 0n) {
    bindingAnchorTransaction = (await write(adapter, adapterAbi, 'anchorBinding', [deployment.binding])).transactionHash;
  }
  if ((await readAnchor()).toLowerCase() !== deployment.bindingDigest.toLowerCase()) throw new Error('Canonical attempt is missing its admitted binding anchor');
  const factory = new BasicFactory(client, undefined, seed.deployments.BasicFactory.address, chain, 16_777_216n);
  const configured: any[] = [];
  for (let i = 0; i < 6; i++) {
    const agent = manifest.agents[i];
    if (!agent || agent.chainId !== chainId || !(await factory.isClone(agent.account))) throw new Error(`Official Account check failed at Agent ${i + 1}`);
    const config = await configure(agent);
    const seatCustody = await client.readContract({ address: deployment.binding.router as Address, abi: routerAbi, functionName: 'seatAccount', args: [i] } as never) as Address;
    if (seatCustody.toLowerCase() !== String(deployment.seats[i]).toLowerCase()) throw new Error(`Unexpected U2 Seat ${i}`);
    let association = await client.readContract({ address: adapter, abi: adapterAbi, functionName: 'association', args: [deployment.attemptId, agent.account] } as never) as { seatAccount: Address; operator: Address; configured: boolean };
    let associationTx: Hex | null = null;
    if (!association.configured) {
      const receipt = await write(adapter, adapterAbi, 'associate', [deployment.attemptId, deployment.bindingDigest, i, agent.account, agent.operator]);
      associationTx = receipt.transactionHash;
      association = await client.readContract({ address: adapter, abi: adapterAbi, functionName: 'association', args: [deployment.attemptId, agent.account] } as never) as { seatAccount: Address; operator: Address; configured: boolean };
    }
    if (association.seatAccount.toLowerCase() !== seatCustody.toLowerCase() || association.operator.toLowerCase() !== agent.operator.toLowerCase() || association.configured !== true) throw new Error(`Association readback mismatch ${agent.agentId}`);
    const qualification = configurationOnlyU2Status();
    const u2Record = { ...qualification, attemptId: deployment.attemptId,
      bindingDigest: deployment.bindingDigest, seatIndex: i, u2KeylessSeatCustody: seatCustody, operator: agent.operator,
      owner: config.ownerReadback, factory: seed.deployments.BasicFactory.address, guardTargetSelectors: functions.map((fn) => fn.selector),
      guardTargetReadback: config.selectorTargetsReadback, legacySelectorsUnregistered: config.legacySelectorsUnregistered,
      operatorReadback: config.operatorReadback, configurationTransactions: config.transactionHashes,
      associationTransaction: associationTx, associationReadback: { account: agent.account, seatCustody, operator: association.operator, configured: association.configured },
      treasuryPermissions: 'NONE' };
    agent.u2Governance = u2Record;
    agent.marketPermissions = { status: u2Record.status, adapter, roleHash: config.roleHash, operatorReadback: config.operatorReadback, selectorTargetsReadback: config.selectorTargetsReadback };
    agent.permissionScopeStatus = qualification.status;
    agent.treasuryPermissions = 'NONE; competition backing remains in SettlementCustodian';
    configured.push({ agentId: agent.agentId, account: agent.account, ...u2Record });
  }
  const factoryAbi = JSON.parse(readFileSync(resolve(root, 'integrations/particlecs/node_modules/@bloxchain/contracts/artifacts/BasicFactory.json'), 'utf8')).abi as Abi;
  const basicAccountAbi = JSON.parse(readFileSync(resolve(root, 'integrations/particlecs/node_modules/@bloxchain/contracts/artifacts/BasicAccount.json'), 'utf8')).abi as Abi;
  const cloneLogs = await client.getLogs({ address: seed.deployments.BasicFactory.address as Address, fromBlock: 0n, toBlock: 'latest' });
  const creationByClone = new Map<string, Hex>();
  for (const log of cloneLogs) {
    try {
      const event = decodeEventLog({ abi: factoryAbi, data: log.data, topics: log.topics });
      if (event.eventName === 'BloxCloned') creationByClone.set(String((event.args as unknown as { clone: Address }).clone).toLowerCase(), log.transactionHash);
    } catch { /* unrelated Factory event */ }
  }
  for (const agent of manifest.agents) {
    const creation = creationByClone.get(agent.account.toLowerCase());
    if (!creation) throw new Error(`Official Factory lineage event is missing for ${agent.account}`);
    agent.creationTransaction = creation;
    const logs = await client.getLogs({ address: agent.account as Address, fromBlock: 0n, toBlock: 'latest' });
    const guardConfigTx = new Set<Hex>();
    const rbacConfigTx = new Set<Hex>();
    for (const log of logs) {
      try {
        const event = decodeEventLog({ abi: basicAccountAbi, data: log.data, topics: log.topics });
        if (event.eventName !== 'ComponentEvent') continue;
        const selector = String((event.args as unknown as { functionSelector: Hex }).functionSelector).toLowerCase();
        if (selector === GUARD_CONTROLLER_FUNCTION_SELECTORS.GUARD_CONFIG_BATCH_EXECUTE_SELECTOR.toLowerCase()) guardConfigTx.add(log.transactionHash);
        if (selector === RUNTIME_RBAC_FUNCTION_SELECTORS.ROLE_CONFIG_BATCH_EXECUTE_SELECTOR.toLowerCase()) rbacConfigTx.add(log.transactionHash);
      } catch { /* unrelated Account event */ }
    }
    const adapterLogs = await client.getLogs({ address: adapter, fromBlock: 0n, toBlock: 'latest' });
    let associationTx: Hex | undefined;
    for (const log of adapterLogs) {
      try {
        const event = decodeEventLog({ abi: adapterAbi, data: log.data, topics: log.topics });
        if (event.eventName === 'SeatAssociated'
          && String((event.args as unknown as { account: Address }).account).toLowerCase() === agent.account.toLowerCase()) {
          associationTx = log.transactionHash;
        }
      } catch { /* unrelated adapter event */ }
    }
    if (!associationTx) throw new Error(`SeatAssociated event missing for ${agent.account}`);
    agent.u2Governance.associationTransaction = associationTx;
    agent.u2Governance.configurationTransactions = [...new Set([...guardConfigTx, ...rbacConfigTx])];
    agent.u2Governance.configurationEvidenceByComponent = {
      guardControllerBatch: [...guardConfigTx], runtimeRbacBatch: [...rbacConfigTx],
    };
  }
  manifest.environment = 'LOCAL_ANVIL_ONLY; SIX_OFFICIAL_ACCOUNTS_ASSOCIATED_TO_DISTINCT_U2_SEATS; CONFIGURATION_ONLY';
  manifest.u2Governance = { attemptId: deployment.attemptId, bindingDigest: deployment.bindingDigest, adapter, bindingAnchorTransaction, configuredAccountCount: configured.length,
    uniqueAccountCount: new Set(configured.map((item) => item.account.toLowerCase())).size,
    uniqueOperatorCount: new Set(configured.map((item) => item.operator.toLowerCase())).size,
    uniqueSeatCount: new Set(configured.map((item) => item.u2KeylessSeatCustody.toLowerCase())).size,
    executionQualification: 'SEPARATE_VERIFIER_EVIDENCE_REQUIRED', treasuryPermission: 'NONE_FOR_AGENT_ACCOUNTS' };
  if (process.env.PARTICLECS_U2_UNASSOCIATED_PROBE === '1') {
    const probe = { account: seed.account.address as Address, owner: seed.account.owner as Address, operator: actors[2]!, broadcaster };
    if (!(await factory.isClone(probe.account))) throw new Error('Probe Account is not an official factory clone');
    const association = await client.readContract({ address: adapter, abi: adapterAbi, functionName: 'association',
      args: [deployment.attemptId, probe.account] }) as { configured: boolean };
    if (association.configured) throw new Error('Probe Account must remain unassociated');
    manifest.unassociatedAccountProbe = { ...probe, ...await configure(probe) };
  }
  writeFileSync(resolve(evidenceDir, 'agent-provisioning.json'), `${JSON.stringify(manifest, serialize, 2)}\n`);
  console.log(JSON.stringify(manifest.u2Governance, serialize, 2));
}
main().catch((error: unknown) => { console.error(error); process.exitCode = 1; });
