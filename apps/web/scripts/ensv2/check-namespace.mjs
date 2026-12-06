import { createPublicClient, http, keccak256, parseAbi, stringToHex, zeroAddress, encodeFunctionData, erc20Abi, formatUnits } from 'viem';
import { normalize, namehash } from 'viem/ens';
import { permissionedRegistryAbi } from '../../src/identity/ens-authority.ts';
import { ensDeployment, deploymentSource } from './deployments.mjs';

const chainArg = process.argv.indexOf('--chain-id');
const chainId = chainArg < 0 ? 11155111 : Number(process.argv[chainArg + 1]);
const config = ensDeployment(chainId);
const suppliedNames = process.argv.slice(2).filter((arg, i, all) => arg !== '--chain-id' && all[i - 1] !== '--chain-id');
const names = (suppliedNames.length ? suppliedNames : ['utopia.eth']).map(normalize);
if (names.some(name => !/^[^.]+\.eth$/.test(name))) throw new Error('Supply second-level .eth names.');
const client = createPublicClient({ chain: config.chain, transport: http(process.env[config.rpcVariable] ?? config.defaultRpc, { retryCount: 1, timeout: 20000 }) });
if (await client.getChainId() !== chainId) throw new Error('RPC chain mismatch.');
const block = await client.getBlock();
const blockNumber = block.number;
const { registry, registrar, paymentToken } = config;
const abi = parseAbi([
  'function isAvailable(string) view returns (bool)',
  'function getRegisterPrice(string,uint64,address) view returns (uint256 base,uint256 premium)',
  'function rentPriceOracle() view returns (address)',
  'function MIN_COMMITMENT_AGE() view returns (uint256)',
  'function MAX_COMMITMENT_AGE() view returns (uint256)',
]);
const oracleAbi = parseAbi(['function isPaymentToken(address) view returns (bool)']);
const bytecode = await Promise.all([registry, registrar, paymentToken].map(address => client.getCode({ address, blockNumber })));
if (bytecode.some(code => !code || code === '0x')) throw new Error('Official deployment has no code on the selected chain.');
const [oracle, decimals, gasPriceWei] = await Promise.all([
  client.readContract({ address: registrar, abi, functionName: 'rentPriceOracle', blockNumber }),
  client.readContract({ address: paymentToken, abi: erc20Abi, functionName: 'decimals', blockNumber }), client.getGasPrice(),
]);
const tokenSupported = await client.readContract({ address: oracle, abi: oracleAbi, functionName: 'isPaymentToken', args: [paymentToken], blockNumber });
const duration = 31536000n;
const results = await Promise.all(names.map(async name => {
  const label = name.split('.')[0];
  const entry = { address: registry, abi: permissionedRegistryAbi, blockNumber };
  const sale = { address: registrar, abi, blockNumber };
  const [state, resolver, subregistry, available] = await Promise.all([
    client.readContract({ ...entry, functionName: 'getState', args: [BigInt(keccak256(stringToHex(label)))] }),
    client.readContract({ ...entry, functionName: 'getResolver', args: [label] }),
    client.readContract({ ...entry, functionName: 'getSubregistry', args: [label] }),
    client.readContract({ ...sale, functionName: 'isAvailable', args: [label] }),
  ]);
  let quote = null;
  if (available && tokenSupported) {
    const [base, premium] = await client.readContract({ ...sale, functionName: 'getRegisterPrice', args: [label, duration, paymentToken] });
    quote = { duration, base, premium, total: base + premium, formattedTotal: formatUnits(base + premium, decimals),
      token: paymentToken, symbol: config.tokenSymbol, decimals,
      approval: { to: paymentToken, data: encodeFunctionData({ abi: erc20Abi, functionName: 'approve', args: [registrar, base + premium] }) } };
  }
  let owner = state.status === 2 ? state.latestOwner : zeroAddress;
  let legacy = null;
  // A reserved v2 entry may mirror an existing v1 name. A zero v2 token owner
  // does not mean that the public name is unowned or available to register.
  if (chainId === 1 && !available && state.status !== 2) {
    const labelId = BigInt(keccak256(stringToHex(label)));
    const legacyAbi = parseAbi(['function ownerOf(uint256) view returns (address)', 'function nameExpires(uint256) view returns (uint256)']);
    const [registrant, expiry] = await Promise.all([
      client.readContract({ address: '0x57f1887a8BF19b14fC0dF6Fd9B2acc9Af147eA85', abi: legacyAbi, functionName: 'ownerOf', args: [labelId], blockNumber }),
      client.readContract({ address: '0x57f1887a8BF19b14fC0dF6Fd9B2acc9Af147eA85', abi: legacyAbi, functionName: 'nameExpires', args: [labelId], blockNumber }),
    ]);
    owner = registrant;
    legacy = { registrant, expiry, wrapped: false };
    if (registrant.toLowerCase() === '0xD4416b13d2b3a9aBae7AcD5D6C2BbDBE25686401'.toLowerCase()) {
      const data = await client.readContract({ address: registrant,
        abi: parseAbi(['function getData(uint256) view returns (address owner,uint32 fuses,uint64 expiry)']),
        functionName: 'getData', args: [BigInt(namehash(name))], blockNumber });
      owner = data[0]; legacy = { ...legacy, wrapped: true, owner, wrapperExpiry: data[2] };
    }
  }
  return { name, chainId, blockNumber, blockHash: block.hash, registry, registrar, state,
    owner, legacy, resolver, subregistry, available, quote };
}));
if ((await client.getBlock({ blockNumber })).hash !== block.hash) throw new Error('Block changed during namespace checks.');
const output = { source: deploymentSource, chainId, network: config.name, blockNumber, blockHash: block.hash,
  checkedAt: new Date().toISOString(), deployedCodeChecked: true, gasPriceWei,
  gasCost: 'UNAVAILABLE_UNTIL_OWNER_AND_REGISTRATION_PARAMETERS_SUPPLIED', signingOrBroadcastPerformed: false, results };
console.log(JSON.stringify(output, (_, value) => typeof value === 'bigint' ? String(value) : value, 2));
