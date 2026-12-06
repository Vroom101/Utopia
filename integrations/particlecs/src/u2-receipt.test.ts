import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { ABIS, TxAction } from '@bloxchain/sdk';
import { encodeAbiParameters, encodeEventTopics, encodeFunctionData, keccak256, parseAbi, stringToHex, toFunctionSelector, zeroAddress, zeroHash } from 'viem';
import type { Abi, AbiEvent, Address, Hex, TransactionReceipt } from 'viem';
import { verifyU2Receipt, type U2ReceiptRow, type U2ReceiptScope } from './u2-receipt.js';
import { configurationOnlyU2Status } from './u2-configuration-status.js';

const address = (i: number) => ('0x' + i.toString(16).padStart(40, '0')) as Address;
const hash = (i: number) => ('0x' + i.toString(16).padStart(64, '0')) as Hex;
const adapter = JSON.parse(readFileSync(new URL('../../../docs/integrations/particlecs/authorization-abi.provisional.json', import.meta.url), 'utf8')).GovernedU2MarketAdapter as Abi;
const custodian = parseAbi(['event Settled(bytes32 indexed logicalKey, bytes32 indexed payloadCommitment, uint64 indexed ordinal, uint8 seat, address tokenIn, uint256 amountIn, address tokenOut, uint256 amountOut)']);
const hook = parseAbi(['event OperationSettled(bytes32 indexed logicalKey, bytes32 indexed payloadCommitment, uint32 indexed turn, uint8 seat, uint32 intentIndex, uint256 amountIn, uint256 amountOut)']);

function fixture() {
  const scope: U2ReceiptScope = { chainId: 31337, attemptId: hash(10), bindingDigest: hash(11), account: address(1),
    operator: address(2), broadcaster: address(3), adapter: address(4), vault: address(5), hook: address(6), seats: [address(7)], seat: 0 };
  const fn = adapter.find((entry) => entry.type === 'function' && entry.name === 'buyRaw')!;
  assert.equal(fn.type, 'function');
  const selector = toFunctionSelector(fn);
  const operationType = keccak256(stringToHex('PARTICLECS_U2_BUYRAW'));
  const row: U2ReceiptRow = { ...scope, seatCustodyAddress: scope.seats[0]!, target: scope.adapter, accountSelector: selector,
    direction: 'buyRaw', transactionHash: hash(20), blockHash: hash(21), blockNumber: '7',
    logicalKey: hash(12), payloadCommitment: hash(13), ordinal: '1', amountIn: '100', amountOut: '5' };
  const operation = {
    swap: { key: { currency0: address(8), currency1: address(9), fee: 0, tickSpacing: 1, hooks: scope.hook },
      turn: 1, seat: 0, intentIndex: 2, logicalKey: row.logicalKey, payloadCommitment: row.payloadCommitment,
      zeroForOne: true, amountSpecified: -100n, minOut: 5n },
    expectedPrevQty: 100n, expectedPrevMgc: 1_000n, expectedAmountIn: 100n, expectedAmountOut: 5n, ordinal: 1n, deadlineBlock: 20n,
  };
  const inner = encodeFunctionData({ abi: adapter, functionName: 'buyRaw', args: [scope.attemptId, scope.bindingDigest, operation, 20n, '0x11'] });
  const handler = ABIS.GuardController.find((entry) => entry.type === 'function' && entry.name === 'requestAndApproveExecution')!;
  assert.equal(handler.type, 'function');
  const meta = {
    txRecord: {
      txId: 0n, releaseTime: 0n, status: 0, message: zeroHash, resultHash: zeroHash,
      params: { requester: scope.operator, target: scope.adapter, value: 0n, gasLimit: 1_000_000n, operationType,
        executionSelector: selector, executionParams: ('0x' + inner.slice(10)) as Hex },
      payment: { recipient: zeroAddress, nativeTokenAmount: 0n, erc20TokenAddress: zeroAddress, erc20TokenAmount: 0n },
    },
    params: { chainId: 31337n, nonce: 0n, handlerContract: scope.account, handlerSelector: toFunctionSelector(handler),
      action: TxAction.SIGN_META_REQUEST_AND_APPROVE, deadline: 100n, maxGasPrice: 0n, signer: scope.operator },
    data: '0x', message: zeroHash, signature: '0x11',
  };
  const calldata = () => encodeFunctionData({ abi: ABIS.GuardController, functionName: 'requestAndApproveExecution', args: [meta] });
  const tx = { hash: row.transactionHash, blockHash: row.blockHash, from: scope.broadcaster, to: scope.account, input: calldata() };
  const events = { logicalKey: row.logicalKey, payloadCommitment: row.payloadCommitment, seat: 0, amountIn: 100n, amountOut: 5n };
  const log = (abi: Abi, name: string, address: Address, values: Record<string, unknown>, logIndex: number) => {
    const item = abi.find((entry): entry is AbiEvent => entry.type === 'event' && entry.name === name)!;
    const nonIndexed = item.inputs.filter((input) => !input.indexed);
    return { address, logIndex, topics: encodeEventTopics({ abi: [item], eventName: name, args: values }),
      data: encodeAbiParameters(nonIndexed, nonIndexed.map((input) => values[input.name!])) };
  };
  const receipt = {
    status: 'success', transactionHash: row.transactionHash, blockHash: row.blockHash, blockNumber: 7n, from: tx.from, to: tx.to, gasUsed: 42n,
    logs: [
      log(custodian, 'Settled', scope.vault, { ...events, ordinal: 1n, tokenIn: address(8), tokenOut: address(9) }, 0),
      log(hook, 'OperationSettled', scope.hook, { ...events, turn: 1, intentIndex: 2 }, 1),
      log(adapter, 'GovernedOperation', scope.adapter, { ...events, ...scope, ordinal: 1n, direction: 0 }, 2),
    ],
  } as TransactionReceipt;
  const outcomes = [{ txId: '1', statusName: 'COMPLETED', address: scope.account, requester: scope.operator, target: scope.adapter, functionHash: selector, operationType }];
  const check = () => verifyU2Receipt(row, scope, receipt, tx, hash(21), outcomes, { adapter, custodian, hook });
  return { row, scope, tx, receipt, outcomes, meta, calldata, check };
}

test('configuration of the first or any subsequent Agent never grants execution qualification', () => {
  for (const _ of Array.from({ length: 6 })) {
    assert.deepEqual(configurationOnlyU2Status(), { status: 'CONFIGURED_ONLY_OPERATION_SUITE_PENDING', completedPositiveDirections: 0 });
  }
});

test('matching Account calldata, outcome and all three market events are accepted', () => {
  assert.equal(fixture().check().governedOperation.logIndex, 2);
});

test('real-looking settlement cannot be attributed to a different broadcaster, Account or operator', () => {
  for (const field of ['broadcaster', 'account', 'operator', 'target'] as const) {
    const f = fixture();
    f.row[field] = address(99);
    assert.throws(f.check, /U2 receipt mismatch/);
  }
  const f = fixture();
  f.tx.from = address(99);
  assert.throws(f.check, /outer sender/);
});

test('wrong signed target, selector or requester cannot pass with matching U2 events', () => {
  const substitutions = { target: address(99), executionSelector: '0x12345678' as Hex, requester: address(99) };
  for (const field of ['target', 'executionSelector', 'requester'] as const) {
    const f = fixture();
    f.meta.txRecord.params[field] = substitutions[field];
    f.tx.input = f.calldata();
    assert.throws(f.check, /signed (target|selector|requester)/);
  }
});

test('missing, spoofed or duplicate adapter events do not qualify a settlement', () => {
  const missing = fixture();
  missing.receipt.logs.pop();
  assert.throws(missing.check, /exactly one GovernedOperation/);
  const spoofed = fixture();
  spoofed.receipt.logs[2]!.address = address(99);
  assert.throws(spoofed.check, /exactly one GovernedOperation/);
  const duplicate = fixture();
  duplicate.receipt.logs.push(duplicate.receipt.logs[2]!);
  assert.throws(duplicate.check, /exactly one GovernedOperation/);
});

test('outer success cannot qualify failed or mismatched Account outcomes', () => {
  const failed = fixture();
  failed.outcomes[0]!.statusName = 'FAILED';
  assert.throws(failed.check, /completed Account outcome/);
  const wrong = fixture();
  wrong.outcomes[0]!.target = address(99);
  assert.throws(wrong.check, /outcome target/);
});
