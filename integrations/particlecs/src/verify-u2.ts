import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  BasicFactory, GuardController, MetaTransactionSigner, TxAction, GUARD_CONTROLLER_FUNCTION_SELECTORS,
} from '@bloxchain/sdk';
import type { Abi, Address, Chain, Hex } from 'viem';
import {
  createPublicClient, defineChain, encodeAbiParameters, encodeFunctionData, http,
  keccak256, parseAbi, stringToBytes, toBytes, toFunctionSelector,
} from 'viem';
import { verifyU2Receipt, type U2ReceiptRow } from './u2-receipt.js';
import { localActors, localWallet } from './local-actors.js';

const root = resolve(fileURLToPath(new URL('..', import.meta.url)), '../..');
const evidenceDir = process.env.PARTICLECS_EVIDENCE_DIR ?? resolve(root, 'evidence/particlecs');
const evidencePath = resolve(evidenceDir, 'governed-u2-local.json');
const evidence = JSON.parse(readFileSync(evidencePath, 'utf8')) as Record<string, any>;
const accounts = JSON.parse(readFileSync(resolve(evidenceDir, 'agent-provisioning.json'), 'utf8')) as {
  agents: Array<any>; unassociatedAccountProbe?: { account: Address; operator: Address; owner: Address };
};
const seed = JSON.parse(readFileSync(resolve(evidenceDir, 'basic-account.json'), 'utf8')) as any;
const rpcUrl = process.env.PARTICLECS_RPC_URL ?? 'http://127.0.0.1:18562';
const chainId = 31337;
const chain: Chain = defineChain({ id: chainId, name: 'ParticleCS U2 local verification', nativeCurrency: { name: 'Anvil Ether', symbol: 'ETH', decimals: 18 }, rpcUrls: { default: { http: [rpcUrl] } } });
const client = createPublicClient({ chain, transport: http(rpcUrl) });
const actors = await localActors(client, 30);
const admin = actors[0]!; const broadcaster = actors[1]!; const engine = actors[5]!;
const broadcasterWallet = localWallet(broadcaster, chain, rpcUrl);
const engineWallet = localWallet(engine, chain, rpcUrl);
const admitted = JSON.parse(readFileSync(resolve(evidenceDir, 'u2-deployment.json'), 'utf8'));
const adapter = admitted.binding.swapOperator as Address;
const attemptId = admitted.attemptId as Hex;
const bindingDigest = admitted.bindingDigest as Hex;
const binding = admitted.binding as Record<string, any>;
const adapterArtifact = JSON.parse(readFileSync(resolve(root, 'contracts/particlecs/out-u2/GovernedU2MarketAdapter.sol/GovernedU2MarketAdapter.json'), 'utf8')) as { abi: Abi };
const authorityAbi = JSON.parse(readFileSync(resolve(root, 'contracts/particlecs/out-u2/DeploymentAuthority.sol/DeploymentAuthority.json'), 'utf8')).abi as Abi;
const custodianAbi = JSON.parse(readFileSync(resolve(root, 'contracts/particlecs/out-u2/SettlementCustodian.sol/SettlementCustodian.json'), 'utf8')).abi as Abi;
const hookAbi = JSON.parse(readFileSync(resolve(root, 'contracts/particlecs/out-u2/AgentCapitalMarketHook.sol/AgentCapitalMarketHook.json'), 'utf8')).abi as Abi;
const routerAbi = JSON.parse(readFileSync(resolve(root, 'contracts/particlecs/out-u2/AgentCapitalSwapRouter.sol/AgentCapitalSwapRouter.json'), 'utf8')).abi as Abi;
const tokenAbi = JSON.parse(readFileSync(resolve(root, 'contracts/particlecs/out-u2/AttemptToken.sol/AttemptToken.json'), 'utf8')).abi as Abi;
const pmAbi = JSON.parse(readFileSync(resolve(root, 'contracts/particlecs/out-u2/PoolManager.sol/PoolManager.json'), 'utf8')).abi as Abi;
const adapterAbi = adapterArtifact.abi;
const json = (_key: string, value: unknown) => typeof value === 'bigint' ? value.toString() : value;
const wallet = (address: Address) => localWallet(address, chain, rpcUrl);
const addr = (s: string) => s as Address;

async function balances() {
  const tokens = [binding.gc, binding.raw, binding.part] as Address[];
  const seats = admitted.seats as Address[];
  const out = [];
  for (const token of tokens) {
    const [custodian, manager, seatBalances] = await Promise.all([
      client.readContract({ address: token, abi: tokenAbi, functionName: 'balanceOf', args: [addr(binding.vault)] } as never) as Promise<bigint>,
      client.readContract({ address: token, abi: tokenAbi, functionName: 'balanceOf', args: [addr(binding.poolManager)] } as never) as Promise<bigint>,
      Promise.all(seats.map((seat) => client.readContract({ address: token, abi: tokenAbi, functionName: 'balanceOf', args: [seat] } as never) as Promise<bigint>)),
    ]);
    const totalSupply = await client.readContract({ address: token, abi: tokenAbi, functionName: 'totalSupply' } as never) as bigint;
    const id = BigInt(token);
    const erc6909 = await client.readContract({ address: addr(binding.poolManager), abi: pmAbi, functionName: 'balanceOf', args: [addr(binding.hook), id] } as never) as bigint;
    if (seatBalances.some((balance) => balance !== 0n) || custodian + manager !== totalSupply) throw new Error(`Protected token conservation failed: ${token}`);
    out.push({ token, totalSupply, custodian, poolManagerERC20: manager, keylessSeatBalances: seatBalances,
      poolManagerERC6909ClaimForHook: erc6909 });
  }
  const rawPool = admitted.rawPool;
  const partPool = admitted.partPool;
  const rawReserve = await client.readContract({ address: addr(binding.hook), abi: hookAbi, functionName: 'reserves', args: [rawPool.poolId] } as never) as readonly bigint[];
  const partReserve = await client.readContract({ address: addr(binding.hook), abi: hookAbi, functionName: 'reserves', args: [partPool.poolId] } as never) as readonly bigint[];
  const claimMap = new Map(out.map((item) => [item.token.toLowerCase(), item.poolManagerERC6909ClaimForHook]));
  const backingChecks = [
    { token: binding.gc, expected: rawReserve[1]! + partReserve[1]! },
    { token: binding.raw, expected: rawReserve[0]! },
    { token: binding.part, expected: partReserve[0]! },
  ];
  for (const check of backingChecks) if (claimMap.get(check.token.toLowerCase()) !== check.expected) throw new Error(`ERC-6909 backing mismatch for ${check.token}`);
  return { tokens: out, currentReserves: { raw: rawReserve, part: partReserve }, erc6909BackingChecks: backingChecks };
}

async function verifyReceipts() {
  const rows = evidence.results as U2ReceiptRow[];
  const qualified = accounts.agents.slice(0, evidence.qualificationScope === 'SIX_ACCOUNTS' ? 6 : 1);
  if (rows.length !== 4 * qualified.length
    || new Set(rows.map((row) => row.transactionHash.toLowerCase())).size !== rows.length
    || new Set(rows.map((row) => row.logicalKey.toLowerCase())).size !== rows.length
    || rows.some((row, index) => BigInt(row.ordinal) !== BigInt(index + 1))
    || qualified.some((agent) => new Set(rows.filter((row) => row.account.toLowerCase() === agent.account.toLowerCase()).map((row) => row.direction)).size !== 4)) {
    throw new Error('Expected each qualified Account to have four distinct directions, receipts and consecutive shared ordinals');
  }
  return Promise.all(rows.map(async (row) => {
    const seat = accounts.agents.findIndex((agent) => agent.account.toLowerCase() === row.account.toLowerCase());
    const agent = accounts.agents[seat];
    if (!agent || agent.chainId !== chainId) throw new Error('Unknown configured Account');
    const [receipt, tx] = await Promise.all([
      client.getTransactionReceipt({ hash: row.transactionHash }),
      client.getTransaction({ hash: row.transactionHash }),
    ]);
    const block = await client.getBlock({ blockNumber: receipt.blockNumber });
    const outcomes = new GuardController(client, wallet(agent.owner), agent.account, chain)
      .readInnerOutcomes(receipt, { address: agent.account });
    return verifyU2Receipt(row, { chainId, attemptId, bindingDigest, adapter, vault: binding.vault,
      hook: binding.hook, seats: admitted.seats, account: agent.account, operator: agent.operator,
      broadcaster: agent.broadcaster, seat }, receipt, tx, block.hash, outcomes,
    { adapter: adapterAbi, custodian: custodianAbi, hook: hookAbi });
  }));
}

async function crossSeatDenial() {
  const agent0 = accounts.agents[0]!; const agent1 = accounts.agents[1]!;
  const beforeBalances = await balances();
  const spec = adapterAbi.find((item) => item.type === 'function' && item.name === 'buyRaw')!;
  if (spec.type !== 'function') throw new Error('buyRaw ABI missing');
  const direction = 0;
  const seat = 1;
  const key = admitted.rawPool;
  const hook = addr(binding.hook);
  const seatAddress = admitted.seats[seat] as Address;
  const amountIn = 25_000n;
  const deadline = BigInt(await client.getBlockNumber()) + 100n;
  const reserve = await client.readContract({ address: hook, abi: hookAbi, functionName: 'reserves', args: [key.poolId] } as never) as readonly bigint[];
  const amountOut = (amountIn * 997n * reserve[0]!) / (reserve[1]! * 1000n + amountIn * 997n);
  const last = await client.readContract({ address: addr(binding.vault), abi: custodianAbi, functionName: 'lastOrdinal' } as never) as bigint;
  const operation = {
    swap: { key: { currency0: key.currency0, currency1: key.currency1, fee: key.fee, tickSpacing: key.tickSpacing, hooks: key.hooks },
      turn: 1, seat, intentIndex: 77, logicalKey: '0x0' as Hex, payloadCommitment: '0x0' as Hex,
      zeroForOne: binding.gc.toLowerCase() === key.currency0.toLowerCase(), amountSpecified: -amountIn, minOut: amountOut },
    expectedPrevQty: reserve[0]!, expectedPrevMgc: reserve[1]!, expectedAmountIn: amountIn,
    expectedAmountOut: amountOut, deadlineBlock: deadline, ordinal: last + 1n,
  };
  const logical = keccak256(encodeAbiParameters([
    { type: 'bytes32' }, { type: 'uint256' }, { type: 'address' }, { type: 'bytes32' }, { type: 'bytes32' },
    { type: 'uint32' }, { type: 'uint8' }, { type: 'uint32' }, { type: 'uint8' },
  ], [keccak256(toBytes('AgentCapitalLogicalOperationV1(uint256 chainId,address hook,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,uint8 seat,uint32 intentIndex,uint8 opType)')),
    BigInt(chainId), hook, binding.matchDomain, binding.scenarioId, 1, seat, 77, 1]));
  const poolId = keccak256(encodeAbiParameters([{ type: 'tuple', components: [
    { name: 'currency0', type: 'address' }, { name: 'currency1', type: 'address' }, { name: 'fee', type: 'uint24' },
    { name: 'tickSpacing', type: 'int24' }, { name: 'hooks', type: 'address' },
  ] }], [operation.swap.key]));
  operation.swap.logicalKey = logical;
  operation.swap.payloadCommitment = keccak256(encodeAbiParameters([
    { type: 'bytes32' }, { type: 'bytes32' }, { type: 'bytes32' }, { type: 'bool' }, { type: 'int256' },
    { type: 'uint256' }, { type: 'address' }, { type: 'address' },
  ], [keccak256(toBytes('AgentCapitalSwapPayloadV1(bytes32 logicalKey,bytes32 poolId,bool zeroForOne,int256 amountSpecified,uint256 minOut,address payer,address recipient)')),
    logical, poolId, operation.swap.zeroForOne, operation.swap.amountSpecified, operation.swap.minOut, seatAddress, seatAddress]));
  const message = await client.readContract({ address: adapter, abi: adapterAbi, functionName: 'engineAuthorizationMessage',
    args: [direction, attemptId, bindingDigest, operation, agent0.account, deadline] } as never) as Hex;
  const engineSig = await engineWallet.signMessage({ account: engine, message: { raw: message } });
  const data = encodeFunctionData({ abi: adapterAbi, functionName: 'buyRaw', args: [attemptId, bindingDigest, operation, deadline, engineSig] } as never);
  const guard = new GuardController(client, wallet(agent0.operator), agent0.account, chain);
  const metaParams = await guard.createMetaTxParams(agent0.account, GUARD_CONTROLLER_FUNCTION_SELECTORS.REQUEST_AND_APPROVE_EXECUTION_SELECTOR,
    TxAction.SIGN_META_REQUEST_AND_APPROVE, 3600n, 0n, agent0.operator);
  const unsigned = await guard.generateUnsignedMetaTransactionForNew(agent0.operator, adapter, 0n, 8_000_000n,
    keccak256(stringToBytes('PARTICLECS_U2_BUYRAW')), toFunctionSelector(spec), `0x${data.slice(10)}` as Hex, metaParams);
  const signed = await new MetaTransactionSigner(client, wallet(agent0.operator), agent0.account, chain).signMetaTransactionWithWallet(unsigned);
  const result = await new GuardController(client, broadcasterWallet, agent0.account, chain).requestAndApproveExecution(signed as never,
    { from: broadcaster, gas: 10_000_000n });
  const receipt = await client.waitForTransactionReceipt({ hash: result.hash });
  const outcome = new GuardController(client, wallet(agent0.owner), agent0.account, chain).readInnerOutcomes(receipt, { address: agent0.account });
  if (receipt.status !== 'success' || !outcome.some((item) => item.statusName === 'FAILED')) throw new Error('Cross-Seat substitution was not refused at the official Account boundary');
  const failureSelector = outcome.find((item) => item.statusName === 'FAILED')?.failure?.selector;
  if (failureSelector !== '0x2c6ee68d') throw new Error(`Expected GovernedU2MarketAdapter.BadAssociation(), received ${String(failureSelector)}`);
  const after = await balances();
  const currentOrdinal = await client.readContract({ address: addr(binding.vault), abi: custodianAbi, functionName: 'lastOrdinal' } as never) as bigint;
  if (currentOrdinal !== last) throw new Error('Rejected cross-Seat attempt consumed the U2 shared ordinal');
  if (JSON.stringify(beforeBalances, json) !== JSON.stringify(after, json)) throw new Error('Rejected cross-Seat attempt changed protected balances or reserves');
  return { status: 'PASSED', transactionHash: receipt.transactionHash, callerAccount: agent0.account,
    callerSeat: 0, substitutedSeat: 1, otherSeatAccount: agent1.account, outcomes: outcome,
    expectedRevert: 'GovernedU2MarketAdapter.BadAssociation()', failureSelector,
    sharedOrdinalUnchanged: currentOrdinal.toString(), balancesBefore: beforeBalances, balancesAfter: after };
}

const denialErrors = {
  wrongSigner: 'BadEngineAuthorization()', modifiedOperation: 'BadEngineAuthorization()',
  failedSettlement: 'AmountMismatch()', duplicate: 'BadOperation()', wrongAttempt: 'BadAttempt()',
  wrongDigest: 'BadAttempt()', wrongOrdinal: 'BadOrdinal()', expired: 'Expired()', wrongDirection: 'BadOperation()',
  fenced: 'BadAttempt()', directAuthority: 'Unauthorized()', unassociatedCaller: 'BadAssociation()',
  unassociatedAccount: 'BadAssociation()',
} as const;

async function engineDenial(kind: keyof typeof denialErrors) {
  const agent = kind === 'unassociatedAccount' ? accounts.unassociatedAccountProbe : accounts.agents[0]!;
  if (!agent) throw new Error('Missing official Account probe configuration');
  const beforeBalances = await balances();
  const key = admitted.rawPool;
  const callAttempt = kind === 'wrongAttempt' ? keccak256(stringToBytes('wrong attempt')) : attemptId;
  const callDigest = kind === 'wrongDigest' ? keccak256(stringToBytes('wrong digest')) : bindingDigest;
  const intentIndex = kind === 'duplicate' ? 0 : 78;
  const direction = kind === 'wrongDirection' ? 'sellRaw' : 'buyRaw';
  const hook = addr(binding.hook);
  const amountIn = 20_000n;
  const block = await client.getBlockNumber();
  const deadline = kind === 'expired' ? block - 1n : block + 100n;
  const reserve = await client.readContract({ address: hook, abi: hookAbi, functionName: 'reserves', args: [key.poolId] } as never) as readonly bigint[];
  const amountOut = (amountIn * 997n * reserve[0]!) / (reserve[1]! * 1000n + amountIn * 997n);
  const last = await client.readContract({ address: addr(binding.vault), abi: custodianAbi, functionName: 'lastOrdinal' } as never) as bigint;
  const operation: any = { swap: { key: { currency0: key.currency0, currency1: key.currency1, fee: key.fee,
    tickSpacing: key.tickSpacing, hooks: key.hooks }, turn: 1, seat: 0, intentIndex,
    logicalKey: '0x0', payloadCommitment: '0x0', zeroForOne: binding.gc.toLowerCase() === key.currency0.toLowerCase(),
    amountSpecified: -amountIn, minOut: amountOut }, expectedPrevQty: reserve[0]!, expectedPrevMgc: reserve[1]!,
    expectedAmountIn: amountIn, expectedAmountOut: kind === 'failedSettlement' ? amountOut + 1n : amountOut, deadlineBlock: deadline,
    ordinal: kind === 'wrongOrdinal' ? last + 2n : last + 1n };
  const logical = keccak256(encodeAbiParameters([
    { type: 'bytes32' }, { type: 'uint256' }, { type: 'address' }, { type: 'bytes32' }, { type: 'bytes32' },
    { type: 'uint32' }, { type: 'uint8' }, { type: 'uint32' }, { type: 'uint8' },
  ], [keccak256(toBytes('AgentCapitalLogicalOperationV1(uint256 chainId,address hook,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,uint8 seat,uint32 intentIndex,uint8 opType)')),
    BigInt(chainId), hook, binding.matchDomain, binding.scenarioId, 1, 0, intentIndex, 1]));
  const poolId = keccak256(encodeAbiParameters([{ type: 'tuple', components: [
    { name: 'currency0', type: 'address' }, { name: 'currency1', type: 'address' }, { name: 'fee', type: 'uint24' },
    { name: 'tickSpacing', type: 'int24' }, { name: 'hooks', type: 'address' },
  ] }], [operation.swap.key]));
  operation.swap.logicalKey = logical;
  operation.swap.payloadCommitment = keccak256(encodeAbiParameters([
    { type: 'bytes32' }, { type: 'bytes32' }, { type: 'bytes32' }, { type: 'bool' }, { type: 'int256' },
    { type: 'uint256' }, { type: 'address' }, { type: 'address' },
  ], [keccak256(toBytes('AgentCapitalSwapPayloadV1(bytes32 logicalKey,bytes32 poolId,bool zeroForOne,int256 amountSpecified,uint256 minOut,address payer,address recipient)')),
    logical, poolId, operation.swap.zeroForOne, operation.swap.amountSpecified, operation.swap.minOut,
    admitted.seats[0], admitted.seats[0]]));
  const readNonce = () => client.readContract({ address: agent.account as Address,
    abi: parseAbi(['function getSignerNonce(address) view returns (uint256)']),
    functionName: 'getSignerNonce', args: [agent.operator as Address], account: agent.operator as Address });
  const readConsumed = async () => ({
    adapter: await client.readContract({ address: adapter, abi: adapterAbi, functionName: 'operationUsed', args: [attemptId, logical] }),
    hook: await client.readContract({ address: hook, abi: hookAbi, functionName: 'consumed', args: [logical] }),
  });
  const nonceBefore = await readNonce();
  const consumedBefore = await readConsumed();
  if (consumedBefore.adapter !== (kind === 'duplicate') || consumedBefore.hook !== (kind === 'duplicate')) throw new Error('Unexpected pre-state for denial');
  const callerAccount = kind === 'unassociatedCaller' ? actors[7]! : agent.account;
  const message = await client.readContract({ address: adapter, abi: adapterAbi, functionName: 'engineAuthorizationMessage',
    args: [direction === 'buyRaw' ? 0 : 1, callAttempt, callDigest, operation, callerAccount, deadline] }) as Hex;
  const signer = kind === 'wrongSigner' ? actors[6]! : engine;
  const signature = await wallet(signer).signMessage({ account: signer, message: { raw: message } });
  if (kind === 'modifiedOperation') operation.expectedAmountOut += 1n;
  const data = encodeFunctionData({ abi: adapterAbi, functionName: direction, args: [callAttempt, callDigest, operation, deadline, signature] });
  if (kind === 'directAuthority' || kind === 'unassociatedCaller') {
    const direct = kind === 'directAuthority';
    const target = direct ? addr(binding.authority) : adapter;
    const input = direct ? encodeFunctionData({ abi: authorityAbi, functionName: 'executeSwap', args: [attemptId, bindingDigest, operation] }) : data;
    const caller = actors[7]!;
    const hash = await wallet(caller).sendTransaction({ account: caller, chain, to: target, data: input, gas: 8_000_000n });
    const receipt = await client.waitForTransactionReceipt({ hash });
    const trace = await client.request({ method: 'debug_traceTransaction', params: [hash, { disableStorage: true, disableMemory: true, disableStack: true }] } as never) as { returnValue: string };
    const selector = `0x${trace.returnValue.replace(/^0x/, '').slice(0, 8)}`;
    const after = await balances();
    const ordinalAfter = await client.readContract({ address: addr(binding.vault), abi: custodianAbi, functionName: 'lastOrdinal' }) as bigint;
    const consumedAfter = await readConsumed();
    const nonceAfter = await readNonce();
    if (receipt.status !== 'reverted' || selector !== keccak256(toBytes(denialErrors[kind])).slice(0, 10)
      || ordinalAfter !== last || nonceAfter !== nonceBefore || JSON.stringify(consumedBefore) !== JSON.stringify(consumedAfter)
      || JSON.stringify(beforeBalances, json) !== JSON.stringify(after, json)) throw new Error(`Direct denial check failed: ${kind} ${selector}`);
    return { status: 'PASSED', kind, caller, transactionHash: hash, blockHash: receipt.blockHash, outerStatus: receipt.status,
      failureSelector: selector, gasUsed: receipt.gasUsed, nonceBefore, nonceAfter, consumedBefore, consumedAfter,
      sharedOrdinalUnchanged: ordinalAfter, balancesBefore: beforeBalances, balancesAfter: after };
  }
  const spec = adapterAbi.find((item) => item.type === 'function' && item.name === direction);
  if (spec?.type !== 'function') throw new Error('Direction ABI missing');
  const guard = new GuardController(client, wallet(agent.operator), agent.account, chain);
  const metaParams = await guard.createMetaTxParams(agent.account, GUARD_CONTROLLER_FUNCTION_SELECTORS.REQUEST_AND_APPROVE_EXECUTION_SELECTOR,
    TxAction.SIGN_META_REQUEST_AND_APPROVE, 3600n, 0n, agent.operator);
  const unsigned = await guard.generateUnsignedMetaTransactionForNew(agent.operator, adapter, 0n, 8_000_000n,
    keccak256(stringToBytes(`PARTICLECS_U2_${direction.toUpperCase()}`)), toFunctionSelector(spec), `0x${data.slice(10)}` as Hex, metaParams);
  const signed = await new MetaTransactionSigner(client, wallet(agent.operator), agent.account, chain).signMetaTransactionWithWallet(unsigned);
  const result = await new GuardController(client, broadcasterWallet, agent.account, chain).requestAndApproveExecution(signed as never,
    { from: broadcaster, gas: 10_000_000n });
  const receipt = await client.waitForTransactionReceipt({ hash: result.hash });
  const outcomes = new GuardController(client, wallet(agent.owner), agent.account, chain).readInnerOutcomes(receipt, { address: agent.account });
  const failureSelector = outcomes.find((item) => item.statusName === 'FAILED')?.failure?.selector;
  if (receipt.status !== 'success' || !outcomes.some((item) => item.statusName === 'FAILED') || failureSelector !== keccak256(toBytes(denialErrors[kind])).slice(0, 10)) {
    throw new Error(`${kind} not refused as expected: ${String(failureSelector)}`);
  }
  const [nonceAfter, consumedAfter, after] = await Promise.all([readNonce(), readConsumed(), balances()]);
  if (nonceAfter !== nonceBefore + 1n || JSON.stringify(consumedBefore) !== JSON.stringify(consumedAfter)) {
    throw new Error('Expected Account nonce consumption and unchanged adapter and hook consumption state');
  }
  const marketEmitters = [adapter, binding.vault, binding.hook].map((address) => String(address).toLowerCase());
  if (receipt.logs.some((log) => marketEmitters.includes(log.address.toLowerCase()))) throw new Error('Reverted market call retained a market log');
  const currentOrdinal = await client.readContract({ address: addr(binding.vault), abi: custodianAbi, functionName: 'lastOrdinal' } as never) as bigint;
  if (currentOrdinal !== last || JSON.stringify(beforeBalances, json) !== JSON.stringify(after, json)) throw new Error('Engine authorization rejection changed U2 state');
  return { status: 'PASSED', transactionHash: receipt.transactionHash, account: agent.account, operator: agent.operator,
    kind, engineSigner: signer, expectedRevert: denialErrors[kind], failureSelector,
    outerStatus: receipt.status, blockNumber: receipt.blockNumber, blockHash: receipt.blockHash, gasUsed: receipt.gasUsed,
    logicalKey: logical, nonceBefore, nonceAfter, consumedBefore, consumedAfter,
    sharedOrdinalUnchanged: currentOrdinal.toString(), balancesBefore: beforeBalances, balancesAfter: after, outcomes };
}

async function main() {
  if (await client.getChainId() !== chainId) throw new Error('Wrong chain');
  const live = await client.readContract({ address: addr(binding.authority), abi: authorityAbi,
    functionName: 'attempt', args: [attemptId] }) as { bindingDigest: Hex; swapOperator: Address; vault: Address; hook: Address; chainId: bigint };
  if (live.bindingDigest.toLowerCase() !== bindingDigest.toLowerCase() || live.swapOperator.toLowerCase() !== adapter.toLowerCase()
    || live.vault.toLowerCase() !== String(binding.vault).toLowerCase() || live.hook.toLowerCase() !== String(binding.hook).toLowerCase()
    || live.chainId !== BigInt(chainId)) throw new Error('Current U2 admission does not match receipt verification scope');
  const factory = new BasicFactory(client, undefined, seed.deployments.BasicFactory.address, chain, 16_777_216n);
  for (const agent of accounts.agents) if (!(await factory.isClone(agent.account))) throw new Error(`Account not official factory clone: ${agent.account}`);
  if (process.env.PARTICLECS_U2_UNASSOCIATED_PROBE === '1') {
    const probe = accounts.unassociatedAccountProbe;
    if (!probe || !(await factory.isClone(probe.account))) throw new Error('Missing genuine official Account probe');
    const association = await client.readContract({ address: adapter, abi: adapterAbi, functionName: 'association',
      args: [attemptId, probe.account] }) as { configured: boolean };
    if (association.configured) throw new Error('Official Account probe must remain unassociated');
    const denial = await engineDenial('unassociatedAccount');
    const probeEvidence = { version: 'particlecs-unassociated-account-probe-v1', abiStatus: 'ABI_PENDING',
      chainId, attemptId, bindingDigest, factory: seed.deployments.BasicFactory.address, probe, denial };
    writeFileSync(resolve(evidenceDir, 'unassociated-account-probe.json'), `${JSON.stringify(probeEvidence, json, 2)}\n`);
    console.log(JSON.stringify({ account: probe.account, transactionHash: denial.transactionHash,
      failureSelector: denial.failureSelector }, json, 2));
    return;
  }
  const receipts = await verifyReceipts();
  const currentBalances = await balances();
  const crossSeat = await crossSeatDenial();
  const wrongSigner = await engineDenial('wrongSigner');
  const targetedDenials = [wrongSigner];
  evidence.receiptVerification = receipts;
  evidence.finalProtectedBalanceReadback = currentBalances;
  evidence.crossSeatIsolation = crossSeat;
  evidence.unauthenticatedEngineRejection = wrongSigner;
  evidence.targetedDenials = targetedDenials;
  evidence.status = 'GOVERNED_UNISWAP_LOCAL_PARTIAL; targeted refusal suite incomplete; ABI_PENDING';
  const save = () => writeFileSync(evidencePath, `${JSON.stringify(evidence, json, 2)}\n`);
  save();
  for (const kind of ['failedSettlement', 'duplicate', 'modifiedOperation', 'wrongAttempt', 'wrongDigest', 'wrongOrdinal', 'expired', 'wrongDirection', 'directAuthority', 'unassociatedCaller'] as const) {
    targetedDenials.push(await engineDenial(kind));
    save();
  }
  if (process.env.PARTICLECS_U2_FENCE_AFTER_TESTS === '1') {
    const hash = await wallet(admin).writeContract({ account: admin, chain, address: addr(binding.authority), abi: authorityAbi,
      functionName: 'fence', args: [attemptId, keccak256(toBytes('local negative qualification fixture'))] });
    const receipt = await client.waitForTransactionReceipt({ hash });
    if (receipt.status !== 'success') throw new Error('Local fixture fence reverted');
    evidence.fixtureFence = { transactionHash: hash, blockHash: receipt.blockHash };
    targetedDenials.push(await engineDenial('fenced'));
  }
  evidence.status = `GOVERNED_UNISWAP_LOCAL_PARTIAL; ${receipts.length} official BasicAccount executions and targeted refusals verified; ABI_PENDING`;
  save();
  console.log(JSON.stringify({ verifiedReceiptCount: receipts.length, crossSeatIsolation: crossSeat, finalProtectedBalanceReadback: currentBalances }, json, 2));
}
main().catch((error: unknown) => { console.error(error); process.exitCode = 1; });
