import { createPublicClient, http, isAddress, formatEther, formatUnits, erc20Abi, parseAbi, zeroAddress, keccak256, toHex } from 'viem';
import { randomBytes } from 'node:crypto';
import { ensDeployment } from './deployments.mjs';
const owner = process.argv[2];
if (!isAddress(owner ?? '')) throw new Error('Supply a public registration owner address.');
const output = [];
for (const chainId of [11155111, 1]) {
  const cfg = ensDeployment(chainId);
  const client = createPublicClient({ chain: cfg.chain, transport: http(process.env[cfg.rpcVariable] ?? cfg.defaultRpc, { timeout: 20000, retryCount: 1 }) });
  if (await client.getChainId() !== chainId) throw new Error('RPC chain mismatch.');
  const block = await client.getBlock();
  const [balance, tokenBalance, decimals, gasPrice] = await Promise.all([
    client.getBalance({ address: owner, blockNumber: block.number }),
    client.readContract({ address: cfg.paymentToken, abi: erc20Abi, functionName: 'balanceOf', args: [owner], blockNumber: block.number }),
    client.readContract({ address: cfg.paymentToken, abi: erc20Abi, functionName: 'decimals', blockNumber: block.number }), client.getGasPrice(),
  ]);
  const abi = parseAbi(['function commit(bytes32 commitment)', 'function MIN_COMMITMENT_AGE() view returns (uint256)', 'function MAX_COMMITMENT_AGE() view returns (uint256)']);
  const ages = await Promise.all(['MIN_COMMITMENT_AGE', 'MAX_COMMITMENT_AGE'].map(functionName => client.readContract({ address: cfg.registrar, abi, functionName, blockNumber: block.number })));
  let commitGas = null, gasEstimationError = null;
  try { commitGas = await client.estimateContractGas({ address: cfg.registrar, abi, functionName: 'commit', args: [keccak256(toHex(randomBytes(32)))], account: owner }); }
  catch { gasEstimationError = 'Commit gas could not be estimated for the owner wallet; fund gas before execution.'; }
  output.push({ owner, chainId, blockNumber: String(block.number), blockHash: block.hash, ethBalanceWei: String(balance), ethBalance: formatEther(balance),
    paymentToken: cfg.paymentToken, tokenSymbol: cfg.tokenSymbol, tokenBalance: formatUnits(tokenBalance, decimals), gasPriceWei: String(gasPrice),
    minCommitmentAgeSeconds: String(ages[0]), maxCommitmentAgeSeconds: String(ages[1]), commitGas: commitGas === null ? null : String(commitGas),
    commitGasCostAtObservedPriceWei: commitGas === null ? null : String(commitGas * gasPrice), gasEstimationError,
    signingOrBroadcastPerformed: false });
}
console.log(JSON.stringify(output, null, 2));
