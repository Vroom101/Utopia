import { ABIS, GuardController, GUARD_CONTROLLER_FUNCTION_SELECTORS, MetaTransactionSigner, TxAction } from '@bloxchain/sdk';
import { relative, resolve } from 'node:path';
import { encodeFunctionData, hashDomain, hashStruct, hashTypedData, keccak256, stringToHex, toFunctionSelector } from 'viem';
import type { Abi, Address, Hex, LocalAccount, TransactionSerializableEIP1559, TransactionSerializedEIP1559, TypedData } from 'viem';

const fields = (definition: string) => definition.split(',').map((entry) => {
  const [type, name] = entry.split(' ') as [string, string];
  return { name, type };
});
export const operationTypes = {
  PoolKey: fields('address currency0,address currency1,uint24 fee,int24 tickSpacing,address hooks'),
  OperationSwap: fields('PoolKey key,uint32 turn,uint8 seat,uint32 intentIndex,bytes32 logicalKey,bytes32 payloadCommitment,bool zeroForOne,int256 amountSpecified,uint256 minOut'),
  CustodianOp: fields('OperationSwap swap,uint256 expectedPrevQty,uint256 expectedPrevMgc,uint256 expectedAmountIn,uint256 expectedAmountOut,uint64 deadlineBlock,uint64 ordinal'),
  EngineSwapAuthorizationV1: fields('bytes32 attemptId,bytes32 bindingDigest,address governedAccount,uint8 seat,uint64 signerEpoch,CustodianOp op'),
} satisfies TypedData;

export const requestTypes = {
  PoolKey: operationTypes.PoolKey,
  OperationSwap: operationTypes.OperationSwap,
  EngineSwapRequestV1: fields('bytes32 attemptId,bytes32 bindingDigest,address governedAccount,uint8 seat,OperationSwap swap,uint256 expectedPrevQty,uint256 expectedPrevMgc,uint256 expectedAmountIn,uint256 expectedAmountOut,uint64 ordinal'),
} satisfies TypedData;

export const authorizationDomainTypes = {
  EIP712Domain: [{ name: 'name', type: 'string' }, { name: 'version', type: 'string' },
    { name: 'chainId', type: 'uint256' }, { name: 'verifyingContract', type: 'address' }],
} as const satisfies TypedData;

export type CustodianOp = {
  swap: { key: { currency0: Address; currency1: Address; fee: number; tickSpacing: number; hooks: Address };
    turn: number; seat: number; intentIndex: number; logicalKey: Hex; payloadCommitment: Hex;
    zeroForOne: boolean; amountSpecified: bigint; minOut: bigint };
  expectedPrevQty: bigint; expectedPrevMgc: bigint; expectedAmountIn: bigint; expectedAmountOut: bigint;
  deadlineBlock: bigint; ordinal: bigint;
};
export type EngineAuthorization = {
  attemptId: Hex; bindingDigest: Hex; governedAccount: Address; seat: number; signerEpoch: bigint; op: CustodianOp;
};
export type Direction = 'buyRaw' | 'sellRaw' | 'buyPart' | 'sellPart';

export function canonicalEvidenceDirectory(root: string, configured: string | undefined): string {
  if (!configured) throw new Error('Set PARTICLECS_EVIDENCE_DIR to a fresh canonical run directory');
  const result = resolve(configured);
  const evidenceRoot = resolve(root, 'evidence/particlecs');
  const subpath = relative(evidenceRoot, result).replaceAll('\\','/').toLowerCase();
  if (!subpath || /^(sprint-six|remediation)(\/|$)/.test(subpath)) {
    throw new Error('Canonical qualification may not overwrite historical ParticleCS evidence');
  }
  return result;
}

export function authorizationTypedData(chainId: number, adapter: Address, message: EngineAuthorization) {
  return {
    domain: { name: 'UtopiaEngineAuthorization', version: '1', chainId, verifyingContract: adapter },
    types: operationTypes, primaryType: 'EngineSwapAuthorizationV1' as const, message,
  };
}

export function requestDigest(auth: EngineAuthorization): Hex {
  const { attemptId, bindingDigest, governedAccount, seat, op } = auth;
  const { swap, expectedPrevQty, expectedPrevMgc, expectedAmountIn, expectedAmountOut, ordinal } = op;
  return hashStruct({ types: requestTypes, primaryType: 'EngineSwapRequestV1',
    data: { attemptId, bindingDigest, governedAccount, seat, swap, expectedPrevQty, expectedPrevMgc, expectedAmountIn, expectedAmountOut, ordinal } });
}

export function authorizationHashes(chainId: number, adapter: Address, auth: EngineAuthorization) {
  const { domain } = authorizationTypedData(chainId, adapter, auth);
  return {
    domainSeparator: hashDomain({ domain: { ...domain, chainId: BigInt(domain.chainId) }, types: authorizationDomainTypes }),
    poolKey: hashStruct({ types: operationTypes, primaryType: 'PoolKey', data: auth.op.swap.key }),
    operationSwap: hashStruct({ types: operationTypes, primaryType: 'OperationSwap', data: auth.op.swap }),
    custodianOp: hashStruct({ types: operationTypes, primaryType: 'CustodianOp', data: auth.op }),
    authorization: hashStruct({ types: operationTypes, primaryType: 'EngineSwapAuthorizationV1', data: auth }),
    digest: hashTypedData(authorizationTypedData(chainId, adapter, auth)),
    requestDigest: requestDigest(auth),
  };
}

export function adapterCalldata(abi: Abi, direction: Direction, auth: EngineAuthorization, engineSignature: Hex) {
  return encodeFunctionData({ abi, functionName: direction,
    args: [auth.attemptId, auth.bindingDigest, auth.signerEpoch, auth.op, engineSignature] });
}

export async function prepareAccountCall(args: {
  chainId: number; adapter: Address; abi: Abi; direction: Direction; authorization: EngineAuthorization;
  engineSignature: Hex; operator: Address; guard: GuardController; metaSigner: MetaTransactionSigner; innerGas: bigint;
}) {
  const { adapter, direction, authorization, engineSignature, operator, guard, metaSigner } = args;
  const account = authorization.governedAccount;
  if (authorization.seat !== authorization.op.swap.seat) throw new Error('Authorization Seat mismatch');
  const data = adapterCalldata(args.abi, direction, authorization, engineSignature);
  const selector = data.slice(0, 10) as Hex;
  const params = await guard.createMetaTxParams(account, GUARD_CONTROLLER_FUNCTION_SELECTORS.REQUEST_AND_APPROVE_EXECUTION_SELECTOR,
    TxAction.SIGN_META_REQUEST_AND_APPROVE, 3600n, 0n, operator);
  const unsigned = await guard.generateUnsignedMetaTransactionForNew(operator, adapter, 0n, args.innerGas,
    keccak256(stringToHex('PARTICLECS_U2_' + direction.toUpperCase())), selector, ('0x' + data.slice(10)) as Hex, params);
  if (BigInt(unsigned.txRecord.txId) !== 0n) throw new Error('Expected new-operation Account txId zero');
  const signed = await metaSigner.signMetaTransactionWithWallet(unsigned);
  const accountAbi = ABIS.GuardController.filter((item) => item.type === 'function' && item.name === 'requestAndApproveExecution');
  const handler = accountAbi[0];
  if (handler?.type !== 'function' || toFunctionSelector(handler) !== '0xde0df793') throw new Error('Unexpected official Account handler');
  return { authorization, authorizationDigest: hashTypedData(authorizationTypedData(args.chainId, adapter, authorization)),
    requestDigest: requestDigest(authorization), engineSignature, adapterCalldata: data,
    accountSignerNonce: unsigned.params.nonce, accountMetaDigest: unsigned.message, signedAccountMeta: signed,
    accountCalldata: encodeFunctionData({ abi: accountAbi as Abi, functionName: 'requestAndApproveExecution', args: [signed] }),
  };
}

export async function signPreparedOuter<T extends Pick<Awaited<ReturnType<typeof prepareAccountCall>>, 'authorization' | 'accountCalldata'>>(
  prepared: T, broadcaster: LocalAccount,
  outer: Omit<TransactionSerializableEIP1559, 'to' | 'data' | 'value'>,
) {
  const rawTransaction = await broadcaster.signTransaction({ ...outer, type: 'eip1559', to: prepared.authorization.governedAccount,
    data: prepared.accountCalldata, value: 0n }) as TransactionSerializedEIP1559;
  return { ...prepared, broadcaster: broadcaster.address, rawTransaction, outerTransactionHash: keccak256(rawTransaction) };
}
