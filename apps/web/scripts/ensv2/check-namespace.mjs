import { createPublicClient, http, keccak256, parseAbi, stringToHex, zeroAddress, encodeFunctionData, erc20Abi } from 'viem';
import { normalize } from 'viem/ens';
import { sepolia } from 'viem/chains';
import { permissionedRegistryAbi } from '../../src/identity/ens-authority.ts';

// https://docs.ens.domains/learn/deployments/
const registry = '0xd4ebcbbdf463c9c45784603db0ddd499bc44a8b4';
const registrar = '0xf633e7fc17e2bbe0d0965d18ec1821dcb754a3d3';
const mockUsdc = '0x240b0316df57887dbbe58b586508b19e633a14aa';
const abi = parseAbi([
  'function isAvailable(string) view returns (bool)',
  'function getRegisterPrice(string,uint64,address) view returns (uint256 base,uint256 premium)',
  'function rentPriceOracle() view returns (address)',
]);
const oracleAbi = parseAbi(['function isPaymentToken(address) view returns (bool)']);
const name = normalize(process.argv[2] ?? 'utopia.eth');
if (!/^[^.]+\.eth$/.test(name)) throw new Error('Supply a second-level .eth name.');
const client = createPublicClient({ chain: sepolia, transport: http(process.env.UTOPIA_SEPOLIA_RPC_URL) });
const chainId = await client.getChainId();
if (chainId !== sepolia.id) throw new Error('Expected Sepolia chain 11155111.');
const { number: blockNumber, hash: blockHash } = await client.getBlock();
const label = name.split('.')[0];
const entry = { address: registry, abi: permissionedRegistryAbi, blockNumber };
const sale = { address: registrar, abi, blockNumber };
const [state, resolver, subregistry, available, oracle] = await Promise.all([
  client.readContract({ ...entry, functionName: 'getState', args: [BigInt(keccak256(stringToHex(label)))] }),
  client.readContract({ ...entry, functionName: 'getResolver', args: [label] }),
  client.readContract({ ...entry, functionName: 'getSubregistry', args: [label] }),
  client.readContract({ ...sale, functionName: 'isAvailable', args: [label] }),
  client.readContract({ ...sale, functionName: 'rentPriceOracle' }),
]);
const duration = 31536000n;
const tokenSupported = await client.readContract({
  address: oracle, abi: oracleAbi, functionName: 'isPaymentToken', args: [mockUsdc], blockNumber,
});
let quote = null;
if (available && tokenSupported) {
  const [base, premium] = await client.readContract({
    ...sale, functionName: 'getRegisterPrice', args: [label, duration, mockUsdc],
  });
  quote = {
    duration, base, premium, token: mockUsdc,
    approval: { to: mockUsdc, data: encodeFunctionData({ abi: erc20Abi, functionName: 'approve', args: [registrar, base + premium] }) },
  };
}
if ((await client.getBlock({ blockNumber })).hash !== blockHash) throw new Error('Sepolia block changed during the checks.');
console.log(JSON.stringify({
  name, chainId, blockNumber, blockHash, registry, registrar, state,
  owner: state.status === 2 ? state.latestOwner : zeroAddress, resolver, subregistry, available, quote,
}, (_, value) => typeof value === 'bigint' ? String(value) : value, 2));
