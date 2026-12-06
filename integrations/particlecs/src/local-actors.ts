import type { Address, Chain, PublicClient, WalletClient } from 'viem';
import { createWalletClient, http } from 'viem';

/** Resolves unlocked accounts exposed only by the isolated Anvil JSON-RPC provider. */
export async function localActors(client: PublicClient, minimumCount: number): Promise<Address[]> {
  if (await client.getChainId() !== 31337) throw new Error('Local actors are restricted to Anvil chain 31337');
  const accounts = await client.request({ method: 'eth_accounts', params: [] } as never) as Address[];
  if (accounts.length < minimumCount) throw new Error(`Anvil exposes ${accounts.length} accounts; this workflow needs ${minimumCount}`);
  if (new Set(accounts.map((account) => account.toLowerCase())).size !== accounts.length) throw new Error('Anvil returned duplicate unlocked accounts');
  return accounts;
}

export function localWallet(account: Address, chain: Chain, rpcUrl: string): WalletClient {
  return createWalletClient({ account, chain, transport: http(rpcUrl) });
}
