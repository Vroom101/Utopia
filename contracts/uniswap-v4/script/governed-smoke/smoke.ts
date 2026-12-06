import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, readFileSync, writeFileSync } from 'node:fs';
import { isAbsolute, resolve } from 'node:path';
import { ENGINE_BLOX_EVENTS_ABI, GuardController, MetaTransactionSigner } from '@bloxchain/sdk';
import {
  createPublicClient, decodeEventLog, decodeFunctionData, decodeFunctionResult, defineChain, encodeAbiParameters, encodeDeployData, getAddress,
  http, keccak256, parseAbi, parseAbiParameters, parseTransaction, recoverAddress, stringToHex, toFunctionSelector,
} from 'viem';
import type { Abi, AbiFunction, Address, Hex, TransactionReceipt } from 'viem';
import { mnemonicToAccount } from 'viem/accounts';
import {
  adapterCalldata, authorizationTypedData, prepareAccountCall, requestDigest, signPreparedOuter, type EngineAuthorization,
} from './canonical-authorization.js';
import { localActors, localWallet } from './local-actors.js';
import { verifyU2Receipt } from './u2-receipt.js';

const rpc = process.env.PARTICLECS_RPC_URL!;
assert.match(rpc, /^http:\/\/127\.0\.0\.1:[1-9]\d{0,4}$/);
const run = process.env.PARTICLECS_EVIDENCE_DIR!;
assert(isAbsolute(run));
const chain = defineChain({ id: 31337, name: 'Governed smoke Anvil',
  nativeCurrency: { name: 'Ether', symbol: 'ETH', decimals: 18 }, rpcUrls: { default: { http: [rpc] } } });
const client = createPublicClient({ chain, transport: http(rpc, { retryCount: 0, fetchOptions: { redirect: 'error' } }) });
assert.match(await client.request({ method: 'web3_clientVersion' } as never), /^anvil\//i);
const actors = await localActors(client, 30);
const wallet = (address: Address) => localWallet(address, chain, rpc);
const read = (file: string) => JSON.parse(readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
const json = (_key: string, value: unknown) => typeof value === 'bigint' ? value.toString() : value;
const save = (name: string, data: unknown) => writeFileSync(resolve(run, name), `${JSON.stringify(data, json, 2)}\n`, { flag: 'wx' });
const sha = (path: string) => createHash('sha256').update(readFileSync(path)).digest('hex');
const sameAddress = (actual: unknown, expected: Address) => assert.equal(getAddress(String(actual)), getAddress(expected));
const artifactPath = (name: string) => `${name}${name === 'DeployU2Attempt' ? '.s' : ''}.sol/${name}.json`;
const artifact = (name: string) => read(resolve('../../contracts/particlecs/out-u2', artifactPath(name)));
const readContract = <T>(address: Address, abi: Abi, functionName: string, args: readonly unknown[], blockNumber?: bigint) =>
  client.readContract({ address, abi, functionName, args, blockNumber } as never) as Promise<T>;
const adapterArtifact = artifact('GovernedU2MarketAdapter');
const adapterAbi: Abi = adapterArtifact.abi;
const authorityArtifact = artifact('DeploymentAuthority');
const authorityAbi: Abi = authorityArtifact.abi;

async function deploy(project: string, plan: string) {
  assert.equal(await client.getBlockNumber({ cacheTime: 0 }), 0n);
  const input = read(resolve(plan, 'deploy-input.json'));
  const fixture = read(resolve(plan, 'deploy-output.json'));
  const planPath = resolve(plan, 'broadcast/DeployU2Attempt.s.sol/31337/run-latest.json');
  const { transactions } = read(planPath);
  const pinnedArtifacts = {} as Record<string, unknown>;
  for (const name of ['GovernedU2MarketAdapter','DeploymentAuthority','AgentCapitalMarketHook',
    'AgentCapitalSwapRouter','SettlementCustodian','AttemptToken','PoolManager','DeployU2Attempt']) {
    const built = artifact(name);
    const sources = Object.entries(built.metadata.sources) as [string, { keccak256: Hex }][];
    let lineEndingsNormalized = 0;
    assert.equal(built.metadata.compiler.version, '0.8.26+commit.8a97fa7a');
    for (const [source, { keccak256: expected }] of sources) {
      const current = isAbsolute(source) ? source : resolve(project, source);
      const bytes = readFileSync(current);
      if (keccak256(bytes) !== expected) {
        // Foundry artifacts can originate from the same Git file with Windows checkout endings.
        const lf = bytes.toString('utf8').replaceAll('\r\n', '\n');
        assert([lf, lf.replaceAll('\n', '\r\n')].some(text => keccak256(stringToHex(text)) === expected),
          `Solidity source changed: ${source}`);
        lineEndingsNormalized++;
      }
    }
    pinnedArtifacts[name] = { sha256: sha(resolve(plan, 'out', artifactPath(name))),
      verifiedSources: sources.length, lineEndingsNormalized };
  }
  assert(Object.keys(adapterArtifact.metadata.sources).some(source => source.endsWith('/particlecs/u2/src/GovernedU2MarketAdapter.sol')));
  const constructor = adapterAbi.find(item => item.type === 'constructor');
  assert.deepEqual(constructor?.inputs.map(item => `${item.type} ${item.name}`),
    ['address owner_', 'address authority_', 'address governanceAuthority_', 'address initialSigner']);
  const marketSelectors = adapterAbi.filter((item): item is AbiFunction => item.type === 'function' && /^(buy|sell)(Raw|Part)$/.test(item.name))
    .map(toFunctionSelector).sort();
  assert.deepEqual(marketSelectors, ['0x749d5dce', '0x79afa135', '0x7fd54083', '0x80348b79']);

  const owner = actors[0]!;
  const deployer = actors[1]!;
  const governance = actors[8]!;
  const engine = actors[5]!;
  sameAddress(input.owner, owner);
  sameAddress(input.controllerDeployer, deployer);
  sameAddress(input.shockOperator, actors[3]!);
  const submitted: unknown[] = [];
  async function send(label: string, from: Address, data: Hex, to?: Address, gas?: bigint) {
    const hash = await wallet(from).sendTransaction({ account: from, chain, to, data, gas });
    const receipt = await client.waitForTransactionReceipt({ hash });
    assert.equal(receipt.status, 'success', `${label} reverted: ${hash}`);
    const block = await client.getBlock({ blockNumber: receipt.blockNumber });
    assert.equal(receipt.blockHash, block.hash);
    submitted.push({ label, hash, from, to, contractAddress: receipt.contractAddress, blockNumber: receipt.blockNumber,
      blockHash: receipt.blockHash, gasUsed: receipt.gasUsed });
    return receipt;
  }
  const authorityReceipt = await send('DeploymentAuthority', deployer, encodeDeployData({ abi: authorityAbi,
    bytecode: authorityArtifact.bytecode.object, args: [owner] }));
  const authority = authorityReceipt.contractAddress!;
  sameAddress(authority, fixture.binding.authority);
  const adapterReceipt = await send('GovernedU2MarketAdapter', deployer, encodeDeployData({ abi: adapterAbi,
    bytecode: adapterArtifact.bytecode.object, args: [owner, authority, governance, engine] }));
  const adapter = adapterReceipt.contractAddress!;
  sameAddress(adapter, fixture.binding.swapOperator);
  for (const [method, address] of [['owner', owner], ['authority', authority], ['governanceAuthority', governance], ['activeSigner', engine]] as const) {
    sameAddress(await readContract(adapter, adapterAbi, method, []), address);
  }
  assert.equal(await readContract(adapter, adapterAbi, 'currentEpoch', []), 1n);
  assert.equal(await readContract(adapter, adapterAbi, 'epochRevoked', [1n]), false);
  assert(await client.getCode({ address: fixture.create2Factory }), 'Anvil CREATE2 deployment proxy missing');

  const admission = transactions.at(-1);
  const decoded = decodeFunctionData({ abi: authorityAbi, data: admission.transaction.input });
  assert.equal(decoded.functionName, 'admit');
  const [admissionBinding, authorizationReference] = decoded.args as [
    { authority: Address; swapOperator: Address; attemptId: Hex },
    { authorization: Hex; seasonId: Hex; stage: number; matchIndex: number },
  ];
  sameAddress(admissionBinding.authority, authority);
  sameAddress(admissionBinding.swapOperator, adapter);
  assert.equal(admissionBinding.attemptId, fixture.attemptId);
  assert.equal(await readContract(authority, authorityAbi, 'status', [fixture.attemptId]), 0);
  let admissionReceipt: TransactionReceipt | undefined;
  for (const entry of transactions) {
    const tx = entry.transaction;
    assert.equal(BigInt(tx.chainId), 31337n);
    assert.equal(BigInt(tx.value ?? '0x0'), 0n);
    const from = entry === admission ? owner : deployer;
    sameAddress(tx.from, from);
    assert.equal(BigInt(await client.getTransactionCount({ address: from })), BigInt(tx.nonce));
    const receipt = await send(entry.function ?? entry.contractName, from, tx.input, tx.to ?? undefined, BigInt(tx.gas));
    if (entry.transactionType === 'CREATE') sameAddress(receipt.contractAddress, entry.contractAddress);
    if (entry === admission) admissionReceipt = receipt;
  }
  assert(admissionReceipt);
  const admitted = await readContract<{ status: number; bindingDigest: Hex; swapOperator: Address }>(authority, authorityAbi, 'attempt', [fixture.attemptId]);
  sameAddress(admitted.swapOperator, adapter);
  assert.equal(admitted.status, 1);
  assert.equal(admitted.bindingDigest, fixture.bindingDigest);
  const admissionLog = admissionReceipt.logs.filter(log => log.address.toLowerCase() === authority.toLowerCase());
  const event = admissionLog.map(log => decodeEventLog({ abi: authorityAbi, topics: log.topics, data: log.data }));
  assert.equal(event.filter(log => log.eventName === 'AttemptAdmitted').length, 1);
  const adapterCodeHash = keccak256((await client.getCode({ address: adapter }))!);
  save('u2-deployment.json', fixture);
  save('deployment.json', { mode: 'fresh transactions from cached DeployU2Attempt plan', planSha256: sha(planPath),
    pinnedArtifacts, genesisBlockHash: (await client.getBlock({ blockNumber: 0n })).hash, chainId: 31337,
    authority, adapter, owner, governance, engine, adapterCodeHash, marketSelectors, admission: admitted, submitted,
    authorizationReference, admissionReceipt, binding: fixture });
}

const nonceAbi = parseAbi(['function getSignerNonce(address) view returns (uint256)']);
const amountMismatch = '0x55e97b0d';
const devMnemonic = 'test test test test test test test test test test test junk';
const logicalType = keccak256(stringToHex('AgentCapitalLogicalOperationV1(uint256 chainId,address hook,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,uint8 seat,uint32 intentIndex,uint8 opType)'));
const payloadType = keccak256(stringToHex('AgentCapitalSwapPayloadV1(bytes32 logicalKey,bytes32 poolId,bool zeroForOne,int256 amountSpecified,uint256 minOut,address payer,address recipient)'));

async function qualify() {
  const deployment = read(resolve(run, 'u2-deployment.json'));
  const { attemptId, bindingDigest, binding, seats, rawPool, partPool } = deployment;
  const seed = read(resolve(run, 'basic-account.json'));
  const { agents, u2Governance } = read(resolve(run, 'agent-provisioning.json'));
  const { account, operator, broadcaster } = agents[0];
  const adapter = binding.swapOperator as Address;
  const hook = binding.hook as Address;
  const vault = binding.vault as Address;
  const engine = actors[5]!;
  const custody = seats[0] as Address;
  assert.equal(agents.length, 6);
  for (const key of ['configuredAccountCount', 'uniqueAccountCount', 'uniqueOperatorCount', 'uniqueSeatCount']) {
    assert.equal(u2Governance[key], 6, key);
  }
  const hookAbi: Abi = artifact('AgentCapitalMarketHook').abi;
  const custodianAbi: Abi = artifact('SettlementCustodian').abi;
  const tokenAbi: Abi = artifact('AttemptToken').abi;
  const pmAbi = parseAbi(['function balanceOf(address,uint256) view returns (uint256)']);
  const signerEpoch = await readContract<bigint>(adapter, adapterAbi, 'currentEpoch', []);
  sameAddress(await readContract(adapter, adapterAbi, 'activeSigner', []), engine);
  assert.equal(signerEpoch, 1n);
  assert.equal(await readContract(adapter, adapterAbi, 'epochRevoked', [signerEpoch]), false);
  const signer = mnemonicToAccount(devMnemonic, { addressIndex: 1 });
  sameAddress(signer.address, broadcaster);
  const guard = new GuardController(client, wallet(operator), account, chain);
  const metaSigner = new MetaTransactionSigner(client, wallet(operator), account, chain);

  async function snapshot(logicalKey: Hex, at: bigint) {
    const call = <T>(address: Address, abi: Abi, name: string, args: readonly unknown[] = []) =>
      readContract<T>(address, abi, name, args, at);
    const [raw, part, ordinal, nonce, adapterUsed, hookUsed, tokens] = await Promise.all([
      call<readonly [bigint, bigint]>(hook, hookAbi, 'reserves', [rawPool.poolId]),
      call<readonly [bigint, bigint]>(hook, hookAbi, 'reserves', [partPool.poolId]),
      call<bigint>(vault, custodianAbi, 'lastOrdinal'),
      client.readContract({ address: account, abi: nonceAbi, functionName: 'getSignerNonce', args: [operator], account: operator, blockNumber: at }),
      call<boolean>(adapter, adapterAbi, 'settledKey', [attemptId, logicalKey]),
      call<boolean>(hook, hookAbi, 'consumed', [logicalKey]),
      Promise.all(([binding.gc, binding.raw, binding.part] as Address[]).map(async token => {
        const destinations: Address[] = [vault, binding.poolManager, hook, binding.router, binding.controller, ...seats,
          ...agents.map((agent: { account: Address }) => agent.account)];
        const [supply, backing, balances] = await Promise.all([
          call<bigint>(token, tokenAbi, 'totalSupply'),
          call<bigint>(binding.poolManager, pmAbi, 'balanceOf', [hook, BigInt(token)]),
          Promise.all(destinations.map(async destination => [destination, await call<bigint>(token, tokenAbi, 'balanceOf', [destination])] as const)),
        ]);
        assert.equal(balances.reduce((sum, [, amount]) => sum + amount, 0n), supply, `Token conservation for ${token}`);
        return { token, supply, backing, balances: Object.fromEntries(balances) };
      })),
    ]);
    assert.deepEqual(tokens.map(token => token.backing), [raw[1] + part[1], raw[0], part[0]]);
    return { nonce, replay: { adapter: adapterUsed, hook: hookUsed }, protected: { ordinal, raw, part, tokens } };
  }

  const journalPath = resolve(run, 'ts-smoke-journal.jsonl');
  const record = (entry: unknown) => appendFileSync(journalPath, `${JSON.stringify(entry, json)}\n`, { flush: true });
  const direction = 'buyRaw';
  const amountIn = 20_000n;
  const key = { currency0: rawPool.currency0, currency1: rawPool.currency1, fee: rawPool.fee,
    tickSpacing: rawPool.tickSpacing, hooks: rawPool.hooks };
  const signedDirection = getAddress(binding.gc) === getAddress(key.currency0);
  const turn = 1;
  const seat = 0;
  type Snapshot = Awaited<ReturnType<typeof snapshot>>;
  const evidence: { label: string; actualOutput: bigint; authorization: EngineAuthorization; receipt: TransactionReceipt;
    outcome: ReturnType<GuardController['readInnerOutcomes']>[number]; before: Snapshot; after: Snapshot }[] = [];
  const rustBinary = process.env.PARTICLECS_SMOKE_RUST_BINARY;
  const rustAgents = rustBinary && await Promise.all(agents.map(async (agent: { agentId: string; account: Address; operator: Address }) => ({
    agentId: agent.agentId, account: agent.account, operator: agent.operator,
    codeHash: keccak256((await client.getCode({ address: agent.account }))!),
  })));
  for (const [intentIndex, shouldFail] of [[0, false], [1, true]] as const) {
    const label = shouldFail ? 'amount-mismatch' : 'canonical-settlement';
    const blockBefore = await client.getBlockNumber({ cacheTime: 0 });
    const logicalKey = keccak256(encodeAbiParameters(parseAbiParameters('bytes32,uint256,address,bytes32,bytes32,uint32,uint8,uint32,uint8'),
      [logicalType, 31337n, hook, binding.matchDomain, binding.scenarioId, turn, seat, intentIndex, 1]));
    const before = await snapshot(logicalKey, blockBefore);
    assert.deepEqual(before.replay, { adapter: false, hook: false });
    const [qty, mgc] = before.protected.raw;
    const actualOutput = amountIn * 997n * qty / (mgc * 1000n + amountIn * 997n);
    assert(actualOutput > 0n);
    const payloadCommitment = keccak256(encodeAbiParameters(parseAbiParameters('bytes32,bytes32,bytes32,bool,int256,uint256,address,address'),
      [payloadType, logicalKey, rawPool.poolId, signedDirection, -amountIn, actualOutput, custody, custody]));
    const auth: EngineAuthorization = { attemptId, bindingDigest, governedAccount: account, seat, signerEpoch,
      op: { swap: { key, turn, seat, intentIndex, logicalKey, payloadCommitment, zeroForOne: signedDirection,
        amountSpecified: -amountIn, minOut: actualOutput }, expectedPrevQty: qty, expectedPrevMgc: mgc,
        expectedAmountIn: amountIn, expectedAmountOut: actualOutput + (shouldFail ? 1n : 0n), deadlineBlock: blockBefore + 100n,
        ordinal: before.protected.ordinal + 1n } };
    let liveQuote;
    if (shouldFail) {
      // Confirm the exact output on the same pre-state using a simulation with the corrected output.
      const correct = { ...auth, op: { ...auth.op, expectedAmountOut: actualOutput } };
      const quoteSignature = await wallet(engine).signTypedData({ account: engine, ...authorizationTypedData(31337, adapter, correct) });
      const { data } = await client.call({ to: adapter, account, blockNumber: blockBefore,
        data: adapterCalldata(adapterAbi, direction, correct, quoteSignature) });
      assert(data);
      const amounts = decodeFunctionResult({ abi: adapterAbi, functionName: direction, data });
      assert.deepEqual(amounts, [amountIn, actualOutput]);
      liveQuote = { blockNumber: blockBefore, amountIn, actualOutput, result: data };
    }
    record({ state: 'RESERVED', label, logicalKey, requestDigest: requestDigest(auth) });
    const signature = await wallet(engine).signTypedData({ account: engine, ...authorizationTypedData(31337, adapter, auth) });
    const prepared = await prepareAccountCall({ chainId: 31337, adapter, abi: adapterAbi, direction, authorization: auth,
      engineSignature: signature, operator, guard, metaSigner, innerGas: 8_000_000n });
    sameAddress(await recoverAddress({ hash: prepared.authorizationDigest, signature }), engine);
    assert.equal(BigInt(prepared.accountSignerNonce), before.nonce);
    const signed = await signPreparedOuter(prepared, signer, { chainId: 31337, gas: 10_000_000n,
      nonce: await client.getTransactionCount({ address: broadcaster, blockTag: 'pending' }), ...await client.estimateFeesPerGas() });
    record({ state: 'SUBMITTED', label, logicalKey, ...signed });
    let rustEvidence;
    if (rustBinary) {
      const outer = parseTransaction(signed.rawTransaction);
      writeFileSync(resolve(run, 'rust-request.json'), `${JSON.stringify({ shouldFail, actualOutput, signed, outer, agents: rustAgents }, json)}\n`);
      const child = spawnSync(rustBinary,
        ['--ignored', '--exact', 'governed_smoke::live_canonical_account', '--test-threads=1', '--nocapture'],
        { encoding: 'utf8', timeout: 90_000, windowsHide: true });
      save(`rust-${label}-run.json`, { executable: rustBinary, pid: child.pid, exitCode: child.status, stdout: child.stdout, stderr: child.stderr });
      if (child.error) throw child.error;
      assert.equal(child.status, 0, `${child.stdout}\n${child.stderr}`);
      rustEvidence = read(resolve(run, `rust-${label}.json`));
    }
    const hash = rustBinary ? signed.outerTransactionHash : await client.sendRawTransaction({ serializedTransaction: signed.rawTransaction });
    assert.equal(hash, signed.outerTransactionHash);
    const receipt = await client.waitForTransactionReceipt({ hash });
    const [tx, block, after] = await Promise.all([client.getTransaction({ hash }),
      client.getBlock({ blockNumber: receipt.blockNumber }), snapshot(logicalKey, receipt.blockNumber)]);
    assert.equal(receipt.status, 'success');
    assert.equal(receipt.blockNumber, blockBefore + 1n);
    assert.equal(receipt.blockHash, block.hash);
    assert.equal(tx.blockHash, block.hash);
    assert.deepEqual(block.transactions, [hash]);
    sameAddress(tx.from, broadcaster);
    sameAddress(tx.to, account);
    assert.equal(tx.input, prepared.accountCalldata);
    assert.equal(tx.input.slice(0, 10), '0xde0df793');
    assert.equal(after.nonce, before.nonce + 1n);
    const outcomes = guard.readInnerOutcomes(receipt, { address: account, abi: custodianAbi });
    assert.equal(outcomes.length, 1);
    const outcome = outcomes[0]!;
    assert.equal(outcome.status, shouldFail ? 6 : 5);
    assert.equal(outcome.statusName, shouldFail ? 'FAILED' : 'COMPLETED');
    sameAddress(outcome.address, account);
    sameAddress(outcome.target, adapter);
    sameAddress(outcome.requester, operator);
    assert.equal(outcome.functionHash, '0x749d5dce');
    const accountEvents = receipt.logs.filter(log => log.address.toLowerCase() === account.toLowerCase()).flatMap(log => {
      try {
        return [decodeEventLog({ abi: ENGINE_BLOX_EVENTS_ABI, data: log.data, topics: log.topics })];
      } catch { return []; }
    });
    type AccountEvent = (typeof accountEvents)[number];
    const resultLogs = accountEvents.filter((event): event is Extract<AccountEvent, { eventName: 'TxExecutionResult' }> =>
      event.eventName === 'TxExecutionResult' && event.args.txId === outcome.txId);
    const terminalLogs = accountEvents.filter((event): event is Extract<AccountEvent, { eventName: 'TransactionEvent' }> => event.eventName === 'TransactionEvent' &&
      event.args.txId === outcome.txId && event.args.status === outcome.status);
    assert.equal(resultLogs.length, 1);
    assert.equal(terminalLogs.length, 1);
    const result = { ...resultLogs[0]!.args, resultHash: terminalLogs[0]!.args.resultHash };
    assert.equal(outcome.result, result.result);
    assert.equal(result.resultHash, keccak256(result.result));

    let settlement;
    if (shouldFail) {
      assert.equal(outcome.failure?.selector, amountMismatch);
      assert.equal(result.result, amountMismatch);
      assert.deepEqual(after.replay, before.replay);
      assert.deepEqual(after.protected, before.protected);
      const market = [adapter, hook, vault, binding.router, binding.poolManager, binding.gc, binding.raw, binding.part]
        .map(address => address.toLowerCase());
      assert(!receipt.logs.some(log => market.includes(log.address.toLowerCase())));
      record({ state: 'FAILED', label, logicalKey, hash, ledgerId: result.txId, selector: amountMismatch });
    } else {
      assert.deepEqual(after.replay, { adapter: true, hook: true });
      assert.equal(after.protected.ordinal, before.protected.ordinal + 1n);
      assert.deepEqual(after.protected.raw.slice(0, 2), [qty - actualOutput, mgc + amountIn]);
      assert.deepEqual(after.protected.part, before.protected.part);
      settlement = verifyU2Receipt({ transactionHash: hash, blockHash: receipt.blockHash, blockNumber: receipt.blockNumber.toString(),
        account, operator, broadcaster, target: adapter, accountSelector: '0x749d5dce', attemptId, bindingDigest, logicalKey,
        payloadCommitment, seat, seatCustodyAddress: custody, direction, ordinal: auth.op.ordinal.toString(), amountIn: amountIn.toString(),
        amountOut: actualOutput.toString(), signerEpoch: signerEpoch.toString(), authorizationDigest: prepared.authorizationDigest,
        engineSignature: signature, accountMetaDigest: prepared.accountMetaDigest, accountSignerNonce: before.nonce.toString() },
      { chainId: 31337, attemptId, bindingDigest, adapter, vault, hook, seats, account, operator, broadcaster, seat },
      receipt, tx, block.hash, outcomes, { adapter: adapterAbi, hook: hookAbi, custodian: custodianAbi });
      record({ state: 'APPLIED', label, logicalKey, hash, ledgerId: result.txId, ordinal: after.protected.ordinal, amountIn, amountOut: actualOutput });
    }
    const row = { label, actualOutput, liveQuote, engine, authorization: auth, authorizationDigest: prepared.authorizationDigest,
      engineSignature: signature, requestDigest: prepared.requestDigest, accountMetaDigest: prepared.accountMetaDigest,
      beforeBlock: blockBefore, before, after, transaction: tx, receipt, outcome, result, settlement, rustEvidence };
    save(`${label}.json`, row);
    evidence.push(row);
  }
  const records = readFileSync(journalPath, 'utf8').trim().split('\n').map(line => JSON.parse(line));
  const applied = records.filter(row => row.state === 'APPLIED');
  assert.equal(applied.length, 1);
  assert.equal(applied[0].logicalKey, evidence[0]!.authorization.op.swap.logicalKey);
  assert.deepEqual(records.filter(row => row.logicalKey === evidence[1]!.authorization.op.swap.logicalKey)
    .map(row => row.state), ['RESERVED', 'SUBMITTED', 'FAILED']);
  save('smoke.json', { status: 'PASS', runner: rustBinary ? 'Rust AnvilPort with ParticleCS SDK envelope and qualification checks' :
    'ParticleCS TypeScript qualification path', accountArtifact: '@bloxchain/contracts@2.0.0',
    officialBasicAccountImplementation: seed.deployments.BasicAccountImplementation, basicFactory: seed.deployments.BasicFactory,
    u2Governance, cases: evidence.map(({ label, actualOutput, authorization, receipt, outcome, before, after }) => ({
      label, transactionHash: receipt.transactionHash, blockHash: receipt.blockHash, outerStatus: receipt.status,
      accountTerminalStatus: outcome.status, failureSelector: outcome.failure?.selector, amountIn, actualOutput,
      expectedAmountOut: authorization.op.expectedAmountOut, nonce: [before.nonce, after.nonce], replay: [before.replay, after.replay],
      ordinal: [before.protected.ordinal, after.protected.ordinal], protectedStateUnchanged: JSON.stringify(before.protected, json) === JSON.stringify(after.protected, json),
      appliedInSmokeJournal: applied.some(row => row.logicalKey === authorization.op.swap.logicalKey),
    })) });
}

const [command, project, plan] = process.argv.slice(2);
if (command === 'deploy' && project && plan) await deploy(project, plan);
else if (command === 'qualify') await qualify();
else throw new Error('Expected deploy <project> <canonical-plan> or qualify');
