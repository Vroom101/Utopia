import { BasicFactory, SecureOwnable, basicFactorySendGasLimit, getOfficialBasicMint, resolveOfficialNetwork } from '@bloxchain/sdk';
import type { OfficialAddressesFile } from '@bloxchain/sdk';
import official from '@bloxchain/contracts/official-deployed-addresses.json' with { type: 'json' };
import type { Address, Hex } from 'viem';
import { createPublicClient, defineChain, http } from 'viem';

const chainId = 11155111;
const rpcUrl = process.env.PARTICLECS_SEPOLIA_RPC_URL;
if (!rpcUrl || !rpcUrl.startsWith('https://')) throw new Error('Set PARTICLECS_SEPOLIA_RPC_URL to an HTTPS endpoint; its value is never logged.');
const officialNetwork = resolveOfficialNetwork(official as unknown as OfficialAddressesFile, chainId);
const { factory: factoryAddress } = getOfficialBasicMint(officialNetwork);
const explorer = officialNetwork.explorer ?? 'https://sepolia.etherscan.io';
const chain = defineChain({ id: chainId, name: 'Ethereum Sepolia', nativeCurrency: { name: 'Sepolia Ether', symbol: 'ETH', decimals: 18 }, rpcUrls: { default: { http: [rpcUrl] } }, blockExplorers: { default: { name: 'Etherscan', url: explorer } } });
const client = createPublicClient({ chain, transport: http(rpcUrl) });

async function main() {
  if (await client.getChainId() !== chainId) throw new Error('RPC endpoint is not Ethereum Sepolia (11155111)');
  const code = await client.getCode({ address: factoryAddress });
  if (!code || code === '0x') throw new Error(`Official BasicFactory has no code at ${factoryAddress}`);
  const factory = new BasicFactory(client, undefined, factoryAddress, chain, basicFactorySendGasLimit(officialNetwork));
  const accountAddress = process.env.PARTICLECS_SEPOLIA_ACCOUNT as Address | undefined;
  const ownerAddress = process.env.PARTICLECS_SEPOLIA_OWNER as Address | undefined;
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
  const deployerKey = process.env.PARTICLECS_SEPOLIA_PRIVATE_KEY as Hex | undefined;
  const output = {
    status: 'PREPARED_READ_ONLY; no transactions broadcast', chainId, network: officialNetwork.network,
    officialFactory: factoryAddress, factorySendGasLimit: basicFactorySendGasLimit(officialNetwork).toString(),
    account: accountCheck, signerConfigured: Boolean(deployerKey), signerAddress: 'not emitted',
    configurationRequired: ['PARTICLECS_SEPOLIA_RPC_URL (HTTPS)', 'PARTICLECS_SEPOLIA_PRIVATE_KEY (owner key; never log)', 'PARTICLECS_SEPOLIA_OWNER or PARTICLECS_SEPOLIA_ACCOUNT', 'PARTICLECS_SEPOLIA_BROADCAST=1 only after explicit owner approval'],
    adapterDeployments: ['GovernedMarketAdapter requires the approved U2 DeploymentAuthority/SwapRouter/custodian fixture; the local adapter is not a Sepolia deployment candidate', 'TreasuryReleaseAdapter requires the approved production treasury/token addresses'],
  };
  console.log(JSON.stringify(output, null, 2));
}

main().catch((error: unknown) => { console.error(error); process.exitCode = 1; });
