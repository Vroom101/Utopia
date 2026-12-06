/**
 * Injected-wallet (MetaMask and other EIP-1193 wallets) connection. Wallets are found through EIP-6963 announcements, with
 * window.ethereum as the fallback. Nothing here sends a transaction: the app reads the address, network and balance, asks
 * the wallet to switch to Sepolia when the user clicks, and requests EIP-191 message signatures for sign-in and admission.
 */
export const SEPOLIA = { chainId: 11155111, hex: '0xaa36a7', name: 'Sepolia', explorer: 'https://sepolia.etherscan.io' } as const;

export interface Eip1193Provider {
  request(args: { method: string; params?: unknown[] | object }): Promise<unknown>;
  on?(event: string, listener: (...args: unknown[]) => void): void;
  removeListener?(event: string, listener: (...args: unknown[]) => void): void;
}
export interface WalletInfo { uuid: string; name: string; icon: string; rdns: string }
export interface DiscoveredWallet { info: WalletInfo; provider: Eip1193Provider }

const ADDRESS = /^0x[0-9a-fA-F]{40}$/;

/** EIP-6963: collect wallets that announce themselves; falls back to window.ethereum. */
export function discoverWallets(onChange: (wallets: DiscoveredWallet[]) => void): () => void {
  const found = new Map<string, DiscoveredWallet>();
  const emit = () => onChange([...found.values()]);
  const announce = (event: Event) => {
    const detail = (event as CustomEvent<DiscoveredWallet>).detail;
    if (!detail?.info?.uuid || typeof detail.provider?.request !== 'function') return;
    found.set(detail.info.uuid, detail);
    emit();
  };
  window.addEventListener('eip6963:announceProvider', announce);
  window.dispatchEvent(new Event('eip6963:requestProvider'));
  const legacy = (window as unknown as { ethereum?: Eip1193Provider & { isMetaMask?: boolean } }).ethereum;
  const fallback = setTimeout(() => {
    if (!found.size && legacy && typeof legacy.request === 'function') {
      found.set('injected', { info: { uuid: 'injected', name: legacy.isMetaMask ? 'MetaMask' : 'Browser wallet', icon: '', rdns: legacy.isMetaMask ? 'io.metamask' : 'injected' }, provider: legacy });
      emit();
    }
  }, 350);
  return () => { clearTimeout(fallback); window.removeEventListener('eip6963:announceProvider', announce); };
}

/** MetaMask first, then any other announced wallet. */
export const preferredWallet = (wallets: DiscoveredWallet[]) => wallets.find((w) => w.info.rdns === 'io.metamask') ?? wallets[0];

export function parseAccounts(value: unknown): `0x${string}`[] {
  return Array.isArray(value) ? value.filter((a): a is `0x${string}` => typeof a === 'string' && ADDRESS.test(a)) : [];
}
export function parseChainId(value: unknown): number | null {
  if (typeof value !== 'string' || !/^0x[0-9a-f]+$/i.test(value)) return null;
  const id = Number.parseInt(value, 16);
  return Number.isSafeInteger(id) ? id : null;
}
/** Wei (hex quantity) to a short ETH string, without floating-point rounding of the integer part. */
export function formatEth(weiHex: unknown, decimals = 4): string | null {
  if (typeof weiHex !== 'string' || !/^0x[0-9a-f]+$/i.test(weiHex)) return null;
  const wei = BigInt(weiHex), unit = 10n ** 18n;
  const whole = wei / unit, frac = (wei % unit).toString().padStart(18, '0').slice(0, decimals).replace(/0+$/, '');
  return frac ? `${whole}.${frac}` : String(whole);
}
export const shortAddress = (address: string) => address.slice(0, 6) + '…' + address.slice(-4);
export const sameAddress = (a?: string | null, b?: string | null) => !!a && !!b && a.toLowerCase() === b.toLowerCase();

/** EIP-4361 (Sign-In with Ethereum) message. Signing it costs no gas and authorizes no transaction. */
export function signInMessage({ domain, uri, address, chainId, nonce, issuedAt }:
  { domain: string; uri: string; address: string; chainId: number; nonce: string; issuedAt: string }): string {
  return `${domain} wants you to sign in with your Ethereum account:\n${address}\n\n` +
    'Sign in to Utopia. This proves you control this address. It costs no gas and approves no transaction.\n\n' +
    `URI: ${uri}\nVersion: 1\nChain ID: ${chainId}\nNonce: ${nonce}\nIssued At: ${issuedAt}`;
}
export function newNonce(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(12));
  return [...bytes].map((b) => b.toString(36).padStart(2, '0')).join('').slice(0, 16);
}
/** EIP-191 personal_sign: hex-encode the UTF-8 message so every wallet signs the exact bytes. */
export const toHexUtf8 = (message: string) => '0x' + [...new TextEncoder().encode(message)].map((b) => b.toString(16).padStart(2, '0')).join('');

/** A wallet error that the user caused (rejected the request) versus one that needs attention. */
export function walletErrorMessage(error: unknown): string {
  const code = (error as { code?: number })?.code;
  if (code === 4001) return 'Request rejected in the wallet.';
  if (code === -32002) return 'A request is already open in the wallet. Open MetaMask to continue.';
  if (code === 4902) return 'Sepolia is not added to this wallet yet.';
  return (error as { message?: string })?.message?.split('\n')[0] ?? 'The wallet did not respond.';
}
