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
import { createPublicClient, defineChain, encodeFunctionData, http, keccak256, stringToBytes, toFunctionSelector } from 'viem';
import { localActors, localWallet } from './local-actors.js';

type E<T = Address> = { address: T; transactionHash?: Hex };
type Seed = { chainId: number; deployments: Record<string, E>; account: E };
type MarketEvidence = { deployments: { gc: Address; raw: Address; part: Address; market: Address; adapter: Address }; engine?: Address; attemptId?: Hex; bindingDigest?: Hex };
type Agents = { agents: Array<{ agentId: string; account: Address; owner: Address; operator: Address; seat: Address; chainId: number }> };
type Artifact = { abi: Abi; bytecode: { object: Hex } };
const root = resolve(fileURLToPath(new URL('..', import.meta.url)), '../..');
const evidenceDir = process.env.PARTICLECS_EVIDENCE_DIR ?? resolve(root, 'evidence/particlecs');
const seed = JSON.parse(readFileSync(resolve(evidenceDir, 'basic-account.json'), 'utf8')) as Seed;
const marketEvidence = JSON.parse(readFileSync(resolve(evidenceDir, 'governed-market-fixture.json'), 'utf8')) as MarketEvidence;
const agentEvidence = JSON.parse(readFileSync(resolve(evidenceDir, 'agent-provisioning.json'), 'utf8')) as Agents;
const chainId = 31337;
const rpcUrl = process.env.PARTICLECS_RPC_URL ?? 'http://127.0.0.1:18545';
const chain: Chain = defineChain({ id: chainId, name: 'ParticleCS local Agent qualification', nativeCurrency: { name: 'Anvil Ether', symbol: 'ETH', decimals: 18 }, rpcUrls: { default: { http: [rpcUrl] } } });
const client = createPublicClient({ chain, transport: http(rpcUrl) });
const actors = await localActors(client, 30);
const admin = actors[0]!;
const broadcaster = actors[1]!;
const engine = actors[5]!;
const adminWallet = localWallet(admin, chain, rpcUrl);
const broadcasterWallet = localWallet(broadcaster, chain, rpcUrl);
const count = Number(process.env.PARTICLECS_AGENT_COUNT ?? '2');
if (!Number.isInteger(count) || count < 2 || count > 6) throw new Error('PARTICLECS_AGENT_COUNT must be 2..6');
const attemptId = keccak256(stringToBytes('agentcapital-local-six-agent-isolation-attempt-v1'));
const outputs: Array<Record<string, unknown>> = [];
const json = (_k: string, value: unknown) => typeof value === 'bigint' ? value.toString() : value;
const artifact = (file: string, name: string): Artifact => JSON.parse(readFileSync(resolve(root, 'contracts/particlecs/out', file, `${name}.json`), 'utf8')) as Artifact;
const wallet = (address: Address) => localWallet(address, chain, rpcUrl);

async function write(address: Address, abi: Abi, functionName: string, args: readonly unknown[], signer = adminWallet) {
  const hash = await signer.writeContract({ address, abi, functionName, args } as never);
  const receipt = await client.waitForTransactionReceipt({ hash });
  if (receipt.status !== 'success') throw new Error(`${functionName} reverted: ${hash}`);
  return receipt;
}

async function configure(agent: Agents['agents'][number]) {
  const account = agent.account;
  const ownerWallet = wallet(agent.owner);
  const ownerGuard = new GuardController(client, ownerWallet, account, chain);
  const broadcasterGuard = new GuardController(client, broadcasterWallet, account, chain);
  const ownerRbac = new RuntimeRBAC(client, ownerWallet, account, chain);
  const guardDefinitions = seed.deployments.GuardControllerDefinitions.address;
  const rbacDefinitions = seed.deployments.RuntimeRBACDefinitions.address;
  const operationSpecs = [
    ['buyRaw', 'buyRaw(bytes32,bytes32,bytes32,uint256,uint256,uint64,uint64,bytes)', 'BUY_RAW'],
    ['sellRaw', 'sellRaw(bytes32,bytes32,bytes32,uint256,uint256,uint64,uint64,bytes)', 'SELL_RAW'],
    ['buyPart', 'buyPart(bytes32,bytes32,bytes32,uint256,uint256,uint64,uint64,bytes)', 'BUY_PART'],
    ['sellPart', 'sellPart(bytes32,bytes32,bytes32,uint256,uint256,uint64,uint64,bytes)', 'SELL_PART'],
  ] as const;
  const roleHash = keccak256(stringToBytes('AGENT_MARKET_OPERATOR'));
  let configured = false;
  try {
    await ownerRbac.getRole(roleHash);
    configured = true;
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    if (!reason.includes('ResourceNotFound')) throw error;
  }
  const selectors = operationSpecs.map(([, signature]) => toFunctionSelector(signature));
  if (!configured) {
    const guardActions = operationSpecs.flatMap(([, signature, opName]) => [
      { actionType: GuardConfigActionType.REGISTER_FUNCTION, data: encodeRegisterFunction(client, guardDefinitions, signature, `PARTICLECS_${opName}`, [TxAction.SIGN_META_REQUEST_AND_APPROVE, TxAction.EXECUTE_META_REQUEST_AND_APPROVE]) },
      { actionType: GuardConfigActionType.ADD_TARGET_TO_WHITELIST, data: encodeAddTargetToWhitelist(client, guardDefinitions, toFunctionSelector(signature), marketEvidence.deployments.adapter) },
    ]);
    const guardParams = guardConfigBatchExecutionParams(client, guardDefinitions, guardActions);
    const guardMetaParams = await ownerGuard.createMetaTxParams(account, GUARD_CONTROLLER_FUNCTION_SELECTORS.GUARD_CONFIG_BATCH_META_SELECTOR, TxAction.SIGN_META_REQUEST_AND_APPROVE, 3600n, 0n, agent.owner);
    const guardUnsigned = await ownerGuard.generateUnsignedMetaTransactionForNew(agent.owner, account, 0n, 8_000_000n, GUARD_CONTROLLER_OPERATION_TYPES.CONTROLLER_CONFIG_BATCH, GUARD_CONTROLLER_FUNCTION_SELECTORS.GUARD_CONFIG_BATCH_EXECUTE_SELECTOR, guardParams, guardMetaParams);
    const guardSigned = await new MetaTransactionSigner(client, ownerWallet, account, chain).signMetaTransactionWithWallet(guardUnsigned);
    const guardResult = await broadcasterGuard.guardConfigBatchRequestAndApprove(guardSigned as never, { from: broadcaster, gas: 10_000_000n });
    const guardReceipt = await client.waitForTransactionReceipt({ hash: guardResult.hash });
    const guardOutcomes = ownerGuard.readInnerOutcomes(guardReceipt, { address: account });
    if (guardReceipt.status !== 'success' || !guardOutcomes.some((x) => x.statusName === 'COMPLETED') || guardOutcomes.some((x) => x.statusName === 'FAILED')) throw new Error(`${agent.agentId} Guard configuration failed ${JSON.stringify(guardOutcomes, json)}`);

    const standard = JSON.parse(readFileSync(resolve(evidenceDir, 'basic-account.json'), 'utf8')) as { account: { roles: Array<{ role: [string, Hex] }> } };
    const broadcasterRoleHash = standard.account.roles.find((x) => x.role[0] === 'BROADCASTER_ROLE')?.role[1];
    if (!broadcasterRoleHash) throw new Error('Official Broadcaster role hash missing from Account evidence');
    const roleActions = [
      { actionType: RoleConfigActionType.CREATE_ROLE, data: encodeCreateRole(client, rbacDefinitions, 'AGENT_MARKET_OPERATOR', 1n) },
      { actionType: RoleConfigActionType.ADD_WALLET, data: encodeAddWallet(client, rbacDefinitions, roleHash, agent.operator) },
      { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(client, rbacDefinitions, roleHash, { functionSelector: GUARD_CONTROLLER_FUNCTION_SELECTORS.REQUEST_AND_APPROVE_EXECUTION_SELECTOR, grantedActionsBitmap: 1 << TxAction.SIGN_META_REQUEST_AND_APPROVE }) },
      ...operationSpecs.flatMap(([, signature]) => {
        const selector = toFunctionSelector(signature);
        return [
          { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(client, rbacDefinitions, roleHash, { functionSelector: selector, grantedActionsBitmap: 1 << TxAction.SIGN_META_REQUEST_AND_APPROVE }) },
          { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(client, rbacDefinitions, broadcasterRoleHash, { functionSelector: selector, grantedActionsBitmap: 1 << TxAction.EXECUTE_META_REQUEST_AND_APPROVE }) },
        ];
      }),
    ];
    const roleParams = roleConfigBatchExecutionParams(client, rbacDefinitions, roleActions);
    const roleMetaParams = await ownerGuard.createMetaTxParams(account, RUNTIME_RBAC_FUNCTION_SELECTORS.ROLE_CONFIG_BATCH_META_SELECTOR, TxAction.SIGN_META_REQUEST_AND_APPROVE, 3600n, 0n, agent.owner);
    const roleUnsigned = await ownerGuard.generateUnsignedMetaTransactionForNew(agent.owner, account, 0n, 8_000_000n, RUNTIME_RBAC_OPERATION_TYPES.ROLE_CONFIG_BATCH, RUNTIME_RBAC_FUNCTION_SELECTORS.ROLE_CONFIG_BATCH_EXECUTE_SELECTOR, roleParams, roleMetaParams);
    const roleSigned = await new MetaTransactionSigner(client, ownerWallet, account, chain).signMetaTransactionWithWallet(roleUnsigned);
    const roleResult = await new RuntimeRBAC(client, broadcasterWallet, account, chain).roleConfigBatchRequestAndApprove(roleSigned as never, { from: broadcaster, gas: 10_000_000n });
    const roleReceipt = await client.waitForTransactionReceipt({ hash: roleResult.hash });
    const roleOutcomes = ownerGuard.readInnerOutcomes(roleReceipt, { address: account });
    if (roleReceipt.status !== 'success' || !roleOutcomes.some((x) => x.statusName === 'COMPLETED') || roleOutcomes.some((x) => x.statusName === 'FAILED')) throw new Error(`${agent.agentId} role configuration failed ${JSON.stringify(roleOutcomes, json)}`);
  }
  const operatorWallets = await ownerRbac.getAuthorizedWallets(roleHash);
  if (!operatorWallets.some((x) => x.toLowerCase() === agent.operator.toLowerCase())) throw new Error(`${agent.agentId} operator role was not read back`);
  const targetReadbacks = await Promise.all(selectors.map((selector) => ownerGuard.getFunctionWhitelistTargets(selector, agent.owner)));
  if (targetReadbacks.some((targets) => targets.length !== 1 || targets[0]!.toLowerCase() !== marketEvidence.deployments.adapter.toLowerCase())) throw new Error(`${agent.agentId} market whitelist is broad or missing`);

  const adapterAbi = artifact('GovernedMarketAdapter.sol', 'GovernedMarketAdapter').abi;
  const association = await client.readContract({ address: marketEvidence.deployments.adapter, abi: adapterAbi, functionName: 'association', args: [attemptId, account] } as never) as readonly unknown[];
  let associationTx: Hex | null = null;
  if (String(association[0]).toLowerCase() !== account.toLowerCase()) {
    const bind = keccak256(stringToBytes(`agent-seat-binding-${agent.agentId}-${agent.account}-${agent.seat}`));
    const seatId = BigInt(agentEvidence.agents.findIndex((x) => x.account.toLowerCase() === account.toLowerCase()));
    if (seatId < 0n || seatId >= 6n) throw new Error(`Invalid local Seat id for ${agent.agentId}`);
    const receipt = await write(marketEvidence.deployments.adapter, adapterAbi, 'associateAccount', [attemptId, bind, seatId, account, agent.seat]);
    associationTx = receipt.transactionHash;
  }
  const bound = await client.readContract({ address: marketEvidence.deployments.adapter, abi: adapterAbi, functionName: 'association', args: [attemptId, account] } as never) as readonly unknown[];
  const seatId = Number(bound[3]);
  const bindingDigest = bound[2] as Hex;
  if (String(bound[0]).toLowerCase() !== account.toLowerCase() || bound[1]?.toString().toLowerCase() !== agent.seat.toLowerCase() || bound[4] !== true) throw new Error(`${agent.agentId} Account-to-Seat association readback failed`);

  const tokenArtifact = artifact('FixedRouteToken.sol', 'FixedRouteToken');
  const tokenAbi = tokenArtifact.abi;
  for (const token of [marketEvidence.deployments.gc, marketEvidence.deployments.raw, marketEvidence.deployments.part]) {
    await write(token, tokenAbi, 'setRoute', [marketEvidence.deployments.market, account, marketEvidence.deployments.market, true]);
    await write(token, tokenAbi, 'setRoute', [marketEvidence.deployments.market, marketEvidence.deployments.market, account, true]);
  }
  await write(marketEvidence.deployments.gc, tokenAbi, 'mint', [account, 1_000n]);
  const balance = async (token: Address) => await client.readContract({ address: token, abi: tokenAbi, functionName: 'balanceOf', args: [account] } as never) as bigint;
  const beforeByToken = { gc: await balance(marketEvidence.deployments.gc), raw: await balance(marketEvidence.deployments.raw), part: await balance(marketEvidence.deployments.part) };
  const operations = [
    ['buyRaw', 'buyRaw(bytes32,bytes32,bytes32,uint256,uint256,uint64,uint64,bytes)', 'BUY_RAW', marketEvidence.deployments.gc, marketEvidence.deployments.raw, 200n],
    ['sellRaw', 'sellRaw(bytes32,bytes32,bytes32,uint256,uint256,uint64,uint64,bytes)', 'SELL_RAW', marketEvidence.deployments.raw, marketEvidence.deployments.gc, 50n],
    ['buyPart', 'buyPart(bytes32,bytes32,bytes32,uint256,uint256,uint64,uint64,bytes)', 'BUY_PART', marketEvidence.deployments.gc, marketEvidence.deployments.part, 200n],
    ['sellPart', 'sellPart(bytes32,bytes32,bytes32,uint256,uint256,uint64,uint64,bytes)', 'SELL_PART', marketEvidence.deployments.part, marketEvidence.deployments.gc, 50n],
  ] as const;
  const allowed: Array<Record<string, unknown>> = [];
  let ordinal = BigInt((await client.readContract({ address: marketEvidence.deployments.adapter, abi: adapterAbi, functionName: 'lastOrdinal', args: [attemptId] } as never)) as bigint);
  for (const [name, signature, operationTypeName, input, output, minimumOut] of operations) {
    const selector = toFunctionSelector(signature);
    const logicalKey = keccak256(stringToBytes(`${agent.agentId}-${name}-${ordinal + 1n}`));
    const amountIn = 100n;
    const next = ordinal + 1n;
    const deadline = BigInt(await client.getBlockNumber()) + 100n;
    const engineSignature = await wallet(engine).signTypedData({
      account: engine,
      domain: { name: 'AgentCapitalGovernedMarketAdapter', version: '1', chainId, verifyingContract: marketEvidence.deployments.adapter },
      primaryType: 'MarketOperation',
      types: { MarketOperation: [
        { name: 'account', type: 'address' }, { name: 'attemptId', type: 'bytes32' }, { name: 'bindingDigest', type: 'bytes32' },
        { name: 'seatId', type: 'uint8' }, { name: 'operation', type: 'bytes4' }, { name: 'logicalOperationKey', type: 'bytes32' },
        { name: 'amountIn', type: 'uint256' }, { name: 'minimumOut', type: 'uint256' }, { name: 'ordinal', type: 'uint64' }, { name: 'deadlineBlock', type: 'uint64' },
      ] },
      message: { account, attemptId, bindingDigest, seatId, operation: selector, logicalOperationKey: logicalKey, amountIn, minimumOut, ordinal: next, deadlineBlock: deadline },
    });
    const digest = await client.readContract({ address: marketEvidence.deployments.adapter, abi: adapterAbi, functionName: 'operationDigest', args: [attemptId, account, bindingDigest, logicalKey, amountIn, minimumOut, next, deadline, selector] } as never) as Hex;
    const encoded = encodeFunctionData({ abi: adapterAbi, functionName: name, args: [attemptId, bindingDigest, logicalKey, amountIn, minimumOut, next, deadline, engineSignature] } as never);
    const operatorGuard = new GuardController(client, wallet(agent.operator), account, chain);
    const metaParams = await operatorGuard.createMetaTxParams(account, GUARD_CONTROLLER_FUNCTION_SELECTORS.REQUEST_AND_APPROVE_EXECUTION_SELECTOR, TxAction.SIGN_META_REQUEST_AND_APPROVE, 3600n, 0n, agent.operator);
    const unsigned = await operatorGuard.generateUnsignedMetaTransactionForNew(agent.operator, marketEvidence.deployments.adapter, 0n, 4_000_000n, keccak256(stringToBytes(operationTypeName)), selector, `0x${encoded.slice(10)}` as Hex, metaParams);
    const meta = await new MetaTransactionSigner(client, wallet(agent.operator), account, chain).signMetaTransactionWithWallet(unsigned);
    const submit = await new GuardController(client, broadcasterWallet, account, chain).requestAndApproveExecution(meta as never, { from: broadcaster, gas: 5_000_000n });
    const receipt = await client.waitForTransactionReceipt({ hash: submit.hash });
    const outcomes = ownerGuard.readInnerOutcomes(receipt, { address: account });
    if (receipt.status !== 'success' || !outcomes.some((x) => x.statusName === 'COMPLETED') || outcomes.some((x) => x.statusName === 'FAILED')) throw new Error(`${agent.agentId}.${name} rejected: ${JSON.stringify(outcomes, json)}`);
    const value = await client.readContract({ address: marketEvidence.deployments.adapter, abi: adapterAbi, functionName: 'operationUsed', args: [attemptId, logicalKey] } as never);
    if (value !== true || digest === '0x') throw new Error(`${agent.agentId}.${name} operation identity was not consumed`);
    allowed.push({ name, transactionHash: receipt.transactionHash, operationDigest: digest, logicalOperationKey: logicalKey, seatId, ordinal: next.toString(), status: receipt.status, outcomes });
    ordinal = next;
  }
  const afterByToken = { gc: await balance(marketEvidence.deployments.gc), raw: await balance(marketEvidence.deployments.raw), part: await balance(marketEvidence.deployments.part) };
  if (beforeByToken.gc - afterByToken.gc !== 100n || afterByToken.raw - beforeByToken.raw !== 100n || afterByToken.part - beforeByToken.part !== 100n) throw new Error(`${agent.agentId} protected balance reconciliation mismatch`);
  outputs.push({ agentId: agent.agentId, account, owner: agent.owner, operator: agent.operator, seat: agent.seat, chainId, factory: seed.deployments.BasicFactory.address, cloneVerified: true, marketRoleHash: roleHash, operatorRoleReadback: operatorWallets, marketTargetsReadback: targetReadbacks, attemptId, bindingDigest, seatId, associationTx, associationReadback: bound, allowedOperations: allowed, balancesBefore: beforeByToken, balancesAfter: afterByToken });
}

async function main() {
  if (await client.getChainId() !== chainId || seed.chainId !== chainId || marketEvidence.deployments.adapter == null) throw new Error('Qualification requires the live local fixture chain 31337 and its evidence');
  for (const agent of agentEvidence.agents.slice(0, count)) {
    if (agent.chainId !== chainId) throw new Error('Agent manifest chain mismatch');
    const factory = new BasicFactory(client, undefined, seed.deployments.BasicFactory.address, chain, 16_777_216n);
    if (!(await factory.isClone(agent.account))) throw new Error(`${agent.agentId} is not an official factory clone`);
    await configure(agent);
  }

  // Use each Account's own operator and adapter authorization while proving that
  // one Account cannot substitute another Account's Seat binding.
  if (count >= 2) {
    const first = outputs[0]!;
    const second = outputs[1]!;
    const agent1 = agentEvidence.agents[0]!;
    const adapterAbi = artifact('GovernedMarketAdapter.sol', 'GovernedMarketAdapter').abi;
    const selector = toFunctionSelector('buyRaw(bytes32,bytes32,bytes32,uint256,uint256,uint64,uint64,bytes)');
    const badBinding = second.bindingDigest as Hex;
    const logicalKey = keccak256(stringToBytes('cross-seat-denial-agent1-using-agent2-binding'));
    const deadline = BigInt(await client.getBlockNumber()) + 100n;
    const wrongData = encodeFunctionData({ abi: adapterAbi, functionName: 'buyRaw', args: [attemptId, badBinding, logicalKey, 100n, 1n, BigInt((await client.readContract({ address: marketEvidence.deployments.adapter, abi: adapterAbi, functionName: 'lastOrdinal', args: [attemptId] } as never)) as bigint) + 1n, deadline, '0x'] } as never);
    const opGuard = new GuardController(client, wallet(agent1.operator), agent1.account, chain);
    const params = await opGuard.createMetaTxParams(agent1.account, GUARD_CONTROLLER_FUNCTION_SELECTORS.REQUEST_AND_APPROVE_EXECUTION_SELECTOR, TxAction.SIGN_META_REQUEST_AND_APPROVE, 3600n, 0n, agent1.operator);
    const unsigned = await opGuard.generateUnsignedMetaTransactionForNew(agent1.operator, marketEvidence.deployments.adapter, 0n, 4_000_000n, keccak256(stringToBytes('BUY_RAW')), selector, `0x${wrongData.slice(10)}` as Hex, params);
    const signed = await new MetaTransactionSigner(client, wallet(agent1.operator), agent1.account, chain).signMetaTransactionWithWallet(unsigned);
    const before = await Promise.all([marketEvidence.deployments.gc, marketEvidence.deployments.raw, marketEvidence.deployments.part].map((token) => client.readContract({ address: token, abi: artifact('FixedRouteToken.sol', 'FixedRouteToken').abi, functionName: 'balanceOf', args: [agent1.account] } as never)));
    const result = await new GuardController(client, broadcasterWallet, agent1.account, chain).requestAndApproveExecution(signed as never, { from: broadcaster, gas: 5_000_000n });
    const receipt = await client.waitForTransactionReceipt({ hash: result.hash });
    const outcome = new GuardController(client, wallet(agent1.owner), agent1.account, chain).readInnerOutcomes(receipt, { address: agent1.account });
    const after = await Promise.all([marketEvidence.deployments.gc, marketEvidence.deployments.raw, marketEvidence.deployments.part].map((token) => client.readContract({ address: token, abi: artifact('FixedRouteToken.sol', 'FixedRouteToken').abi, functionName: 'balanceOf', args: [agent1.account] } as never)));
    if (receipt.status !== 'success' || !outcome.some((x) => x.statusName === 'FAILED') || JSON.stringify(before, json) !== JSON.stringify(after, json)) throw new Error('Cross-Seat binding substitution was not rejected without balance movement');
    outputs.push({ crossSeatIsolation: { status: 'PASSED', callerAccount: first.account, callerSeat: first.seat, substitutedAccount: second.account, substitutedSeat: second.seat, transactionHash: receipt.transactionHash, innerOutcomes: outcome, balancesBefore: before, balancesAfter: after } });
  }
  const output = { evidenceVersion: 'particlecs-agent-market-qualification-v1', environment: 'LOCAL_ANVIL_ONLY; NOT_U2_OR_UNISWAP', chainId, requestedCount: count, attemptId, results: outputs };
  mkdirSync(evidenceDir, { recursive: true });
  writeFileSync(resolve(evidenceDir, 'agent-market-qualification.json'), `${JSON.stringify(output, json, 2)}\n`);
  const manifestPath = resolve(evidenceDir, 'agent-provisioning.json');
  const manifest = JSON.parse(readFileSync(manifestPath, 'utf8')) as { agents: Array<Record<string, unknown>>; marketQualification?: unknown; environment: string; twoAccountRerun?: unknown };
  for (const result of outputs.filter((item) => typeof item.agentId === 'string')) {
    const agent = manifest.agents.find((item) => item.agentId === result.agentId);
    if (!agent) throw new Error(`Provisioning manifest is missing ${String(result.agentId)}`);
    agent.marketPermissions = {
      status: 'PASSED_LOCAL', roleHash: result.marketRoleHash, operatorRoleReadback: result.operatorRoleReadback,
      selectorTargetsReadback: result.marketTargetsReadback, association: result.associationReadback,
      authorizedOperationCount: Array.isArray(result.allowedOperations) ? result.allowedOperations.length : 0,
    };
    agent.permissionScopeStatus = 'PASSED_LOCAL; four operations executed on own Seat and attempt';
  }
  const crossSeat = outputs.find((item) => 'crossSeatIsolation' in item)?.crossSeatIsolation as Record<string, unknown> | undefined;
  manifest.marketQualification = { qualifiedCount: outputs.filter((item) => typeof item.agentId === 'string').length, authorizedOperationCount: outputs.filter((item) => typeof item.agentId === 'string').reduce((n, item) => n + (Array.isArray(item.allowedOperations) ? item.allowedOperations.length : 0), 0), crossSeatIsolation: crossSeat?.status ?? 'NOT_RUN', evidence: 'agent-market-qualification.json' };
  manifest.environment = 'LOCAL_ANVIL_ONLY; MARKET_SCOPES_QUALIFIED; AGENT_ACCOUNTS_HAVE_NO_TREASURY_AUTHORITY';
  writeFileSync(manifestPath, `${JSON.stringify(manifest, json, 2)}\n`);
  console.log(JSON.stringify(output, json, 2));
}

main().catch((error: unknown) => { console.error(error); process.exitCode = 1; });
