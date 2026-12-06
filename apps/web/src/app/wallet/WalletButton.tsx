import { useEffect, useId, useRef, useState } from 'react';
import { routeHref } from '../model/route.ts';
import { useWallet } from './WalletContext.tsx';
import { SEPOLIA, shortAddress } from './wallet.ts';

/** Masthead wallet control: Connect MetaMask, then a panel with address, network, balance, sign-in and disconnect. */
export function WalletButton() {
  const w = useWallet();
  const [open, setOpen] = useState(false);
  const panel = useId();
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (event: Event) => {
      if (event instanceof KeyboardEvent ? event.key === 'Escape' : !root.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener('keydown', close);
    document.addEventListener('pointerdown', close);
    return () => { document.removeEventListener('keydown', close); document.removeEventListener('pointerdown', close); };
  }, [open]);

  if (w.availability === 'detecting') return <span className="wallet-btn primary is-muted" aria-live="polite">Connect Wallet</span>;
  if (w.availability === 'none') {
    // No injected wallet in this browser: the same button leads to the MetaMask install page.
    return <a className="wallet-btn primary" href="https://metamask.io/download/" target="_blank" rel="noopener noreferrer" title="No wallet found: install MetaMask">Connect Wallet</a>;
  }
  if (!w.address) {
    return <div className="wallet" ref={root}>
      <button type="button" className="wallet-btn primary" onClick={() => void w.connect()} disabled={w.busy === 'connect'}>
        {w.busy === 'connect' ? 'Check MetaMask…' : 'Connect Wallet'}
      </button>
      {w.error && <p className="wallet-error" role="alert">{w.error}</p>}
    </div>;
  }
  const onSepolia = w.chainId === SEPOLIA.chainId;
  return <div className="wallet" ref={root}>
    <button type="button" className="wallet-btn" aria-expanded={open} aria-controls={panel} onClick={() => setOpen((v) => !v)}>
      <span className={'wallet-dot' + (onSepolia ? ' ok' : ' warn')} aria-hidden="true" />
      <span className="wallet-addr">{shortAddress(w.address)}</span>
      <span className="visually-hidden">{onSepolia ? ', Sepolia' : ', wrong network'}{w.session ? ', signed in' : ''}</span>
    </button>
    {open && <div className="wallet-panel" id={panel} role="group" aria-label="Wallet">
      <dl>
        <div><dt>Account</dt><dd><a href={`${SEPOLIA.explorer}/address/${w.address}`} target="_blank" rel="noopener noreferrer" className="mono">{shortAddress(w.address)}</a>
          <button type="button" className="link-btn" onClick={() => void navigator.clipboard?.writeText(w.address!)}>Copy</button></dd></div>
        <div><dt>Network</dt><dd>{onSepolia ? <span className="tag ok">Sepolia · 11155111</span>
          : <><span className="tag warn">Chain {w.chainId ?? '?'}</span> <button type="button" className="link-btn" disabled={w.busy === 'switch'} onClick={() => void w.switchToSepolia()}>Switch to Sepolia</button></>}</dd></div>
        <div><dt>Balance</dt><dd className="mono">{w.balanceEth === null ? '—' : `${w.balanceEth} ${onSepolia ? 'SepoliaETH' : 'ETH'}`}
          <button type="button" className="link-btn" onClick={() => void w.refreshBalance()}>Refresh</button></dd></div>
        <div><dt>Sign-in</dt><dd>{w.session ? <span className="tag ok">Signed in · this browser</span>
          : <button type="button" className="link-btn" disabled={w.busy === 'sign'} onClick={() => void w.signIn()}>{w.busy === 'sign' ? 'Check MetaMask…' : 'Sign in (free, no gas)'}</button>}</dd></div>
      </dl>
      {w.error && <p className="wallet-error" role="alert">{w.error}</p>}
      <div className="wallet-actions">
        <a className="btn primary" href={routeHref('me')} onClick={() => setOpen(false)}>My Agents</a>
        <a className="btn" href={routeHref('compare')} onClick={() => setOpen(false)}>Head-to-head</a>
        <button type="button" className="btn" onClick={() => { setOpen(false); void w.disconnect(); }}>Disconnect</button>
      </div>
    </div>}
  </div>;
}
