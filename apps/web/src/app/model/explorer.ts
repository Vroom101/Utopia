export interface ChainRef { scope: 'LOCAL' | 'PUBLIC' | 'UNKNOWN'; label: string; href: string | null }

const PUBLIC: Record<number, { name: string; base: string }> = {
  1: { name: 'Ethereum Mainnet', base: 'https://etherscan.io/tx/' },
  11155111: { name: 'Ethereum Sepolia', base: 'https://sepolia.etherscan.io/tx/' },
};
const LOCAL = new Set([31337, 1337]);

/** Public explorer links exist only for genuine public chains and well-formed transaction hashes. */
export function chainRef(chainId: number | string, txHash: string): ChainRef {
  const id = Number(chainId);
  if (LOCAL.has(id)) return { scope: 'LOCAL', label: `Local chain ${id} (not public)`, href: null };
  const known = PUBLIC[id];
  if (!known) return { scope: 'UNKNOWN', label: `Chain ${String(chainId)} (no explorer)`, href: null };
  const valid = /^0x[0-9a-fA-F]{64}$/.test(txHash);
  return { scope: 'PUBLIC', label: known.name, href: valid ? known.base + txHash : null };
}
