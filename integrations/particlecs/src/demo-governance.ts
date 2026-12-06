import { readFileSync, mkdirSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  BasicFactory,
  GuardController,
  MetaTransactionSigner,
  RuntimeRBAC,
  SecureOwnable,
  TxAction,
  GuardConfigActionType,
  RoleConfigActionType,
  GUARD_CONTROLLER_FUNCTION_SELECTORS,
  GUARD_CONTROLLER_OPERATION_TYPES,
  RUNTIME_RBAC_FUNCTION_SELECTORS,
  RUNTIME_RBAC_OPERATION_TYPES,
  encodeRegisterFunction,
  encodeAddTargetToWhitelist,
  guardConfigBatchExecutionParams,
  encodeCreateRole,
  encodeAddWallet,
  encodeAddFunctionToRole,
  roleConfigBatchExecutionParams,
  flowReadiness,
} from '@bloxchain/sdk';
import type { Abi, Address, Chain, Hex } from 'viem';
import {
  createPublicClient,
  createWalletClient,
  defineChain,
  encodeFunctionData,
  http,
  keccak256,
  stringToBytes,
  toFunctionSelector,
} from 'viem';
import { localActors, localWallet } from './local-actors.js';

type Artifact = { abi: Abi; bytecode: { object: Hex } };
type AccountEvidence = {
  chainId: number;
  account: {
    address: Address;
    transactionHash: Hex;
    identities: Record<string, Address>;
    roles: Array<{ role: [string, Hex, string, string, boolean] }>;
  };
  deployments: Record<string, { address: Address; transactionHash: Hex }>;
};
type TxEvidence = { label: string; hash: Hex; blockNumber: string; status: string; gasUsed: string };

const packageRoot = resolve(fileURLToPath(new URL('..', import.meta.url)));
const workspaceRoot = resolve(packageRoot, '../..');
const evidenceDir = process.env.PARTICLECS_EVIDENCE_DIR ?? resolve(workspaceRoot, 'evidence/particlecs');
const chainId = 31337;
const rpcUrl = process.env.PARTICLECS_RPC_URL ?? 'http://127.0.0.1:18545';
const chain: Chain = defineChain({
  id: chainId,
  name: 'AgentCapital ParticleCS Anvil',
  nativeCurrency: { name: 'Anvil Ether', symbol: 'ETH', decimals: 18 },
  rpcUrls: { default: { http: [rpcUrl] } },
});
const publicClient = createPublicClient({ chain, transport: http(rpcUrl) });
const actors = await localActors(publicClient, 7);
const admin = actors[0]!;
const broadcaster = actors[1]!;
const operator = actors[2]!;
const reviewer = actors[3]!;
const recovery = actors[4]!;
const engine = actors[5]!;
const seatAddress = actors[6]!;
const wallet = (account: Address) => localWallet(account, chain, rpcUrl);
const adminWallet = wallet(admin);
const broadcasterWallet = wallet(broadcaster);
const operatorWallet = wallet(operator);

const accountEvidence = JSON.parse(readFileSync(resolve(evidenceDir, 'basic-account.json'), 'utf8')) as AccountEvidence;
const accountAddress = accountEvidence.account.address;
const ownerRoleHash = accountEvidence.account.roles.find((row) => row.role[0] === 'OWNER_ROLE')?.role[1];
const broadcasterRoleHash = accountEvidence.account.roles.find((row) => row.role[0] === 'BROADCASTER_ROLE')?.role[1];
if (!ownerRoleHash || !broadcasterRoleHash) throw new Error('Official account role hashes are missing from factory readback');
const ownerRole = ownerRoleHash as Hex;
const broadcasterRole = broadcasterRoleHash as Hex;
if (accountEvidence.chainId !== chainId || await publicClient.getChainId() !== chainId) {
  throw new Error('Refusing to run the governance demo on anything except the local chain 31337');
}

const accountClient = new SecureOwnable(publicClient, adminWallet, accountAddress, chain);
const adminGuard = new GuardController(publicClient, adminWallet, accountAddress, chain);
const broadcasterGuard = new GuardController(publicClient, broadcasterWallet, accountAddress, chain);
const operatorGuard = new GuardController(publicClient, operatorWallet, accountAddress, chain);
const adminRbac = new RuntimeRBAC(publicClient, adminWallet, accountAddress, chain);
const broadcasterRbac = new RuntimeRBAC(publicClient, broadcasterWallet, accountAddress, chain);

const actorAddresses = [admin, broadcaster, operator, reviewer, recovery, engine, seatAddress];
if (new Set(actorAddresses).size !== actorAddresses.length) throw new Error('All demo actors and the Seat must be distinct');

function jsonSafe(_key: string, value: unknown): unknown {
  return typeof value === 'bigint' ? value.toString() : value;
}

function loadArtifact(solFile: string, contractName: string): Artifact {
  const file = resolve(workspaceRoot, 'contracts/particlecs/out', solFile, `${contractName}.json`);
  return JSON.parse(readFileSync(file, 'utf8')) as Artifact;
}

async function deploy(artifact: Artifact, args: readonly unknown[] = []) {
  const hash = await adminWallet.deployContract({ abi: artifact.abi, bytecode: artifact.bytecode.object, args } as never);
  const receipt = await publicClient.waitForTransactionReceipt({ hash });
  if (receipt.status !== 'success' || !receipt.contractAddress) throw new Error(`Local fixture deployment failed: ${hash}`);
  return { address: receipt.contractAddress, hash, gasUsed: receipt.gasUsed, blockNumber: receipt.blockNumber };
}

async function writeContract(address: Address, abi: Abi, functionName: string, args: readonly unknown[]) {
  const hash = await adminWallet.writeContract({ address, abi, functionName, args } as never);
  const receipt = await publicClient.waitForTransactionReceipt({ hash });
  if (receipt.status !== 'success') throw new Error(`${functionName} reverted in ${hash}`);
  return { hash, receipt };
}

async function submitConfig(
  signer: Address,
  handlerSelector: Hex,
  executionSelector: Hex,
  operationType: Hex,
  executionParams: Hex,
  submit: (meta: never) => Promise<{ hash: Hex; wait: () => Promise<unknown> }>,
) {
  const signerWallet = wallet(signer);
  const client = new GuardController(publicClient, signerWallet, accountAddress, chain);
  const params = await client.createMetaTxParams(
    accountAddress,
    handlerSelector,
    TxAction.SIGN_META_REQUEST_AND_APPROVE,
    3600n,
    0n,
    signer,
  );
  const unsigned = await client.generateUnsignedMetaTransactionForNew(
    signer,
    accountAddress,
    0n,
    4_000_000n,
    operationType,
    executionSelector,
    executionParams,
    params,
  );
  const signed = await new MetaTransactionSigner(publicClient, signerWallet, accountAddress, chain)
    .signMetaTransactionWithWallet(unsigned);
  const result = await submit(signed as never);
  const receipt = await publicClient.waitForTransactionReceipt({ hash: result.hash });
  const outcomes = adminGuard.readInnerOutcomes(receipt, { address: accountAddress });
  const completed = outcomes.some((item) => item.statusName === 'COMPLETED');
  if (receipt.status !== 'success' || !completed || outcomes.some((item) => item.statusName === 'FAILED')) {
    throw new Error(`Bloxchain configuration did not complete: ${JSON.stringify(outcomes, jsonSafe)}`);
  }
  return { hash: result.hash, blockNumber: receipt.blockNumber, gasUsed: receipt.gasUsed, outcomes };
}

async function main() {
  const tokenArtifact = loadArtifact('FixedRouteToken.sol', 'FixedRouteToken');
  const marketArtifact = loadArtifact('LocalMarketFixture.sol', 'LocalMarketFixture');
  const adapterArtifact = loadArtifact('GovernedMarketAdapter.sol', 'GovernedMarketAdapter');

  const gc = await deploy(tokenArtifact, [admin]);
  const raw = await deploy(tokenArtifact, [admin]);
  const part = await deploy(tokenArtifact, [admin]);
  const market = await deploy(marketArtifact, [admin, gc.address, raw.address, part.address]);
  const adapter = await deploy(adapterArtifact, [admin, engine, market.address]);
  const setupTransactions: TxEvidence[] = [gc, raw, part, market, adapter].map((item, index) => ({
    label: ['fixture-gc', 'fixture-raw', 'fixture-part', 'local-market', 'governed-adapter'][index]!,
    hash: item.hash,
    blockNumber: item.blockNumber.toString(),
    gasUsed: item.gasUsed.toString(),
    status: 'success',
  }));

  const tokenAbi = tokenArtifact.abi;
  const marketAbi = marketArtifact.abi;
  const adapterAbi = adapterArtifact.abi;
  const routeTxs: TxEvidence[] = [];
  for (const [token, from, to] of [
    [gc.address, accountAddress, market.address],
    [gc.address, market.address, accountAddress],
    [raw.address, accountAddress, market.address],
    [raw.address, market.address, accountAddress],
    [part.address, accountAddress, market.address],
    [part.address, market.address, accountAddress],
  ] as const) {
    const tx = await writeContract(token, tokenAbi, 'setRoute', [market.address, from, to, true]);
    routeTxs.push({ label: `route-${token}-${from}-${to}`, hash: tx.hash, blockNumber: tx.receipt.blockNumber.toString(), gasUsed: tx.receipt.gasUsed.toString(), status: 'success' });
  }
  const setAdapter = await writeContract(market.address, marketAbi, 'setAdapter', [adapter.address]);
  routeTxs.push({ label: 'bind-local-market-adapter', hash: setAdapter.hash, blockNumber: setAdapter.receipt.blockNumber.toString(), gasUsed: setAdapter.receipt.gasUsed.toString(), status: 'success' });

  const attemptId = keccak256(stringToBytes('agentcapital-local-governance-attempt-1'));
  const bindingDigest = keccak256(stringToBytes('agentcapital-local-governance-binding-v1'));
  const associate = await writeContract(adapter.address, adapterAbi, 'associateAccount', [attemptId, bindingDigest, 0, accountAddress, seatAddress]);
  const associationEvidence: TxEvidence = { label: 'associate-account-seat', hash: associate.hash, blockNumber: associate.receipt.blockNumber.toString(), gasUsed: associate.receipt.gasUsed.toString(), status: 'success' };

  const mintAndSeed: TxEvidence[] = [];
  for (const [token, to, amount] of [
    [gc.address, accountAddress, 1000n],
    [gc.address, market.address, 1_000_000n],
    [raw.address, market.address, 1_000_000n],
    [part.address, market.address, 1_000_000n],
  ] as const) {
    const tx = await writeContract(token, tokenAbi, 'mint', [to, amount]);
    mintAndSeed.push({ label: `mint-local-test-asset-${token}-${to}`, hash: tx.hash, blockNumber: tx.receipt.blockNumber.toString(), gasUsed: tx.receipt.gasUsed.toString(), status: 'success' });
  }

  const operations = [
    { name: 'buyRaw', signature: 'buyRaw(bytes32,bytes32,bytes32,uint256,uint256,uint64,uint64,bytes)', operationTypeName: 'BUY_RAW', input: gc.address, output: raw.address, side: 'buy' },
    { name: 'sellRaw', signature: 'sellRaw(bytes32,bytes32,bytes32,uint256,uint256,uint64,uint64,bytes)', operationTypeName: 'SELL_RAW', input: raw.address, output: gc.address, side: 'sell' },
    { name: 'buyPart', signature: 'buyPart(bytes32,bytes32,bytes32,uint256,uint256,uint64,uint64,bytes)', operationTypeName: 'BUY_PART', input: gc.address, output: part.address, side: 'buy' },
    { name: 'sellPart', signature: 'sellPart(bytes32,bytes32,bytes32,uint256,uint256,uint64,uint64,bytes)', operationTypeName: 'SELL_PART', input: part.address, output: gc.address, side: 'sell' },
  ] as const;
  const buyRawSelector = toFunctionSelector(operations[0].signature);
  const guardDefinitions = accountEvidence.deployments.GuardControllerDefinitions.address;
  const rbacDefinitions = accountEvidence.deployments.RuntimeRBACDefinitions.address;
  const operationActions = [
    TxAction.SIGN_META_REQUEST_AND_APPROVE,
    TxAction.EXECUTE_META_REQUEST_AND_APPROVE,
  ];
  const guardActions = operations.flatMap((op) => {
    const selector = toFunctionSelector(op.signature);
    return [
      { actionType: GuardConfigActionType.REGISTER_FUNCTION, data: encodeRegisterFunction(publicClient, guardDefinitions, op.signature, `PARTICLECS_${op.operationTypeName}`, operationActions) },
      { actionType: GuardConfigActionType.ADD_TARGET_TO_WHITELIST, data: encodeAddTargetToWhitelist(publicClient, guardDefinitions, selector, adapter.address) },
    ];
  });
  const guardConfigParams = guardConfigBatchExecutionParams(publicClient, guardDefinitions, guardActions);
  const guardConfigTx = await submitConfig(
    admin,
    GUARD_CONTROLLER_FUNCTION_SELECTORS.GUARD_CONFIG_BATCH_META_SELECTOR,
    GUARD_CONTROLLER_FUNCTION_SELECTORS.GUARD_CONFIG_BATCH_EXECUTE_SELECTOR,
    GUARD_CONTROLLER_OPERATION_TYPES.CONTROLLER_CONFIG_BATCH,
    guardConfigParams,
    (meta) => broadcasterGuard.guardConfigBatchRequestAndApprove(meta, { from: broadcaster }),
  );

  const agentRoleName = 'AGENT_MARKET_OPERATOR';
  const agentRole = keccak256(stringToBytes(agentRoleName));
  const roleActions = [
    { actionType: RoleConfigActionType.CREATE_ROLE, data: encodeCreateRole(publicClient, rbacDefinitions, agentRoleName, 1n) },
    { actionType: RoleConfigActionType.ADD_WALLET, data: encodeAddWallet(publicClient, rbacDefinitions, agentRole, operator) },
    { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(publicClient, rbacDefinitions, agentRole, { functionSelector: GUARD_CONTROLLER_FUNCTION_SELECTORS.REQUEST_AND_APPROVE_EXECUTION_SELECTOR, grantedActionsBitmap: 1 << TxAction.SIGN_META_REQUEST_AND_APPROVE }) },
    ...operations.flatMap((op) => {
      const selector = toFunctionSelector(op.signature);
      return [
        { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(publicClient, rbacDefinitions, agentRole, { functionSelector: selector, grantedActionsBitmap: 1 << TxAction.SIGN_META_REQUEST_AND_APPROVE }) },
        { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(publicClient, rbacDefinitions, broadcasterRole, { functionSelector: selector, grantedActionsBitmap: 1 << TxAction.EXECUTE_META_REQUEST_AND_APPROVE }) },
      ];
    }),
  ];
  const roleParams = roleConfigBatchExecutionParams(publicClient, rbacDefinitions, roleActions);
  const roleConfigTx = await submitConfig(
    admin,
    RUNTIME_RBAC_FUNCTION_SELECTORS.ROLE_CONFIG_BATCH_META_SELECTOR,
    RUNTIME_RBAC_FUNCTION_SELECTORS.ROLE_CONFIG_BATCH_EXECUTE_SELECTOR,
    RUNTIME_RBAC_OPERATION_TYPES.ROLE_CONFIG_BATCH,
    roleParams,
    (meta) => broadcasterRbac.roleConfigBatchRequestAndApprove(meta, { from: broadcaster }),
  );

  const readiness = await flowReadiness(adminGuard, {
    selector: buyRawSelector,
    targets: [adapter.address],
    roles: [
      { role: agentRole, actions: [TxAction.SIGN_META_REQUEST_AND_APPROVE] },
      { role: broadcasterRole, actions: [TxAction.EXECUTE_META_REQUEST_AND_APPROVE] },
    ],
    accountAddress,
  });
  if (!readiness.open) throw new Error(`Bloxchain operation permissions not ready: ${JSON.stringify(readiness, jsonSafe)}`);

  async function signedOperation(target: Address, functionSelector: Hex, params: Hex, operationType: Hex) {
    const metaParams = await operatorGuard.createMetaTxParams(
      accountAddress,
      GUARD_CONTROLLER_FUNCTION_SELECTORS.REQUEST_AND_APPROVE_EXECUTION_SELECTOR,
      TxAction.SIGN_META_REQUEST_AND_APPROVE,
      3600n,
      0n,
      operator,
    );
    const unsigned = await operatorGuard.generateUnsignedMetaTransactionForNew(
      operator,
      target,
      0n,
      2_000_000n,
      operationType,
      functionSelector,
      params,
      metaParams,
    );
    return new MetaTransactionSigner(publicClient, operatorWallet, accountAddress, chain)
      .signMetaTransactionWithWallet(unsigned);
  }

  const readBalances = async () => {
    const values = await Promise.all([gc.address, raw.address, part.address].map(async (token) => ({
      account: await publicClient.readContract({ address: token, abi: tokenAbi, functionName: 'balanceOf', args: [accountAddress] } as never) as bigint,
      market: await publicClient.readContract({ address: token, abi: tokenAbi, functionName: 'balanceOf', args: [market.address] } as never) as bigint,
    })));
    return { gc: values[0]!, raw: values[1]!, part: values[2]! };
  };
  const allowedOperations: unknown[] = [];
  let rejectedMetaEvidence: { transactionHash: Hex; blockNumber: string; outerReceiptStatus: string; innerOutcomes: unknown[] } | undefined;
  let ordinal = 0n;
  for (const [index, op] of operations.entries()) {
    const selector = toFunctionSelector(op.signature);
    const amountIn = 100n;
    const minimumOut = op.side === 'buy' ? 200n : 50n;
    ordinal += 1n;
    const deadline = await publicClient.getBlockNumber() + 100n;
    const operationKey = keccak256(stringToBytes(`agentcapital-${op.operationTypeName.toLowerCase()}-op-1`));
    const before = await readBalances();
    const digest = await publicClient.readContract({ address: adapter.address, abi: adapterAbi, functionName: 'operationDigest', args: [attemptId, accountAddress, bindingDigest, operationKey, amountIn, minimumOut, ordinal, deadline, selector] } as never) as Hex;
  const engineSignature = await wallet(engine).signTypedData({
    account: engine,
    domain: { name: 'AgentCapitalGovernedMarketAdapter', version: '1', chainId, verifyingContract: adapter.address },
    primaryType: 'MarketOperation',
    types: { MarketOperation: [
      { name: 'account', type: 'address' }, { name: 'attemptId', type: 'bytes32' }, { name: 'bindingDigest', type: 'bytes32' },
      { name: 'seatId', type: 'uint8' }, { name: 'operation', type: 'bytes4' }, { name: 'logicalOperationKey', type: 'bytes32' },
      { name: 'amountIn', type: 'uint256' }, { name: 'minimumOut', type: 'uint256' }, { name: 'ordinal', type: 'uint64' }, { name: 'deadlineBlock', type: 'uint64' },
    ] },
    message: { account: accountAddress, attemptId, bindingDigest, seatId: 0, operation: selector, logicalOperationKey: operationKey, amountIn, minimumOut, ordinal, deadlineBlock: deadline },
  });
    const executionArgs = [attemptId, bindingDigest, operationKey, amountIn, minimumOut, ordinal, deadline, engineSignature] as const;
    const executionData = encodeFunctionData({ abi: adapterAbi, functionName: op.name, args: executionArgs } as never);
    const meta = await signedOperation(adapter.address, selector, `0x${executionData.slice(10)}` as Hex, keccak256(stringToBytes(op.operationTypeName)));
    const result = await broadcasterGuard.requestAndApproveExecution(meta, { from: broadcaster, gas: 4_000_000n });
    const receipt = await publicClient.waitForTransactionReceipt({ hash: result.hash });
    const outcomes = adminGuard.readInnerOutcomes(receipt, { address: accountAddress });
    if (receipt.status !== 'success' || !outcomes.some((item) => item.statusName === 'COMPLETED') || outcomes.some((item) => item.statusName === 'FAILED')) {
      throw new Error(`Governed ${op.name} did not complete: ${JSON.stringify(outcomes, jsonSafe)}`);
    }
    const after = await readBalances();
    const inputName = op.input.toLowerCase() === gc.address.toLowerCase() ? 'gc' : op.input.toLowerCase() === raw.address.toLowerCase() ? 'raw' : 'part';
    const outputName = op.output.toLowerCase() === gc.address.toLowerCase() ? 'gc' : op.output.toLowerCase() === raw.address.toLowerCase() ? 'raw' : 'part';
    if (before[inputName].account - after[inputName].account !== amountIn || before[inputName].market - after[inputName].market !== -amountIn || after[outputName].account - before[outputName].account < minimumOut || before[outputName].market - after[outputName].market !== after[outputName].account - before[outputName].account) {
      throw new Error(`${op.name} balance reconciliation failed`);
    }
    allowedOperations.push({ name: op.name, selector, transactionHash: receipt.transactionHash, blockNumber: receipt.blockNumber.toString(), status: receipt.status, innerOutcomes: outcomes, balancesBefore: before, balancesAfter: after, amountIn, minimumOut });
    if (index === 0) {
      const invalidArgs = [attemptId, bindingDigest, operationKey, amountIn, minimumOut, ordinal, deadline, '0x'] as const;
      const badData = encodeFunctionData({ abi: adapterAbi, functionName: op.name, args: invalidArgs } as never);
      const badMeta = await signedOperation(adapter.address, selector, `0x${badData.slice(10)}` as Hex, keccak256(stringToBytes(op.operationTypeName)));
      const badResult = await broadcasterGuard.requestAndApproveExecution(badMeta, { from: broadcaster, gas: 4_000_000n });
      const badReceipt = await publicClient.waitForTransactionReceipt({ hash: badResult.hash });
      const badOutcomes = adminGuard.readInnerOutcomes(badReceipt, { address: accountAddress });
      if (badReceipt.status !== 'success' || !badOutcomes.some((item) => item.statusName === 'FAILED')) throw new Error('Invalid Engine attestation was not rejected');
      rejectedMetaEvidence = { transactionHash: badReceipt.transactionHash, blockNumber: badReceipt.blockNumber.toString(), outerReceiptStatus: badReceipt.status, innerOutcomes: badOutcomes };
    }
  }
  if (!rejectedMetaEvidence) throw new Error('Invalid Engine attestation check did not run');

  const protectedBalancesBeforeDirectAttempt = await readBalances();
  const directArgs = [attemptId, bindingDigest, keccak256(stringToBytes('unguarded-attempt')), 100n, 1n, 5n, await publicClient.getBlockNumber() + 100n, '0x'] as const;

  const directAttemptHash = await operatorWallet.writeContract({
    address: adapter.address,
    abi: adapterAbi,
    functionName: 'buyRaw',
    args: directArgs,
    gas: 500_000n,
  } as never);
  const directAttemptReceipt = await publicClient.waitForTransactionReceipt({ hash: directAttemptHash });
  if (directAttemptReceipt.status !== 'reverted') throw new Error('Ungoverned direct adapter call unexpectedly succeeded');
  const protectedBalancesAfterDirectAttempt = await readBalances();
  if (JSON.stringify(protectedBalancesBeforeDirectAttempt, jsonSafe) !== JSON.stringify(protectedBalancesAfterDirectAttempt, jsonSafe)) {
    throw new Error('Rejected direct call changed protected balances');
  }

  const role = await adminRbac.getRole(agentRole);
  const agentWallets = await adminRbac.getAuthorizedWallets(agentRole);
  const operatorRoles = await adminRbac.getWalletRoles(operator);
  const reviewerRoles = await adminRbac.getWalletRoles(reviewer);
  const targetReadback = await Promise.all(operations.map((op) => adminGuard.getFunctionWhitelistTargets(toFunctionSelector(op.signature), admin)));
  const schemaReadback = await adminRbac.getFunctionSchema(buyRawSelector, admin);
  const hasAddress = (values: Address[], address: Address) => values.some((value) => value.toLowerCase() === address.toLowerCase());
  if (!hasAddress(agentWallets, operator) || hasAddress(agentWallets, reviewer) || hasAddress(operatorRoles, ownerRole) || hasAddress(reviewerRoles, agentRole)) {
    throw new Error('Readback shows an unexpected operator/reviewer role assignment');
  }
  if (targetReadback.some((targets) => targets.length !== 1 || targets[0]?.toLowerCase() !== adapter.address.toLowerCase())) {
    throw new Error('Market selector target whitelist is broader than the single adapter');
  }

  const finalEvidence = {
    evidenceVersion: 'particlecs-governed-market-fixture-v1',
    environment: 'LOCAL_ANVIL_ONLY; NOT_U2_OR_UNISWAP',
    chainId,
    account: { address: accountAddress, creationTransaction: accountEvidence.account.transactionHash },
    actors: { admin: admin, broadcaster: broadcaster, operator: operator, reviewer: reviewer, recovery: recovery, engineAttestor: engine, seatAddress },
    deployments: { gc: gc.address, raw: raw.address, part: part.address, market: market.address, adapter: adapter.address },
    attemptId,
    bindingDigest,
    selector: buyRawSelector,
    schema: schemaReadback,
    role: { roleHash: agentRole, role, wallets: agentWallets, operatorWalletRoles: operatorRoles, reviewerWalletRoles: reviewerRoles },
    allowedOperations,
    rejectedInvalidEngineAttestation: rejectedMetaEvidence,
    rejectedDirectCall: {
      transactionHash: directAttemptHash,
      blockNumber: directAttemptReceipt.blockNumber.toString(),
      receiptStatus: directAttemptReceipt.status,
      balancesBefore: protectedBalancesBeforeDirectAttempt,
      balancesAfter: protectedBalancesAfterDirectAttempt,
    },
    configurationTransactions: { guardConfig: guardConfigTx, roleConfig: roleConfigTx },
    fixtureTransactions: [...setupTransactions, ...routeTxs, associationEvidence, ...mintAndSeed],
    targetWhitelist: Object.fromEntries(operations.map((op, index) => [op.name, targetReadback[index]])),
    officialAccountConfig: {
      owner: await accountClient.owner(),
      broadcasters: await accountClient.getBroadcasters(),
      recovery: await accountClient.getRecovery(),
      timeLockPeriodSec: await accountClient.getTimeLockPeriodSec(),
      isFactoryClone: await new BasicFactory(publicClient, adminWallet, accountEvidence.deployments.BasicFactory.address, chain, 16_777_216n).isClone(accountAddress),
    },
  };
  mkdirSync(evidenceDir, { recursive: true });
  const output = resolve(evidenceDir, 'governed-market-fixture.json');
  writeFileSync(output, `${JSON.stringify(finalEvidence, jsonSafe, 2)}\n`);
  console.log(JSON.stringify({ output, ...finalEvidence }, jsonSafe, 2));
}

main().catch((error: unknown) => {
  console.error(error);
  process.exitCode = 1;
});
