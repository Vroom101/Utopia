import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  BasicFactory, GuardController, MetaTransactionSigner, RuntimeRBAC, TxAction, GuardConfigActionType, RoleConfigActionType,
  GUARD_CONTROLLER_FUNCTION_SELECTORS, GUARD_CONTROLLER_OPERATION_TYPES, RUNTIME_RBAC_FUNCTION_SELECTORS,
  RUNTIME_RBAC_OPERATION_TYPES, encodeRegisterFunction, encodeAddTargetToWhitelist, guardConfigBatchExecutionParams,
  encodeCreateRole, encodeAddWallet, encodeAddFunctionToRole, roleConfigBatchExecutionParams,
} from '@bloxchain/sdk';
import type { Abi, Address, Chain, Hex } from 'viem';
import {
  createPublicClient, defineChain, encodeAbiParameters, encodeFunctionData, http, keccak256,
  stringToBytes, toBytes, toFunctionSelector,
} from 'viem';
import { formatAbiItem } from 'viem/utils';
import { canonicalEvidenceDirectory, authorizationTypedData, prepareAccountCall, type EngineAuthorization } from './canonical-authorization.js';
import { localActors, localWallet } from './local-actors.js';

type Artifact = { abi: Abi };
type Agent = { agentId: string; account: Address; owner: Address; operator: Address; seat: Address; chainId: number };
const root = resolve(fileURLToPath(new URL('..', import.meta.url)), '../..');
const evidenceDir = canonicalEvidenceDirectory(root, process.env.PARTICLECS_EVIDENCE_DIR);
const rpcUrl = process.env.PARTICLECS_RPC_URL ?? 'http://127.0.0.1:18562';
const chainId = 31337;
const chain: Chain = defineChain({ id: chainId, name: 'ParticleCS U2 local qualification', nativeCurrency: { name: 'Anvil Ether', symbol: 'ETH', decimals: 18 }, rpcUrls: { default: { http: [rpcUrl] } } });
const client = createPublicClient({ chain, transport: http(rpcUrl) });
const actors = await localActors(client, 30);
const admin = actors[0]!;
const broadcaster = actors[1]!;
const engine = actors[5]!;
const adminWallet = localWallet(admin, chain, rpcUrl);
const broadcasterWallet = localWallet(broadcaster, chain, rpcUrl);
const engineWallet = localWallet(engine, chain, rpcUrl);
const seed = JSON.parse(readFileSync(resolve(evidenceDir, 'basic-account.json'), 'utf8')) as { chainId: number; deployments: Record<string, { address: Address }> };
const agents = JSON.parse(readFileSync(resolve(evidenceDir, 'agent-provisioning.json'), 'utf8')) as { agents: Agent[] };
const deployment = JSON.parse(readFileSync(resolve(evidenceDir, 'u2-deployment.json'), 'utf8')) as {
  attemptId: Hex; bindingDigest: Hex; binding: Record<string, Address | Hex | number | string>;
  rawPool: { currency0: Address; currency1: Address; fee: number; tickSpacing: number; hooks: Address; poolId: Hex };
  partPool: { currency0: Address; currency1: Address; fee: number; tickSpacing: number; hooks: Address; poolId: Hex };
  seats: Address[];
};
const adapterAddress = deployment.binding.swapOperator as Address;
const auth = deployment.binding.authority as Address;
const artifact = (dir: string, file: string): Artifact => JSON.parse(readFileSync(resolve(root, 'contracts/particlecs/out-u2', dir, `${file}.json`), 'utf8')) as Artifact;
const adapterAbi = artifact('GovernedU2MarketAdapter.sol', 'GovernedU2MarketAdapter').abi;
const hookAbi = artifact('AgentCapitalMarketHook.sol', 'AgentCapitalMarketHook').abi;
const custodianAbi = artifact('SettlementCustodian.sol', 'SettlementCustodian').abi;
const routerAbi = artifact('AgentCapitalSwapRouter.sol', 'AgentCapitalSwapRouter').abi;
const tokenAbi = artifact('AttemptToken.sol', 'AttemptToken').abi;
const pmAbi = artifact('PoolManager.sol', 'PoolManager').abi;
const json = (_key: string, value: unknown) => typeof value === 'bigint' ? value.toString() : value;
const wallet = (address: Address) => localWallet(address, chain, rpcUrl);

async function write(address: Address, abi: Abi, functionName: string, args: readonly unknown[], signer = adminWallet) {
  const hash = await signer.writeContract({ address, abi, functionName, args } as never);
  const receipt = await client.waitForTransactionReceipt({ hash });
  if (receipt.status !== 'success') throw new Error(`${functionName} reverted: ${hash}`);
  return receipt;
}
const roleHash = keccak256(stringToBytes('AGENT_U2_MARKET_OPERATOR'));
const operationNames = ['buyRaw', 'sellRaw', 'buyPart', 'sellPart'] as const;
const ops = operationNames.map((name) => {
  const item = adapterAbi.find((entry) => entry.type === 'function' && entry.name === name);
  if (!item || item.type !== 'function') throw new Error(`Adapter ABI missing ${name}`);
  return { name, item, signature: formatAbiItem(item), selector: toFunctionSelector(item), operationType: keccak256(stringToBytes(`PARTICLECS_U2_${name.toUpperCase()}`)) };
});

async function configure(agent: Agent) {
  const ownerGuard = new GuardController(client, wallet(agent.owner), agent.account, chain);
  const operatorWallet = wallet(agent.operator);
  const operatorGuard = new GuardController(client, operatorWallet, agent.account, chain);
  const broadcasterGuard = new GuardController(client, broadcasterWallet, agent.account, chain);
  const rbac = new RuntimeRBAC(client, wallet(agent.owner), agent.account, chain);
  const guardDefinitions = seed.deployments.GuardControllerDefinitions!.address;
  const rbacDefinitions = seed.deployments.RuntimeRBACDefinitions!.address;
  let exists = false;
  try { await rbac.getRole(roleHash); exists = true; }
  catch (error) {
    if (!(error instanceof Error) || !error.message.includes('ResourceNotFound')) throw error;
  }
  if (!exists) {
    const guardActions = ops.flatMap((op) => [
      { actionType: GuardConfigActionType.REGISTER_FUNCTION, data: encodeRegisterFunction(client, guardDefinitions, op.signature, `PARTICLECS_U2_${op.name.toUpperCase()}`, [TxAction.SIGN_META_REQUEST_AND_APPROVE, TxAction.EXECUTE_META_REQUEST_AND_APPROVE]) },
      { actionType: GuardConfigActionType.ADD_TARGET_TO_WHITELIST, data: encodeAddTargetToWhitelist(client, guardDefinitions, op.selector, adapterAddress) },
    ]);
    const guardParams = guardConfigBatchExecutionParams(client, guardDefinitions, guardActions);
    const guardMeta = await ownerGuard.createMetaTxParams(agent.account, GUARD_CONTROLLER_FUNCTION_SELECTORS.GUARD_CONFIG_BATCH_META_SELECTOR, TxAction.SIGN_META_REQUEST_AND_APPROVE, 3600n, 0n, agent.owner);
    const guardUnsigned = await ownerGuard.generateUnsignedMetaTransactionForNew(agent.owner, agent.account, 0n, 8_000_000n, GUARD_CONTROLLER_OPERATION_TYPES.CONTROLLER_CONFIG_BATCH, GUARD_CONTROLLER_FUNCTION_SELECTORS.GUARD_CONFIG_BATCH_EXECUTE_SELECTOR, guardParams, guardMeta);
    const guardSigned = await new MetaTransactionSigner(client, wallet(agent.owner), agent.account, chain).signMetaTransactionWithWallet(guardUnsigned);
    const guardResult = await broadcasterGuard.guardConfigBatchRequestAndApprove(guardSigned as never, { from: broadcaster, gas: 10_000_000n });
    const guardReceipt = await client.waitForTransactionReceipt({ hash: guardResult.hash });
    const outcomes = ownerGuard.readInnerOutcomes(guardReceipt, { address: agent.account });
    if (guardReceipt.status !== 'success' || !outcomes.some((x) => x.statusName === 'COMPLETED') || outcomes.some((x) => x.statusName === 'FAILED')) throw new Error(`Guard config failed ${agent.agentId}: ${JSON.stringify(outcomes)}`);

    const basic = JSON.parse(readFileSync(resolve(evidenceDir, 'basic-account.json'), 'utf8')) as { account: { roles: Array<{ role: [string, Hex] }> } };
    const broadcasterRole = basic.account.roles.find((x) => x.role[0] === 'BROADCASTER_ROLE')?.role[1];
    if (!broadcasterRole) throw new Error('Official Broadcaster role missing');
    const roleActions = [
      { actionType: RoleConfigActionType.CREATE_ROLE, data: encodeCreateRole(client, rbacDefinitions, 'AGENT_U2_MARKET_OPERATOR', 1n) },
      { actionType: RoleConfigActionType.ADD_WALLET, data: encodeAddWallet(client, rbacDefinitions, roleHash, agent.operator) },
      { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(client, rbacDefinitions, roleHash, { functionSelector: GUARD_CONTROLLER_FUNCTION_SELECTORS.REQUEST_AND_APPROVE_EXECUTION_SELECTOR, grantedActionsBitmap: 1 << TxAction.SIGN_META_REQUEST_AND_APPROVE }) },
      ...ops.flatMap((op) => [
        { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(client, rbacDefinitions, roleHash, { functionSelector: op.selector, grantedActionsBitmap: 1 << TxAction.SIGN_META_REQUEST_AND_APPROVE }) },
        { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(client, rbacDefinitions, broadcasterRole, { functionSelector: op.selector, grantedActionsBitmap: 1 << TxAction.EXECUTE_META_REQUEST_AND_APPROVE }) },
      ]),
    ];
    const roleParams = roleConfigBatchExecutionParams(client, rbacDefinitions, roleActions);
    const roleMeta = await ownerGuard.createMetaTxParams(agent.account, RUNTIME_RBAC_FUNCTION_SELECTORS.ROLE_CONFIG_BATCH_META_SELECTOR, TxAction.SIGN_META_REQUEST_AND_APPROVE, 3600n, 0n, agent.owner);
    const roleUnsigned = await ownerGuard.generateUnsignedMetaTransactionForNew(agent.owner, agent.account, 0n, 8_000_000n, RUNTIME_RBAC_OPERATION_TYPES.ROLE_CONFIG_BATCH, RUNTIME_RBAC_FUNCTION_SELECTORS.ROLE_CONFIG_BATCH_EXECUTE_SELECTOR, roleParams, roleMeta);
    const roleSigned = await new MetaTransactionSigner(client, wallet(agent.owner), agent.account, chain).signMetaTransactionWithWallet(roleUnsigned);
    const roleResult = await new RuntimeRBAC(client, broadcasterWallet, agent.account, chain).roleConfigBatchRequestAndApprove(roleSigned as never, { from: broadcaster, gas: 10_000_000n });
    const roleReceipt = await client.waitForTransactionReceipt({ hash: roleResult.hash });
    const roleOutcomes = ownerGuard.readInnerOutcomes(roleReceipt, { address: agent.account });
    if (roleReceipt.status !== 'success' || !roleOutcomes.some((x) => x.statusName === 'COMPLETED') || roleOutcomes.some((x) => x.statusName === 'FAILED')) throw new Error(`RBAC config failed ${agent.agentId}: ${JSON.stringify(roleOutcomes)}`);
  }
  const operators = await rbac.getAuthorizedWallets(roleHash);
  if (!operators.some((x) => x.toLowerCase() === agent.operator.toLowerCase())) throw new Error(`${agent.agentId} operator missing from role readback`);
  const targets = await Promise.all(ops.map((op) => ownerGuard.getFunctionWhitelistTargets(op.selector, agent.owner)));
  if (targets.some((list) => list.length !== 1 || list[0]!.toLowerCase() !== adapterAddress.toLowerCase())) throw new Error(`${agent.agentId} adapter target scope is not exact`);
  return { operators, targets };
}

function poolId(key: { currency0: Address; currency1: Address; fee: number; tickSpacing: number; hooks: Address }): Hex {
  return keccak256(encodeAbiParameters([{ type: 'tuple', components: [
    { name: 'currency0', type: 'address' }, { name: 'currency1', type: 'address' },
    { name: 'fee', type: 'uint24' }, { name: 'tickSpacing', type: 'int24' }, { name: 'hooks', type: 'address' },
  ] }], [key]));
}
const asBig = (value: unknown) => BigInt(String(value));

async function execute(agent: Agent, seat: number, directionName: typeof operationNames[number], amountIn: bigint, intentIndex: number) {
  const opSpec = ops.find((op) => op.name === directionName)!;
  const hook = deployment.binding.hook as Address;
  const custodian = deployment.binding.vault as Address;
  const manager = deployment.binding.poolManager as Address;
  const isRaw = directionName.toLowerCase().includes('raw');
  const key = isRaw ? deployment.rawPool : deployment.partPool;
  const gc = deployment.binding.gc as Address;
  const resource = (isRaw ? deployment.binding.raw : deployment.binding.part) as Address;
  const buy = directionName.startsWith('buy');
  const zeroForOne = (gc.toLowerCase() === key.currency0.toLowerCase()) === buy;
  const prev = await client.readContract({ address: hook, abi: hookAbi, functionName: 'reserves', args: [poolId(key)] } as never) as readonly unknown[];
  const prevQty = asBig(prev[0]); const prevMgc = asBig(prev[1]);
  const reserveIn = buy ? prevMgc : prevQty;
  const reserveOut = buy ? prevQty : prevMgc;
  const out = ((amountIn * 997n) * reserveOut) / (reserveIn * 1000n + amountIn * 997n);
  if (out <= 0n) throw new Error(`${directionName} test amount rounds to zero output`);
  const minOut = out;
  const amountSpecified = -amountIn;
  const last = await client.readContract({ address: custodian, abi: custodianAbi, functionName: 'lastOrdinal' } as never) as bigint;
  const ordinal = last + 1n;
  const inclusiveBoundary = ordinal === 1n;
  const deadline = await client.getBlockNumber({ cacheTime: 0 }) + (inclusiveBoundary ? 1n : 100n);
  const keyArg = { currency0: key.currency0, currency1: key.currency1, fee: key.fee, tickSpacing: key.tickSpacing, hooks: key.hooks };
  const seatAccount = deployment.seats[seat]!;
  const logical = keccak256(encodeAbiParameters([
    { type: 'bytes32' }, { type: 'uint256' }, { type: 'address' }, { type: 'bytes32' }, { type: 'bytes32' },
    { type: 'uint32' }, { type: 'uint8' }, { type: 'uint32' }, { type: 'uint8' },
  ], [keccak256(toBytes('AgentCapitalLogicalOperationV1(uint256 chainId,address hook,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,uint8 seat,uint32 intentIndex,uint8 opType)')),
    BigInt(chainId), hook, deployment.binding.matchDomain as Hex, deployment.binding.scenarioId as Hex, 1, seat, intentIndex, 1]));
  const pool = poolId(key);
  const payload = keccak256(encodeAbiParameters([
    { type: 'bytes32' }, { type: 'bytes32' }, { type: 'bytes32' }, { type: 'bool' }, { type: 'int256' },
    { type: 'uint256' }, { type: 'address' }, { type: 'address' },
  ], [keccak256(toBytes('AgentCapitalSwapPayloadV1(bytes32 logicalKey,bytes32 poolId,bool zeroForOne,int256 amountSpecified,uint256 minOut,address payer,address recipient)')),
    logical, pool, zeroForOne, amountSpecified, minOut, seatAccount, seatAccount]));
  const operation = {
    swap: { key: keyArg, turn: 1, seat, intentIndex, logicalKey: logical, payloadCommitment: payload, zeroForOne, amountSpecified, minOut },
    expectedPrevQty: prevQty, expectedPrevMgc: prevMgc, expectedAmountIn: amountIn,
    expectedAmountOut: out, deadlineBlock: deadline, ordinal,
  };
  const signerEpoch = await client.readContract({ address: adapterAddress, abi: adapterAbi, functionName: 'currentEpoch' }) as bigint;
  const authorization: EngineAuthorization = { attemptId: deployment.attemptId, bindingDigest: deployment.bindingDigest,
    governedAccount: agent.account, seat, signerEpoch, op: operation };
  const signature = await engineWallet.signTypedData({ account: engine, ...authorizationTypedData(chainId, adapterAddress, authorization) });
  const guard = new GuardController(client, wallet(agent.operator), agent.account, chain);
  const prepared = await prepareAccountCall({ chainId, adapter: adapterAddress, abi: adapterAbi, direction: directionName,
    authorization, engineSignature: signature, operator: agent.operator, guard, innerGas: 8_000_000n,
    metaSigner: new MetaTransactionSigner(client, wallet(agent.operator), agent.account, chain) });
  const contractDigest = await client.readContract({ address: adapterAddress, abi: adapterAbi, functionName: 'engineAuthorizationDigest',
    args: [deployment.attemptId, deployment.bindingDigest, signerEpoch, operation, agent.account] });
  if (contractDigest !== prepared.authorizationDigest) throw new Error('Solidity / TypeScript authorization mismatch');
  const result = await new GuardController(client, broadcasterWallet, agent.account, chain).requestAndApproveExecution(prepared.signedAccountMeta as never,
    { from: broadcaster, gas: 10_000_000n });
  const receipt = await client.waitForTransactionReceipt({ hash: result.hash });
  if (inclusiveBoundary && receipt.blockNumber !== deadline) throw new Error('Inclusive deadline test missed its target block');
  const outcomes = new GuardController(client, wallet(agent.owner), agent.account, chain).readInnerOutcomes(receipt, { address: agent.account });
  if (receipt.status !== 'success' || !outcomes.some((item) => item.statusName === 'COMPLETED') || outcomes.some((item) => item.statusName === 'FAILED')) {
    throw new Error(`${agent.agentId}.${directionName} failed: ${JSON.stringify(outcomes)}`);
  }
  const settled = receipt.logs.some((log) => log.address.toLowerCase() === custodian.toLowerCase());
  const hooked = receipt.logs.some((log) => log.address.toLowerCase() === hook.toLowerCase());
  if (!settled || !hooked) throw new Error(`${directionName} receipt lacks same-transaction U2 custodian/hook logs`);
  const block = await client.getBlock({ blockNumber: receipt.blockNumber });
  const updated = await client.readContract({ address: hook, abi: hookAbi, functionName: 'reserves', args: [pool] } as never) as readonly unknown[];
  const newQty = asBig(updated[0]); const newMgc = asBig(updated[1]);
  const expectedQty = buy ? prevQty - out : prevQty + amountIn;
  const expectedMgc = buy ? prevMgc + amountIn : prevMgc - out;
  if (newQty !== expectedQty || newMgc !== expectedMgc) throw new Error(`${directionName} reserve transition mismatch`);
  return { direction: directionName, account: agent.account, operator: agent.operator, broadcaster,
    seat, seatCustodyAddress: seatAccount, attemptId: deployment.attemptId, bindingDigest: deployment.bindingDigest,
    logicalKey: logical, payloadCommitment: payload, ordinal: ordinal.toString(), amountIn: amountIn.toString(), amountOut: out.toString(),
    reservesBefore: { qty: prevQty.toString(), mgc: prevMgc.toString() }, reservesAfter: { qty: newQty.toString(), mgc: newMgc.toString() },
    transactionHash: receipt.transactionHash, blockNumber: receipt.blockNumber.toString(), blockHash: block.hash,
    signerEpoch, deadlineBlock: deadline, authorizationDigest: prepared.authorizationDigest, engineSignature: prepared.engineSignature,
    accountMetaDigest: prepared.accountMetaDigest, accountSignerNonce: prepared.accountSignerNonce,
    accountSelector: opSpec.selector, target: adapterAddress, u2EventsInSameReceipt: true, accountOutcomes: outcomes };
}

async function main() {
  if (await client.getChainId() !== chainId || seed.chainId !== chainId) throw new Error('Local chain mismatch');
  if (agents.agents.length < 2 || deployment.binding.chainId !== chainId || String(deployment.binding.swapOperator).toLowerCase() !== adapterAddress.toLowerCase()) throw new Error('U2 deployment/admission mismatch');
  const factory = new BasicFactory(client, undefined, seed.deployments.BasicFactory!.address, chain, 16_777_216n);
  const allAgents = process.env.PARTICLECS_U2_ALL_AGENTS === '1';
  if (allAgents && agents.agents.length !== 6) throw new Error('Expected six provisioned Accounts');
  const setup = [];
  for (let i = 0; i < (allAgents ? 6 : 2); i++) {
    const agent = agents.agents[i]!;
    if (!(await factory.isClone(agent.account))) throw new Error(`${agent.agentId} is not an official BasicFactory clone`);
    const config = await configure(agent);
    const readAssociation = () => client.readContract({ address: adapterAddress, abi: adapterAbi, functionName: 'association',
      args: [deployment.attemptId, agent.account] }) as Promise<{ configured: boolean; seatAccount: Address; operator: Address }>;
    let readback = await readAssociation();
    const reusedAssociation = readback.configured;
    let associationTransaction: Hex | null = null;
    if (!reusedAssociation) {
      const associated = await write(adapterAddress, adapterAbi, 'associate', [deployment.attemptId, deployment.bindingDigest, i, agent.account, agent.operator]);
      associationTransaction = associated.transactionHash;
      readback = await readAssociation();
    }
    const seatOwner = await client.readContract({ address: adapterAddress, abi: adapterAbi, functionName: 'accountForSeat',
      args: [deployment.attemptId, i] }) as Address;
    if (!readback.configured || readback.seatAccount.toLowerCase() !== deployment.seats[i]?.toLowerCase()
      || readback.operator.toLowerCase() !== agent.operator.toLowerCase() || seatOwner.toLowerCase() !== agent.account.toLowerCase()) {
      throw new Error(`U2 association does not match the expected Account, operator and Seat for ${agent.agentId}`);
    }
    setup.push({ agentId: agent.agentId, account: agent.account, operator: agent.operator, provisionSeatIdentity: agent.seat,
      seatIndex: i, keylessU2Seat: deployment.seats[i], factory: seed.deployments.BasicFactory!.address,
      associationTransaction, reusedAssociation, associationReadback: readback, configuredTargets: config.targets,
      operatorRoleReadback: config.operators });
  }
  const beforeCustody = await Promise.all([deployment.binding.gc, deployment.binding.raw, deployment.binding.part].map(async (address) => ({
    address: address as Address,
    custodian: await client.readContract({ address: address as Address, abi: tokenAbi, functionName: 'balanceOf', args: [deployment.binding.vault] } as never) as bigint,
    poolManager: await client.readContract({ address: address as Address, abi: tokenAbi, functionName: 'balanceOf', args: [deployment.binding.poolManager] } as never) as bigint,
  })));
  const results = [];
  const seats = allAgents ? [0, 1, 2, 3, 4, 5] : [0];
  for (const seat of seats) {
    const agent = agents.agents[seat]!;
    results.push(await execute(agent, seat, 'buyRaw', 100_000n, 0));
    results.push(await execute(agent, seat, 'sellRaw', 10n, 1));
    results.push(await execute(agent, seat, 'buyPart', 100_000n, 2));
    results.push(await execute(agent, seat, 'sellPart', 5n, 3));
  }
  const lastOrdinal = await client.readContract({ address: deployment.binding.vault as Address, abi: custodianAbi, functionName: 'lastOrdinal' } as never) as bigint;
  if (lastOrdinal !== BigInt(results.length)) throw new Error(`Expected shared U2 ordinal ${results.length}, got ${lastOrdinal}`);
  const afterCustody = await Promise.all([deployment.binding.gc, deployment.binding.raw, deployment.binding.part].map(async (address) => ({
    address: address as Address,
    custodian: await client.readContract({ address: address as Address, abi: tokenAbi, functionName: 'balanceOf', args: [deployment.binding.vault] } as never) as bigint,
    poolManager: await client.readContract({ address: address as Address, abi: tokenAbi, functionName: 'balanceOf', args: [deployment.binding.poolManager] } as never) as bigint,
  })));
  for (let i = 0; i < beforeCustody.length; i++) {
    const before = beforeCustody[i]!; const after = afterCustody[i]!;
    const totalBefore = before.custodian + before.poolManager; const totalAfter = after.custodian + after.poolManager;
    if (totalBefore !== totalAfter) throw new Error(`Custody conservation failed for ${before.address}`);
  }
  mkdirSync(evidenceDir, { recursive: true });
  const output = { evidenceVersion: 'utopia-governance-evidence/v1', environment: 'LOCAL_ANVIL_ONLY; CANONICAL_EIP712; ABI_PENDING; NOT_COMPLETE_MATCH_INTEGRATION', chainId,
    deployment: { authority: auth, adapter: adapterAddress, ...deployment }, setup, results,
    qualificationScope: allAgents ? 'SIX_ACCOUNTS' : 'FIRST_ACCOUNT',
    sharedOrdinalAfter: lastOrdinal.toString(), protectedCustodyBefore: beforeCustody, protectedCustodyAfter: afterCustody,
    engineAuthorization: { mechanism: 'EngineSwapAuthorizationV1 EIP-712', signer: engine, initialEpoch: '1', abiStatus: 'ABI_PENDING' },
    status: `GOVERNED_UNISWAP_LOCAL_PARTIAL; ${results.length} positive operations executed through official BasicAccounts and actual U2` };
  writeFileSync(resolve(evidenceDir, 'governed-u2-local.json'), `${JSON.stringify(output, json, 2)}\n`);
  console.log(JSON.stringify(output, json, 2));
}
main().catch((error: unknown) => { console.error(error); process.exitCode = 1; });
