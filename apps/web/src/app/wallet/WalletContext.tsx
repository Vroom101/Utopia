import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { recoverMessageAddress } from 'viem';
import { discoverWallets, formatEth, newNonce, parseAccounts, parseChainId, preferredWallet, sameAddress, SEPOLIA, signInMessage, toHexUtf8, walletErrorMessage } from './wallet.ts';
import type { DiscoveredWallet } from './wallet.ts';

export interface WalletSession { address: string; chainId: number; issuedAt: string; message: string; signature: string }
export interface WalletState {
  /** 'none': no injected wallet in this browser. */
  availability: 'detecting' | 'none' | 'available';
  walletName: string | null;
  address: `0x${string}` | null;
  chainId: number | null;
  balanceEth: string | null;
  /** Present only after the user signed the sign-in message and the signature recovered to the connected address. */
  session: WalletSession | null;
  busy: 'connect' | 'sign' | 'switch' | null;
  error: string | null;
  connect(): Promise<void>;
  signIn(): Promise<void>;
  switchToSepolia(): Promise<void>;
  disconnect(): Promise<void>;
  refreshBalance(): Promise<void>;
  /** EIP-191 personal_sign by the connected account; used for the ENS controller admission signature. */
  signMessage(message: string): Promise<`0x${string}`>;
}

const Ctx = createContext<WalletState | null>(null);
export function useWallet(): WalletState {
  const value = useContext(Ctx);
  if (!value) throw new Error('useWallet outside WalletProvider');
  return value;
}

const SESSION_KEY = 'utopia.wallet.session.v1';
const DISCONNECTED_KEY = 'utopia.wallet.disconnected.v1';
const readSession = (): WalletSession | null => {
  try { return JSON.parse(sessionStorage.getItem(SESSION_KEY) ?? 'null') as WalletSession | null; } catch { return null; }
};

export function WalletProvider({ children }: { children: ReactNode }) {
  const [wallets, setWallets] = useState<DiscoveredWallet[] | null>(null);
  const wallet = wallets ? preferredWallet(wallets) : undefined;
  const provider = wallet?.provider;
  const [address, setAddress] = useState<`0x${string}` | null>(null);
  const [chainId, setChainId] = useState<number | null>(null);
  const [balanceEth, setBalance] = useState<string | null>(null);
  const [session, setSession] = useState<WalletSession | null>(null);
  const [busy, setBusy] = useState<WalletState['busy']>(null);
  const [error, setError] = useState<string | null>(null);
  const addressRef = useRef(address);
  addressRef.current = address;

  useEffect(() => {
    const stop = discoverWallets(setWallets);
    const none = setTimeout(() => setWallets((current) => current ?? []), 800);
    return () => { stop(); clearTimeout(none); };
  }, []);

  const refreshBalance = useCallback(async () => {
    const account = addressRef.current;
    if (!provider || !account) { setBalance(null); return; }
    try { setBalance(formatEth(await provider.request({ method: 'eth_getBalance', params: [account, 'latest'] }))); }
    catch { setBalance(null); }
  }, [provider]);

  const adopt = useCallback((accounts: `0x${string}`[]) => {
    const next = accounts[0] ?? null;
    setAddress(next);
    addressRef.current = next;
    // A sign-in belongs to one address; switching accounts in the wallet ends it.
    const saved = readSession();
    if (next && saved && sameAddress(saved.address, next)) setSession(saved);
    else { setSession(null); sessionStorage.removeItem(SESSION_KEY); }
  }, []);

  // Silent reconnect (eth_accounts never prompts) unless the user disconnected, plus wallet events.
  useEffect(() => {
    if (!provider) return;
    let live = true;
    const onAccounts = (accounts: unknown) => { adopt(parseAccounts(accounts)); };
    const onChain = (id: unknown) => { setChainId(parseChainId(id)); };
    provider.on?.('accountsChanged', onAccounts);
    provider.on?.('chainChanged', onChain);
    if (localStorage.getItem(DISCONNECTED_KEY) !== '1') {
      void Promise.all([provider.request({ method: 'eth_accounts' }), provider.request({ method: 'eth_chainId' })])
        .then(([accounts, id]) => { if (live) { adopt(parseAccounts(accounts)); setChainId(parseChainId(id)); } })
        .catch(() => undefined);
    }
    return () => { live = false; provider.removeListener?.('accountsChanged', onAccounts); provider.removeListener?.('chainChanged', onChain); };
  }, [provider, adopt]);

  useEffect(() => { void refreshBalance(); }, [address, chainId, refreshBalance]);

  const connect = useCallback(async () => {
    if (!provider) return;
    setBusy('connect'); setError(null);
    try {
      const accounts = parseAccounts(await provider.request({ method: 'eth_requestAccounts' }));
      setChainId(parseChainId(await provider.request({ method: 'eth_chainId' })));
      localStorage.removeItem(DISCONNECTED_KEY);
      adopt(accounts);
    } catch (reason) { setError(walletErrorMessage(reason)); }
    finally { setBusy(null); }
  }, [provider, adopt]);

  const signMessage = useCallback(async (message: string) => {
    if (!provider || !addressRef.current) throw new Error('Connect a wallet first.');
    const signature = await provider.request({ method: 'personal_sign', params: [toHexUtf8(message), addressRef.current] });
    if (typeof signature !== 'string' || !/^0x[0-9a-f]+$/i.test(signature)) throw new Error('The wallet returned no signature.');
    return signature as `0x${string}`;
  }, [provider]);

  const signIn = useCallback(async () => {
    const account = addressRef.current;
    if (!provider || !account) return;
    setBusy('sign'); setError(null);
    try {
      const message = signInMessage({ domain: location.host, uri: location.origin, address: account, chainId: chainId ?? SEPOLIA.chainId, nonce: newNonce(), issuedAt: new Date().toISOString() });
      const signature = await signMessage(message);
      const signer = await recoverMessageAddress({ message, signature }).catch(() => null);
      if (!signer || !sameAddress(signer, account)) throw new Error('The signature could not be verified for the connected address. Sign-in was not completed.');
      const next = { address: account, chainId: chainId ?? SEPOLIA.chainId, issuedAt: new Date().toISOString(), message, signature };
      sessionStorage.setItem(SESSION_KEY, JSON.stringify(next));
      setSession(next);
    } catch (reason) { setError(walletErrorMessage(reason)); }
    finally { setBusy(null); }
  }, [provider, chainId, signMessage]);

  const switchToSepolia = useCallback(async () => {
    if (!provider) return;
    setBusy('switch'); setError(null);
    try {
      try { await provider.request({ method: 'wallet_switchEthereumChain', params: [{ chainId: SEPOLIA.hex }] }); }
      catch (reason) {
        if ((reason as { code?: number })?.code !== 4902) throw reason;
        await provider.request({ method: 'wallet_addEthereumChain', params: [{ chainId: SEPOLIA.hex, chainName: 'Sepolia',
          nativeCurrency: { name: 'Sepolia Ether', symbol: 'ETH', decimals: 18 }, rpcUrls: ['https://ethereum-sepolia-rpc.publicnode.com'], blockExplorerUrls: [SEPOLIA.explorer] }] });
      }
    } catch (reason) { setError(walletErrorMessage(reason)); }
    finally { setBusy(null); }
  }, [provider]);

  const disconnect = useCallback(async () => {
    // MetaMask supports revoking the site's account permission; other wallets keep it, so the app also forgets locally.
    try { await provider?.request({ method: 'wallet_revokePermissions', params: [{ eth_accounts: {} }] }); } catch { /* unsupported */ }
    localStorage.setItem(DISCONNECTED_KEY, '1');
    sessionStorage.removeItem(SESSION_KEY);
    setAddress(null); setSession(null); setBalance(null); setError(null);
  }, [provider]);

  const value = useMemo<WalletState>(() => ({
    availability: wallets === null ? 'detecting' : wallets.length ? 'available' : 'none',
    walletName: wallet?.info.name ?? null, address, chainId, balanceEth, session, busy, error,
    connect, signIn, switchToSepolia, disconnect, refreshBalance, signMessage,
  }), [wallets, wallet, address, chainId, balanceEth, session, busy, error, connect, signIn, switchToSepolia, disconnect, refreshBalance, signMessage]);
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}
