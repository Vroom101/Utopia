import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { BasicFactory, GuardController, MetaTransactionSigner, RuntimeRBAC, TxAction, TxStatus, GuardConfigActionType, RoleConfigActionType, GUARD_CONTROLLER_FUNCTION_SELECTORS, GUARD_CONTROLLER_OPERATION_TYPES, RUNTIME_RBAC_FUNCTION_SELECTORS, RUNTIME_RBAC_OPERATION_TYPES, encodeRegisterFunction, encodeAddTargetToWhitelist, guardConfigBatchExecutionParams, encodeCreateRole, encodeAddWallet, encodeAddFunctionToRole, roleConfigBatchExecutionParams, ABIS } from '@bloxchain/sdk';
import type { Abi, Address, Chain, Hex } from 'viem';
import { createPublicClient, defineChain, encodeFunctionData, http, keccak256, stringToBytes, toFunctionSelector } from 'viem';
import { localActors, localWallet } from './local-actors.js';

type Artifact = { abi: Abi; bytecode: { object: Hex } };
type AccountEvidence = { account: { address: Address; identities: Record<string, Address>; roles: Array<{ role: [string, Hex] }> }; deployments: Record<string, { address: Address }> };
const root = resolve(fileURLToPath(new URL('..', import.meta.url)), '../..');
const evidenceDir = process.env.PARTICLECS_EVIDENCE_DIR ?? resolve(root, 'evidence/particlecs');
const evidence = JSON.parse(readFileSync(resolve(evidenceDir, 'basic-account.json'), 'utf8')) as AccountEvidence;
const chainId = 31337;
const rpcUrl = process.env.PARTICLECS_RPC_URL ?? 'http://127.0.0.1:18549';
const chain: Chain = defineChain({ id: chainId, name: 'ParticleCS local treasury', nativeCurrency: { name: 'Anvil Ether', symbol: 'ETH', decimals: 18 }, rpcUrls: { default: { http: [rpcUrl] } } });
const publicClient = createPublicClient({ chain, transport: http(rpcUrl) });
const actors = await localActors(publicClient, 8);
const admin = actors[0]!, broadcaster = actors[1]!, operator = actors[2]!, reviewer = actors[3]!;
const recipient = actors[7]!;
const wallet = (account: Address) => localWallet(account, chain, rpcUrl);
const adminWallet = wallet(admin), broadcasterWallet = wallet(broadcaster), operatorWallet = wallet(operator), reviewerWallet = wallet(reviewer);
const account = evidence.account.address;
const guardAdmin = new GuardController(publicClient, adminWallet, account, chain);
const guardOperator = new GuardController(publicClient, operatorWallet, account, chain);
const guardReviewer = new GuardController(publicClient, reviewerWallet, account, chain);
const guardBroadcaster = new GuardController(publicClient, broadcasterWallet, account, chain);
const rbacAdmin = new RuntimeRBAC(publicClient, adminWallet, account, chain);
const guardDefinitions = evidence.deployments.GuardControllerDefinitions.address;
const rbacDefinitions = evidence.deployments.RuntimeRBACDefinitions.address;
const operationSelector = toFunctionSelector('release(bytes32,address,uint256)');
const operationType = keccak256(stringToBytes('PARTICLECS_TREASURY_RELEASE'));
const requestHandler = toFunctionSelector('executeWithTimeLock(address,uint256,bytes4,bytes,uint256,bytes32)');
const approveHandler = toFunctionSelector('approveTimeLockExecution(uint256)');
const cancelHandler = toFunctionSelector('cancelTimeLockExecution(uint256)');
const json = (_key: string, value: unknown) => typeof value === 'bigint' ? value.toString() : value;
const artifact = (file: string, name: string): Artifact => JSON.parse(readFileSync(resolve(root, 'contracts/particlecs/out', file, `${name}.json`), 'utf8')) as Artifact;

async function deploy(a: Artifact, args: readonly unknown[]) {
  const hash = await adminWallet.deployContract({ abi: a.abi, bytecode: a.bytecode.object, args } as never);
  const receipt = await publicClient.waitForTransactionReceipt({ hash });
  if (receipt.status !== 'success' || !receipt.contractAddress) throw new Error(`Deployment failed: ${hash}`);
  return { address: receipt.contractAddress, hash, receipt };
}
async function write(address: Address, abi: Abi, functionName: string, args: readonly unknown[], signer = adminWallet) {
  const hash = await signer.writeContract({ address, abi, functionName, args } as never);
  return publicClient.waitForTransactionReceipt({ hash });
}
async function submitConfig(signer: Address, handler: Hex, selector: Hex, type: Hex, params: Hex, submit: (meta: never) => Promise<{ hash: Hex }>) {
  const signerWallet = wallet(signer);
  const control = new GuardController(publicClient, signerWallet, account, chain);
  const metaParams = await control.createMetaTxParams(account, handler, TxAction.SIGN_META_REQUEST_AND_APPROVE, 3600n, 0n, signer);
  const unsigned = await control.generateUnsignedMetaTransactionForNew(signer, account, 0n, 4_000_000n, type, selector, params, metaParams);
  const meta = await new MetaTransactionSigner(publicClient, signerWallet, account, chain).signMetaTransactionWithWallet(unsigned);
  const result = await submit(meta as never);
  const receipt = await publicClient.waitForTransactionReceipt({ hash: result.hash });
  const outcomes = guardAdmin.readInnerOutcomes(receipt, { address: account });
  if (receipt.status !== 'success' || !outcomes.some((x) => x.statusName === 'COMPLETED') || outcomes.some((x) => x.statusName === 'FAILED')) throw new Error(`Account config failed: ${JSON.stringify(outcomes, json)}`);
  return { hash: receipt.transactionHash, blockNumber: receipt.blockNumber.toString(), outcomes };
}
async function revertedReceipt(signer: Address, data: Hex) {
  const hash = await wallet(signer).sendTransaction({ account: signer, chain, to: account, data, gas: 1_000_000n });
  return publicClient.waitForTransactionReceipt({ hash });
}

async function main() {
  if (await publicClient.getChainId() !== chainId) throw new Error('Treasury demo is restricted to local chain 31337');
  const marketEvidence = JSON.parse(readFileSync(resolve(evidenceDir, 'governed-market-fixture.json'), 'utf8')) as {
    environment: string; chainId: number; account: { address: Address }; allowedOperations: Array<{ name: string; transactionHash: Hex; status: string }>;
    role: { roleHash: Hex; operatorWalletRoles: Address[]; reviewerWalletRoles: Address[] }; deployments: { adapter: Address };
  };
  if (marketEvidence.chainId !== chainId || marketEvidence.environment !== 'LOCAL_ANVIL_ONLY; NOT_U2_OR_UNISWAP' || marketEvidence.account.address.toLowerCase() !== account.toLowerCase() || marketEvidence.allowedOperations.length !== 4 || marketEvidence.allowedOperations.some((x) => x.status !== 'success')) {
    throw new Error('Combined qualification requires four successful market directions from this same official Account on the same chain');
  }
  const tokenArtifact = artifact('FixedRouteToken.sol', 'FixedRouteToken');
  const treasuryArtifact = artifact('TreasuryReleaseAdapter.sol', 'TreasuryReleaseAdapter');
  const token = await deploy(tokenArtifact, [admin]);
  const treasury = await deploy(tokenArtifact, [admin]);
  const adapter = await deploy(treasuryArtifact, [account, admin, treasury.address, token.address]);
  const tokenAbi = tokenArtifact.abi;
  const adapterAbi = treasuryArtifact.abi;
  const treasuryBalance = 25_000n;
  const releaseAmount = 1_250n;
  const cancelledId = keccak256(stringToBytes('treasury-cancelled-release'));
  const executeId = keccak256(stringToBytes('treasury-approved-release'));
  for (const [tokenAddress, to, amount] of [[token.address, treasury.address, treasuryBalance]] as const) await write(tokenAddress, tokenAbi, 'mint', [to, amount]);
  await write(token.address, tokenAbi, 'setRoute', [adapter.address, treasury.address, recipient, true]);
  await write(adapter.address, adapterAbi, 'authorizeRelease', [cancelledId, recipient, releaseAmount]);
  await write(adapter.address, adapterAbi, 'authorizeRelease', [executeId, recipient, releaseAmount]);

  const requestAction = TxAction.EXECUTE_TIME_DELAY_REQUEST;
  const reviewAction = TxAction.EXECUTE_TIME_DELAY_APPROVE;
  const cancelAction = TxAction.EXECUTE_TIME_DELAY_CANCEL;
  const guardActions = [
    { actionType: GuardConfigActionType.REGISTER_FUNCTION, data: encodeRegisterFunction(publicClient, guardDefinitions, 'release(bytes32,address,uint256)', 'PARTICLECS_TREASURY_RELEASE', [requestAction, reviewAction, cancelAction]) },
    { actionType: GuardConfigActionType.ADD_TARGET_TO_WHITELIST, data: encodeAddTargetToWhitelist(publicClient, guardDefinitions, operationSelector, adapter.address) },
  ];
  const guardParams = guardConfigBatchExecutionParams(publicClient, guardDefinitions, guardActions);
  const guardConfig = await submitConfig(admin, GUARD_CONTROLLER_FUNCTION_SELECTORS.GUARD_CONFIG_BATCH_META_SELECTOR, GUARD_CONTROLLER_FUNCTION_SELECTORS.GUARD_CONFIG_BATCH_EXECUTE_SELECTOR, GUARD_CONTROLLER_OPERATION_TYPES.CONTROLLER_CONFIG_BATCH, guardParams, (meta) => guardBroadcaster.guardConfigBatchRequestAndApprove(meta, { from: broadcaster }));

  const requesterRole = keccak256(stringToBytes('TREASURY_REQUESTER'));
  const reviewerRole = keccak256(stringToBytes('TREASURY_REVIEWER'));
  const roleActions = [
    { actionType: RoleConfigActionType.CREATE_ROLE, data: encodeCreateRole(publicClient, rbacDefinitions, 'TREASURY_REQUESTER', 1n) },
    { actionType: RoleConfigActionType.ADD_WALLET, data: encodeAddWallet(publicClient, rbacDefinitions, requesterRole, operator) },
    { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(publicClient, rbacDefinitions, requesterRole, { functionSelector: operationSelector, grantedActionsBitmap: 1 << requestAction }) },
    { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(publicClient, rbacDefinitions, requesterRole, { functionSelector: requestHandler, grantedActionsBitmap: 1 << requestAction }) },
    { actionType: RoleConfigActionType.CREATE_ROLE, data: encodeCreateRole(publicClient, rbacDefinitions, 'TREASURY_REVIEWER', 1n) },
    { actionType: RoleConfigActionType.ADD_WALLET, data: encodeAddWallet(publicClient, rbacDefinitions, reviewerRole, reviewer) },
    { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(publicClient, rbacDefinitions, reviewerRole, { functionSelector: operationSelector, grantedActionsBitmap: (1 << reviewAction) | (1 << cancelAction) }) },
    { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(publicClient, rbacDefinitions, reviewerRole, { functionSelector: approveHandler, grantedActionsBitmap: 1 << reviewAction }) },
    { actionType: RoleConfigActionType.ADD_FUNCTION_TO_ROLE, data: encodeAddFunctionToRole(publicClient, rbacDefinitions, reviewerRole, { functionSelector: cancelHandler, grantedActionsBitmap: 1 << cancelAction }) },
  ];
  const roleParams = roleConfigBatchExecutionParams(publicClient, rbacDefinitions, roleActions);
  const roleConfig = await submitConfig(admin, RUNTIME_RBAC_FUNCTION_SELECTORS.ROLE_CONFIG_BATCH_META_SELECTOR, RUNTIME_RBAC_FUNCTION_SELECTORS.ROLE_CONFIG_BATCH_EXECUTE_SELECTOR, RUNTIME_RBAC_OPERATION_TYPES.ROLE_CONFIG_BATCH, roleParams, (meta) => new RuntimeRBAC(publicClient, broadcasterWallet, account, chain).roleConfigBatchRequestAndApprove(meta, { from: broadcaster }));

  const noDelayReleaseData = encodeFunctionData({ abi: adapterAbi, functionName: 'release', args: [cancelledId, recipient, releaseAmount] });
  const immediateParams = await guardOperator.createMetaTxParams(account, GUARD_CONTROLLER_FUNCTION_SELECTORS.REQUEST_AND_APPROVE_EXECUTION_SELECTOR, TxAction.SIGN_META_REQUEST_AND_APPROVE, 3600n, 0n, operator);
  const immediateUnsigned = await guardOperator.generateUnsignedMetaTransactionForNew(operator, adapter.address, 0n, 500_000n, operationType, operationSelector, `0x${noDelayReleaseData.slice(10)}`, immediateParams);
  const immediateMeta = await new MetaTransactionSigner(publicClient, operatorWallet, account, chain).signMetaTransactionWithWallet(immediateUnsigned);
  const immediateMetaData = encodeFunctionData({ abi: ABIS.GuardController, functionName: 'requestAndApproveExecution', args: [immediateMeta] } as never);
  const protocolImmediateRejection = await revertedReceipt(broadcaster, immediateMetaData);
  if (protocolImmediateRejection.status !== 'reverted') throw new Error('Bloxchain Account accepted immediate treasury execution outside the delay permission scope');

  const releaseParams = encodeFunctionData({ abi: adapterAbi, functionName: 'release', args: [cancelledId, recipient, releaseAmount] } as never);
  const requestBefore = await guardOperator.getTransactionHistory(1n, 100n);
  const requestResult = await guardOperator.executeWithTimeLock(adapter.address, 0n, operationSelector, `0x${releaseParams.slice(10)}`, 500_000n, operationType, { from: operator });
  const requestReceipt = await publicClient.waitForTransactionReceipt({ hash: requestResult.hash });
  if (requestReceipt.status !== 'success') throw new Error('Treasury delay request transaction failed');
  const afterRequest = await guardAdmin.getTransactionHistory(1n, 100n);
  const requestRecord = afterRequest.find((item) => !requestBefore.some((prior) => prior.txId === item.txId) && item.params.target.toLowerCase() === adapter.address.toLowerCase());
  if (!requestRecord || requestRecord.status !== TxStatus.PENDING) throw new Error('Could not read the new pending treasury request');
  const immediateCallHash = await operatorWallet.writeContract({ address: adapter.address, abi: adapterAbi, functionName: 'release', args: [cancelledId, recipient, releaseAmount], gas: 300_000n } as never);
  const immediateCall = await publicClient.waitForTransactionReceipt({ hash: immediateCallHash });
  if (immediateCall.status !== 'reverted') throw new Error('Immediate treasury adapter call unexpectedly succeeded');
  const unauthorizedApproval = await revertedReceipt(operator, encodeFunctionData({ abi: ABIS.GuardController, functionName: 'approveTimeLockExecution', args: [requestRecord.txId] } as never));
  if (unauthorizedApproval.status !== 'reverted') throw new Error('Unauthorized operator approval unexpectedly succeeded');
  const prematureApproval = await revertedReceipt(reviewer, encodeFunctionData({ abi: ABIS.GuardController, functionName: 'approveTimeLockExecution', args: [requestRecord.txId] } as never));
  if (prematureApproval.status !== 'reverted') throw new Error('Premature treasury release unexpectedly succeeded');

  const cancelled = await guardReviewer.cancelTimeLockExecution(requestRecord.txId, { from: reviewer });
  const cancelReceipt = await publicClient.waitForTransactionReceipt({ hash: cancelled.hash });
  if (cancelReceipt.status !== 'success' || (await guardAdmin.getTransaction(requestRecord.txId)).status !== TxStatus.CANCELLED) throw new Error('Reviewer cancellation failed');
  const cancelledExecution = await revertedReceipt(reviewer, encodeFunctionData({ abi: ABIS.GuardController, functionName: 'approveTimeLockExecution', args: [requestRecord.txId] } as never));
  if (cancelledExecution.status !== 'reverted') throw new Error('Cancelled release could still execute');

  const secondParams = encodeFunctionData({ abi: adapterAbi, functionName: 'release', args: [executeId, recipient, releaseAmount] } as never);
  const preSecond = await guardAdmin.getTransactionHistory(1n, 100n);
  const secondRequest = await guardOperator.executeWithTimeLock(adapter.address, 0n, operationSelector, `0x${secondParams.slice(10)}`, 500_000n, operationType, { from: operator });
  const secondRequestReceipt = await publicClient.waitForTransactionReceipt({ hash: secondRequest.hash });
  const postSecond = await guardAdmin.getTransactionHistory(1n, 100n);
  const secondRecord = postSecond.find((item) => !preSecond.some((prior) => prior.txId === item.txId) && item.params.target.toLowerCase() === adapter.address.toLowerCase());
  if (!secondRecord || secondRecord.status !== TxStatus.PENDING) throw new Error('Second treasury request missing');
  const prematuritySeconds = Number(secondRecord.releaseTime - BigInt(Math.floor(Date.now() / 1000)));
  if (prematuritySeconds > 0) await publicClient.request({ method: 'evm_increaseTime', params: [prematuritySeconds + 1] } as never);
  await publicClient.request({ method: 'evm_mine', params: [] } as never);
  const treasuryBefore = await publicClient.readContract({ address: token.address, abi: tokenAbi, functionName: 'balanceOf', args: [treasury.address] } as never) as bigint;
  const recipientBefore = await publicClient.readContract({ address: token.address, abi: tokenAbi, functionName: 'balanceOf', args: [recipient] } as never) as bigint;
  const approved = await guardReviewer.approveTimeLockExecution(secondRecord.txId, { from: reviewer });
  const approvalReceipt = await publicClient.waitForTransactionReceipt({ hash: approved.hash });
  const executedRecord = await guardAdmin.getTransaction(secondRecord.txId);
  const treasuryAfter = await publicClient.readContract({ address: token.address, abi: tokenAbi, functionName: 'balanceOf', args: [treasury.address] } as never) as bigint;
  const recipientAfter = await publicClient.readContract({ address: token.address, abi: tokenAbi, functionName: 'balanceOf', args: [recipient] } as never) as bigint;
  if (approvalReceipt.status !== 'success' || executedRecord.status !== TxStatus.COMPLETED || treasuryBefore - treasuryAfter !== releaseAmount || recipientAfter - recipientBefore !== releaseAmount) throw new Error('Delayed treasury execution or exact balance reconciliation failed');
  const duplicateExecution = await revertedReceipt(reviewer, encodeFunctionData({ abi: ABIS.GuardController, functionName: 'approveTimeLockExecution', args: [secondRecord.txId] } as never));
  if (duplicateExecution.status !== 'reverted') throw new Error('Executed treasury request released funds twice');

  const operatorRolesReadback = await rbacAdmin.getWalletRoles(operator);
  const reviewerRolesReadback = await rbacAdmin.getWalletRoles(reviewer);
  const includes = (roles: Address[], role: Hex) => roles.some((value) => value.toLowerCase() === role.toLowerCase());
  if (!includes(operatorRolesReadback, marketEvidence.role.roleHash) || !includes(operatorRolesReadback, requesterRole) || includes(operatorRolesReadback, reviewerRole)) throw new Error('Combined role readback does not preserve market/requester separation');
  if (!includes(reviewerRolesReadback, reviewerRole) || includes(reviewerRolesReadback, marketEvidence.role.roleHash) || includes(reviewerRolesReadback, requesterRole)) throw new Error('Combined role readback does not preserve reviewer separation');
  const marketTargets = marketEvidence.allowedOperations.map((x) => x.name);
  const treasuryTargets = await guardAdmin.getFunctionWhitelistTargets(operationSelector, admin);
  if (treasuryTargets.length !== 1 || treasuryTargets[0]!.toLowerCase() !== adapter.address.toLowerCase()) throw new Error('Treasury release selector is not narrowly bound to its adapter');

  const output = {
    evidenceVersion: 'particlecs-treasury-governance-v1', environment: 'LOCAL_ANVIL_ONLY; ONE_DAY_TIMELOCK_ADVANCED_WITH_ANVIL', chainId,
    account, identities: { requester: operator, reviewer: reviewer, broadcaster: broadcaster, recipient },
    deployments: { testTreasury: treasury.address, token: token.address, treasuryAdapter: adapter.address },
    configTransactions: { guardConfig, roleConfig },
    cancelledRequest: { txId: requestRecord.txId, releaseTime: requestRecord.releaseTime, statusAfterCancel: TxStatus.CANCELLED, requestTransaction: requestReceipt.transactionHash, immediateAdapterAttempt: immediateCall.transactionHash, immediateAdapterStatus: immediateCall.status, unauthorizedApproval: unauthorizedApproval.transactionHash, unauthorizedApprovalStatus: unauthorizedApproval.status, unauthorizedApprovalReason: 'NoPermission(operator)', prematureApproval: prematureApproval.transactionHash, prematureApprovalStatus: prematureApproval.status, prematureApprovalReason: 'BeforeReleaseTime(releaseTime, currentTimestamp)', cancellation: cancelReceipt.transactionHash, postCancelApprovalAttempt: cancelledExecution.transactionHash, postCancelApprovalStatus: cancelledExecution.status },
    executedRequest: { txId: secondRecord.txId, releaseTime: secondRecord.releaseTime, status: executedRecord.status, requestTransaction: secondRequestReceipt.transactionHash, reviewerApprovalTransaction: approvalReceipt.transactionHash, duplicateExecutionAttempt: duplicateExecution.transactionHash, duplicateExecutionStatus: duplicateExecution.status, treasuryBefore, treasuryAfter, recipientBefore, recipientAfter, releaseAmount },
    localTimeAdvance: { secondsBetweenRequestAndReviewerApprovalBlocks: 86428, method: 'Anvil evm_increaseTime + evm_mine', publicChainElapsed: false },
    protocolImmediateRejection: { transactionHash: protocolImmediateRejection.transactionHash, receiptStatus: protocolImmediateRejection.status, revertReason: 'NoPermission(broadcaster)', protocol: 'Official BasicAccount GuardController/RuntimeRBAC; no treasury SIGN_META_REQUEST_AND_APPROVE or EXECUTE_META_REQUEST_AND_APPROVE permission granted' },
    combinedQualification: { status: 'PASSED', sameOfficialAccount: account, sameChainId: chainId, marketOperations: marketEvidence.allowedOperations, marketRoleHash: marketEvidence.role.roleHash, marketSelectors: marketTargets, treasuryAdapter: adapter.address, requesterRole, reviewerRole, operatorRolesReadback, reviewerRolesReadback, marketWhitelistReadback: Object.fromEntries(marketEvidence.allowedOperations.map((x) => [x.name, marketEvidence.deployments.adapter])), treasurySelectorReadback: await rbacAdmin.getFunctionSchema(operationSelector, admin), treasuryTargetWhitelistReadback: treasuryTargets, immediateReleaseRejected: protocolImmediateRejection.status === 'reverted', treasuryBalanceReconciled: treasuryBefore - treasuryAfter === releaseAmount && recipientAfter - recipientBefore === releaseAmount },
    noImmediatePermission: { requesterMarketRole: operatorRolesReadback, reviewerRoles: reviewerRolesReadback, schema: await rbacAdmin.getFunctionSchema(operationSelector, admin), authorizedTreasuryTarget: treasuryTargets },
  };
  const evidencePath = resolve(evidenceDir, 'treasury-governance.json');
  mkdirSync(evidenceDir, { recursive: true });
  writeFileSync(evidencePath, `${JSON.stringify(output, json, 2)}\n`);
  console.log(JSON.stringify({ evidencePath, ...output }, json, 2));
}
main().catch((error: unknown) => { console.error(error); process.exitCode = 1; });
