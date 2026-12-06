import { BasicFactory, SecureOwnable, basicFactorySendGasLimit, getOfficialBasicMint, resolveOfficialNetwork } from '@bloxchain/sdk';
import type { OfficialAddressesFile } from '@bloxchain/sdk';
import official from '@bloxchain/contracts/official-deployed-addresses.json' with { type: 'json' };
import type { Address } from 'viem';
import { createPublicClient, defineChain, http, isAddress, zeroAddress } from 'viem';

const chainId = 11155111;
const rpcUrl = process.env.PARTICLECS_SEPOLIA_RPC_URL;
if (!rpcUrl || !rpcUrl.startsWith('https://')) throw new Error('Set PARTICLECS_SEPOLIA_RPC_URL to an HTTPS endpoint; its value is never logged.');
const officialNetwork = resolveOfficialNetwork(official as unknown as OfficialAddressesFile, chainId);
const { factory: factoryAddress } = getOfficialBasicMint(officialNetwork);
const explorer = officialNetwork.explorer ?? 'https://sepolia.etherscan.io';
const chain = defineChain({ id: chainId, name: 'Ethereum Sepolia', nativeCurrency: { name: 'Sepolia Ether', symbol: 'ETH', decimals: 18 }, rpcUrls: { default: { http: [rpcUrl] } }, blockExplorers: { default: { name: 'Etherscan', url: explorer } } });
const client = createPublicClient({ chain, transport: http(rpcUrl) });

function optionalAddress(name: string): Address | undefined {
  const value = process.env[name];
  if (!value) return undefined;
  if (!isAddress(value) || value === zeroAddress) throw new Error(`Invalid address in ${name}`);
  return value;
}

async function main() {
  if (await client.getChainId() !== chainId) throw new Error('RPC endpoint is not Ethereum Sepolia (11155111)');
  const code = await client.getCode({ address: factoryAddress });
  if (!code || code === '0x') throw new Error(`Official BasicFactory has no code at ${factoryAddress}`);
  const factory = new BasicFactory(client, undefined, factoryAddress, chain, basicFactorySendGasLimit(officialNetwork));
  const accountAddress = optionalAddress('PARTICLECS_SEPOLIA_ACCOUNT');
  const ownerAddress = optionalAddress('PARTICLECS_SEPOLIA_OWNER');
  const governanceAuthority = optionalAddress('PARTICLECS_SEPOLIA_GOVERNANCE_AUTHORITY');
  const engineSigner = optionalAddress('PARTICLECS_SEPOLIA_ENGINE_SIGNER');
  const roles = [accountAddress, ownerAddress, governanceAuthority, engineSigner].filter((role): role is Address => Boolean(role));
  if (new Set(roles.map((role) => role.toLowerCase())).size !== roles.length) throw new Error('Canonical Sepolia roles must be distinct');
  if (engineSigner) {
    const signerCode = await client.getCode({ address: engineSigner });
    if (signerCode && signerCode !== '0x') throw new Error('Configured Engine signer must be an EOA');
  }
  let accountCheck: Record<string, unknown>;
  if (accountAddress) {
    const isFactoryClone = await factory.isClone(accountAddress);
    if (!isFactoryClone) throw new Error('Configured existing Account is not a clone of the official BasicFactory');
    const account = new SecureOwnable(client, undefined, accountAddress, chain);
    const [owner, timeLockPeriodSec] = await Promise.all([account.owner(), account.getTimeLockPeriodSec()]);
    if (ownerAddress && owner.toLowerCase() !== ownerAddress.toLowerCase()) throw new Error('Configured Account owner does not match PARTICLECS_SEPOLIA_OWNER');
    accountCheck = { address: accountAddress, isFactoryClone, owner, timeLockPeriodSec: timeLockPeriodSec.toString(), explorerUrl: `${explorer}/address/${accountAddress}` };
  } else if (ownerAddress) {
    const predicted = await factory.predictClone({ deployer: ownerAddress, initialOwner: ownerAddress, index: 0n });
    accountCheck = { predictedAddress: predicted, alreadyCloned: await factory.isClone(predicted), owner: ownerAddress, timelockSeconds: '86400', explorerUrl: `${explorer}/address/${predicted}` };
  } else {
    accountCheck = { status: 'Set PARTICLECS_SEPOLIA_OWNER for deterministic prediction, or PARTICLECS_SEPOLIA_ACCOUNT to reuse an existing Account' };
  }
  const output = {
    status: 'PREPARED_READ_ONLY; no transactions broadcast', chainId, network: officialNetwork.network,
    officialFactory: factoryAddress, factorySendGasLimit: basicFactorySendGasLimit(officialNetwork).toString(),
    account: accountCheck, canonicalRoles: { governanceAuthority, engineSigner, pendingOwnerInput: !governanceAuthority || !engineSigner },
    configurationRequired: ['PARTICLECS_SEPOLIA_RPC_URL (HTTPS)', 'PARTICLECS_SEPOLIA_OWNER or PARTICLECS_SEPOLIA_ACCOUNT',
      'PARTICLECS_SEPOLIA_GOVERNANCE_AUTHORITY and PARTICLECS_SEPOLIA_ENGINE_SIGNER (owner-approved public addresses)'],
    adapterDeployments: ['GovernedU2MarketAdapter requires new qualified admission, with the adapter named as swapOperator in ExecutionBindingV2',
      'TreasuryReleaseAdapter requires the approved public treasury/token addresses'],
  };
  console.log(JSON.stringify(output, null, 2));
}

main().catch((error: unknown) => {
  const message = error instanceof Error ? error.message.split('\n')[0]! : 'Sepolia preparation failed';
  console.error(message.replace(/https?:\/\/\S+/g, '[RPC URL hidden]'));
  process.exitCode = 1;
});
