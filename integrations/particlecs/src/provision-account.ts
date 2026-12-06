import { mkdirSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  BasicFactory,
  GuardController,
  RuntimeRBAC,
  SecureOwnable,
  assertOwnedAccount,
} from '@bloxchain/sdk';
import type { Abi, Address, Chain, Hex } from 'viem';
import {
  createPublicClient,
  defineChain,
  http,
  keccak256,
} from 'viem';
import { localActors, localWallet } from './local-actors.js';
import EngineBloxArtifact from '@bloxchain/contracts/artifacts/EngineBlox.json' with { type: 'json' };
import BasicAccountArtifact from '@bloxchain/contracts/artifacts/BasicAccount.json' with { type: 'json' };
import BasicFactoryArtifact from '@bloxchain/contracts/artifacts/BasicFactory.json' with { type: 'json' };
import GuardDefinitionsArtifact from '@bloxchain/contracts/artifacts/GuardControllerDefinitions.json' with { type: 'json' };
import RbacDefinitionsArtifact from '@bloxchain/contracts/artifacts/RuntimeRBACDefinitions.json' with { type: 'json' };
import OwnershipDefinitionsArtifact from '@bloxchain/contracts/artifacts/SecureOwnableDefinitions.json' with { type: 'json' };

type LinkReference = { start: number; length: number };
type Artifact = {
  contractName: string;
  abi: Abi;
  bytecode: Hex;
  linkReferences?: Record<string, Record<string, LinkReference[]>>;
};

const here = resolve(fileURLToPath(new URL('.', import.meta.url)));
const evidenceDir = process.env.PARTICLECS_EVIDENCE_DIR ?? resolve(here, '../../../evidence/particlecs');
const rpcUrl = process.env.PARTICLECS_RPC_URL ?? 'http://127.0.0.1:18545';
const chainId = 31337;
const localChain: Chain = defineChain({
  id: chainId,
  name: 'AgentCapital ParticleCS Anvil',
  nativeCurrency: { name: 'Anvil Ether', symbol: 'ETH', decimals: 18 },
  rpcUrls: { default: { http: [rpcUrl] } },
});
const publicClient = createPublicClient({ chain: localChain, transport: http(rpcUrl) });
const localAccounts = await localActors(publicClient, 5);
const owner = localAccounts[0]!;
const broadcaster = localAccounts[1]!;
const operator = localAccounts[2]!;
const reviewer = localAccounts[3]!;
const recovery = localAccounts[4]!;
const ownerWallet = localWallet(owner, localChain, rpcUrl);

function linkedBytecode(artifact: Artifact, linkedLibraries: Map<string, Address>): Hex {
  let body = artifact.bytecode.slice(2);
  for (const libraries of Object.values(artifact.linkReferences ?? {})) {
    for (const [libraryName, references] of Object.entries(libraries)) {
      const address = linkedLibraries.get(libraryName);
      if (!address) throw new Error(`Missing official artifact link: ${libraryName}`);
      for (const reference of references) {
        if (reference.length !== 20) throw new Error(`Unexpected link width for ${libraryName}`);
        const start = reference.start * 2;
        body = `${body.slice(0, start)}${address.slice(2).toLowerCase()}${body.slice(start + 40)}`;
      }
    }
  }
  if (body.includes('__')) throw new Error(`Unresolved library placeholder in ${artifact.contractName}`);
  return `0x${body}` as Hex;
}

async function deployArtifact(artifact: Artifact, bytecode: Hex, args: readonly unknown[] = []) {
  const hash = await ownerWallet.deployContract({
    abi: artifact.abi,
    bytecode,
    args,
    account: owner,
    chain: localChain,
  } as never);
  const receipt = await publicClient.waitForTransactionReceipt({ hash });
  if (receipt.status !== 'success' || !receipt.contractAddress) {
    throw new Error(`Deployment failed: ${artifact.contractName} ${hash}`);
  }
  return { address: receipt.contractAddress, hash, gasUsed: receipt.gasUsed, blockNumber: receipt.blockNumber };
}

function jsonSafe(_key: string, value: unknown): unknown {
  return typeof value === 'bigint' ? value.toString() : value;
}

async function main() {
  if (await publicClient.getChainId() !== chainId) throw new Error('Refusing to use a non-local chain');
  const linkedLibraries = new Map<string, Address>();
  const libraries: Artifact[] = [
    EngineBloxArtifact as Artifact,
    GuardDefinitionsArtifact as Artifact,
    RbacDefinitionsArtifact as Artifact,
    OwnershipDefinitionsArtifact as Artifact,
  ];
  const deployments: Record<string, { address: Address; transactionHash: Hex; gasUsed: string; blockNumber: string }> = {};

  for (const artifact of libraries) {
    const deployment = await deployArtifact(artifact, artifact.bytecode);
    linkedLibraries.set(artifact.contractName, deployment.address);
    deployments[artifact.contractName] = {
      address: deployment.address,
      transactionHash: deployment.hash,
      gasUsed: deployment.gasUsed.toString(),
      blockNumber: deployment.blockNumber.toString(),
    };
  }

  const implementation = await deployArtifact(
    BasicAccountArtifact as Artifact,
    linkedBytecode(BasicAccountArtifact as Artifact, linkedLibraries),
  );
  deployments.BasicAccountImplementation = {
    address: implementation.address,
    transactionHash: implementation.hash,
    gasUsed: implementation.gasUsed.toString(),
    blockNumber: implementation.blockNumber.toString(),
  };

  const factoryArtifact = BasicFactoryArtifact as Artifact;
  const factory = await deployArtifact(factoryArtifact, factoryArtifact.bytecode, [implementation.address]);
  deployments.BasicFactory = {
    address: factory.address,
    transactionHash: factory.hash,
    gasUsed: factory.gasUsed.toString(),
    blockNumber: factory.blockNumber.toString(),
  };

  const factoryClient = new BasicFactory(publicClient, ownerWallet, factory.address, localChain, 16_777_216n);
  const mint = await factoryClient.cloneBlox(
    {
      initialOwner: owner,
      broadcaster,
      recovery,
      timeLockPeriodSec: 86_400n,
    },
    { from: owner, gas: 16_777_216n },
  );
  const mintReceipt = await mint.wait();
  const accountAddress = factoryClient.cloneAddressFromReceipt(mintReceipt);
  if (!accountAddress) throw new Error('Official BasicFactory mint had no BloxCloned event');
  if (!(await factoryClient.isClone(accountAddress))) throw new Error('Minted account is not a clone of this BasicFactory');
  await assertOwnedAccount(publicClient, accountAddress, owner);

  const account = new SecureOwnable(publicClient, ownerWallet, accountAddress, localChain);
  const rbac = new RuntimeRBAC(publicClient, ownerWallet, accountAddress, localChain);
  const guard = new GuardController(publicClient, ownerWallet, accountAddress, localChain);
  const supportedRoles = await rbac.getSupportedRoles();
  const roleReadback = await Promise.all(supportedRoles.map(async (roleHash) => ({
    roleHash,
    role: await rbac.getRole(roleHash),
    wallets: await rbac.getAuthorizedWallets(roleHash),
  })));

  const evidence = {
    evidenceVersion: 'particlecs-local-account-v1',
    environment: 'LOCAL_ANVIL_ONLY',
    chainId,
    rpcUrl,
    packages: { sdk: '2.0.2', contracts: '2.0.0', viem: '2.58.10' },
    deployments,
    account: {
      address: accountAddress,
      transactionHash: mintReceipt.transactionHash,
      blockNumber: mintReceipt.blockNumber.toString(),
      gasUsed: mintReceipt.gasUsed.toString(),
      owner: await account.owner(),
      broadcasters: await account.getBroadcasters(),
      recovery: await account.getRecovery(),
      timeLockPeriodSec: (await account.getTimeLockPeriodSec()).toString(),
      initialized: await account.initialized(),
      isFactoryClone: await factoryClient.isClone(accountAddress),
      accountInterface: await account.supportsSecureOwnableInterface(),
      roles: roleReadback,
      identities: {
        administrator: owner,
        broadcaster,
        operator,
        reviewer,
        recovery,
      },
      supportedFunctions: await rbac.getSupportedFunctions(),
      supportedOperationTypes: await rbac.getSupportedOperationTypes(),
      guardInterface: await guard.supportsGuardControllerInterface(),
    },
    officialArtifactManifest: keccak256(new TextEncoder().encode(JSON.stringify({
      engine: EngineBloxArtifact.contractName,
      basicAccount: BasicAccountArtifact.contractName,
      basicFactory: BasicFactoryArtifact.contractName,
      guardDefinitions: GuardDefinitionsArtifact.contractName,
      rbacDefinitions: RbacDefinitionsArtifact.contractName,
      ownershipDefinitions: OwnershipDefinitionsArtifact.contractName,
    }))),
  };

  mkdirSync(evidenceDir, { recursive: true });
  const output = resolve(evidenceDir, 'basic-account.json');
  writeFileSync(output, `${JSON.stringify(evidence, jsonSafe, 2)}\n`);
  console.log(JSON.stringify({ output, ...evidence }, jsonSafe, 2));
}

main().catch((error: unknown) => {
  console.error(error);
  process.exitCode = 1;
});
