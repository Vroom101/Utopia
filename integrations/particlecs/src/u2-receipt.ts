import { ABIS, TxAction } from '@bloxchain/sdk';
import { decodeEventLog, decodeFunctionData, hashTypedData, keccak256, stringToHex, toFunctionSelector } from 'viem';
import { authorizationTypedData, type CustodianOp } from './canonical-authorization.js';
import type { Abi, Address, Hex, TransactionReceipt } from 'viem';

export const u2Directions = ['buyRaw', 'sellRaw', 'buyPart', 'sellPart'] as const;
export type U2Direction = typeof u2Directions[number];

export type U2ReceiptRow = {
  transactionHash: Hex; blockHash: Hex; blockNumber: string;
  account: Address; operator: Address; broadcaster: Address; target: Address; accountSelector: Hex;
  attemptId: Hex; bindingDigest: Hex; logicalKey: Hex; payloadCommitment: Hex;
  seat: number; seatCustodyAddress: Address; direction: U2Direction;
  ordinal: string; amountIn: string; amountOut: string;
  signerEpoch?: string; authorizationDigest?: Hex; engineSignature?: Hex;
  accountMetaDigest?: Hex; accountSignerNonce?: string;
};

export type U2ReceiptScope = {
  chainId: number; attemptId: Hex; bindingDigest: Hex;
  adapter: Address; vault: Address; hook: Address; seats: Address[];
  account: Address; operator: Address; broadcaster: Address; seat: number;
};

type Outcome = {
  txId: string | bigint; statusName: string; address?: string;
  requester?: string; target?: string; functionHash: string; operationType?: string;
};
type Fields = Record<string, string | number | bigint>;

function equal(actual: unknown, expected: string | number | bigint, name: string) {
  if (String(actual).toLowerCase() !== String(expected).toLowerCase()) throw new Error(`U2 receipt mismatch: ${name}`);
}

function event(receipt: TransactionReceipt, abi: Abi, emitter: Address, name: string): Fields & { logIndex: number } {
  const matches = receipt.logs.flatMap((log): (Fields & { logIndex: number })[] => {
    if (log.address.toLowerCase() !== emitter.toLowerCase()) return [];
    try {
      const decoded = decodeEventLog({ abi, data: log.data, topics: log.topics, eventName: name, strict: true });
      if (decoded.eventName !== name) return [];
      return [{ ...decoded.args as unknown as Fields, logIndex: log.logIndex }];
    } catch {
      return [];
    }
  });
  if (matches.length !== 1) throw new Error(`Expected exactly one ${name} event from configured emitter`);
  return matches[0]!;
}

export function verifyU2Receipt(
  row: U2ReceiptRow,
  scope: U2ReceiptScope,
  receipt: TransactionReceipt,
  tx: { hash: Hex; from: Address; to: Address | null; input: Hex; blockHash: Hex | null },
  canonicalBlockHash: Hex,
  outcomes: readonly Outcome[],
  abis: { adapter: Abi; custodian: Abi; hook: Abi },
) {
  if (receipt.status !== 'success') throw new Error('U2 outer transaction failed');
  equal(row.attemptId, scope.attemptId, 'attempt');
  equal(row.bindingDigest, scope.bindingDigest, 'binding');
  equal(row.target, scope.adapter, 'target');
  equal(row.account, scope.account, 'Account');
  equal(row.operator, scope.operator, 'operator');
  equal(row.broadcaster, scope.broadcaster, 'broadcaster');
  equal(row.seat, scope.seat, 'associated Seat');
  equal(scope.seats[row.seat], row.seatCustodyAddress, 'custody Seat');
  equal(receipt.transactionHash, row.transactionHash, 'receipt transaction');
  equal(tx.hash, row.transactionHash, 'outer transaction');
  equal(receipt.blockNumber, row.blockNumber, 'block number');
  equal(receipt.blockHash, row.blockHash, 'receipt block');
  equal(tx.blockHash, row.blockHash, 'transaction block');
  equal(canonicalBlockHash, row.blockHash, 'canonical block');
  equal(tx.from, scope.broadcaster, 'outer sender');
  equal(receipt.from, scope.broadcaster, 'receipt sender');
  equal(tx.to, scope.account, 'outer destination');
  equal(receipt.to, scope.account, 'receipt destination');

  const selector = abis.adapter.find((item) => item.type === 'function' && item.name === row.direction);
  const directionIndex = u2Directions.indexOf(row.direction);
  if (!selector || selector.type !== 'function' || directionIndex < 0) throw new Error('Unexpected U2 market direction');
  equal(row.accountSelector, toFunctionSelector(selector), 'direction selector');
  const outer = decodeFunctionData({ abi: ABIS.GuardController, data: tx.input });
  if (outer.functionName !== 'requestAndApproveExecution') throw new Error('Unexpected Account handler');
  const meta = outer.args?.[0] as {
    params: { signer: Address; chainId: bigint; handlerContract: Address; handlerSelector: Hex; action: number; nonce: bigint };
    message: Hex;
    txRecord: { txId: bigint; params: { requester: Address; target: Address; executionSelector: Hex; executionParams: Hex; operationType: Hex; value: bigint } };
  };
  const call = meta.txRecord.params;
  const operationType = keccak256(stringToHex(`PARTICLECS_U2_${row.direction.toUpperCase()}`));
  equal(meta.params.chainId, scope.chainId, 'meta transaction chain');
  equal(meta.params.handlerContract, scope.account, 'meta handler account');
  equal(meta.params.handlerSelector, tx.input.slice(0, 10), 'meta handler selector');
  equal(meta.params.action, TxAction.SIGN_META_REQUEST_AND_APPROVE, 'meta action');
  equal(meta.params.signer, scope.operator, 'meta signer');
  equal(call.requester, scope.operator, 'signed requester');
  equal(call.target, scope.adapter, 'signed target');
  equal(call.executionSelector, row.accountSelector, 'signed selector');
  equal(call.operationType, operationType, 'signed operation type');
  equal(call.value, 0n, 'signed call value');
  const inner = decodeFunctionData({ abi: [selector], data: `${call.executionSelector}${call.executionParams.slice(2)}` });
  const canonical = selector.inputs[2]?.type === 'uint64';
  const args = inner.args as readonly unknown[];
  const [attempt, digest] = args as [Hex, Hex];
  const operation = args[canonical ? 3 : 2] as CustodianOp;
  equal(attempt, scope.attemptId, 'signed attempt');
  equal(digest, scope.bindingDigest, 'signed binding');
  equal(operation.ordinal, row.ordinal, 'signed ordinal');
  equal(operation.expectedAmountIn, row.amountIn, 'signed input');
  equal(operation.expectedAmountOut, row.amountOut, 'signed output');
  equal(operation.swap.seat, row.seat, 'signed Seat');
  equal(operation.swap.logicalKey, row.logicalKey, 'signed logical key');
  equal(operation.swap.payloadCommitment, row.payloadCommitment, 'signed payload');

  if (outcomes.length !== 1 || outcomes[0]?.statusName !== 'COMPLETED') throw new Error('Expected one completed Account outcome');
  const outcome = outcomes[0];
  equal(outcome.address, scope.account, 'outcome Account');
  equal(outcome.requester, scope.operator, 'outcome requester');
  equal(outcome.target, scope.adapter, 'outcome target');
  equal(outcome.functionHash, row.accountSelector, 'outcome selector');
  equal(outcome.operationType, operationType, 'outcome operation type');

  const governed = event(receipt, abis.adapter, scope.adapter, 'GovernedOperation');
  const settled = event(receipt, abis.custodian, scope.vault, 'Settled');
  const hooked = event(receipt, abis.hook, scope.hook, 'OperationSettled');
  for (const item of [governed, settled, hooked]) {
    for (const field of ['logicalKey', 'payloadCommitment', 'seat', 'amountIn', 'amountOut'] as const) {
      equal(item[field], row[field], field);
    }
  }
  equal(settled.ordinal, row.ordinal, 'custodian ordinal');
  equal(hooked.turn, operation.swap.turn, 'hook turn');
  equal(hooked.intentIndex, operation.swap.intentIndex, 'hook intent index');
  equal(governed.ordinal, row.ordinal, 'adapter ordinal');
  equal(governed.account, scope.account, 'adapter Account');
  equal(governed.operator, scope.operator, 'adapter operator');
  equal(governed.bindingDigest, scope.bindingDigest, 'adapter binding');
  equal(governed.attemptId, scope.attemptId, 'adapter attempt');
  equal(governed.direction, directionIndex, 'adapter direction');
  let engineAuthorization: { epoch: bigint; signature: Hex; digest: Hex } | undefined;
  if (canonical) {
    const epoch = args[2] as bigint;
    const signature = args[4] as Hex;
    const authorizationDigest = hashTypedData(authorizationTypedData(scope.chainId, scope.adapter, {
      attemptId: attempt, bindingDigest: digest, governedAccount: scope.account, seat: operation.swap.seat, signerEpoch: epoch, op: operation,
    }));
    equal(governed.signerEpoch, epoch, 'adapter signer epoch');
    equal(governed.authorizationDigest, authorizationDigest, 'adapter authorization digest');
    equal(row.signerEpoch, epoch, 'recorded signer epoch');
    equal(row.authorizationDigest, authorizationDigest, 'recorded authorization digest');
    equal(row.engineSignature, signature, 'recorded Engine signature');
    equal(row.accountMetaDigest, meta.message, 'recorded Account meta digest');
    equal(row.accountSignerNonce, meta.params.nonce, 'recorded Account signer nonce');
    equal(meta.txRecord.txId, 0n, 'new Account txId');
    engineAuthorization = { epoch, signature, digest: authorizationDigest };
  }

  return { transactionHash: receipt.transactionHash, blockNumber: receipt.blockNumber, blockHash: canonicalBlockHash,
    gasUsed: receipt.gasUsed, accountOutcome: outcome, governedOperation: governed, engineAuthorization,
    settlementEvent: settled, operationSettledEvent: hooked, sameTransaction: true };
}
