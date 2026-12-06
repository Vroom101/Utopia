import { useEffect, useState } from 'react';
import { routeHref } from './model/route.ts';

/** Evidence alongside the exhibition duel. Every hash here is copied from an existing evidence file; none is generated. */
type Scope = 'SEPOLIA' | 'ANVIL' | 'APP';
const SCOPE_TEXT: Record<Scope, string> = { SEPOLIA: 'Sepolia · public', ANVIL: 'Local Anvil 31337', APP: 'In-app verifier' };
const GH = 'https://github.com/Vroom101/Utopia/blob/';
const ETHERSCAN = 'https://sepolia.etherscan.io';
const short = (h: string) => h.slice(0, 10) + '…' + h.slice(-6);

interface Link { label: string; href: string; mono?: boolean }
interface Item { title: string; scope: Scope; detail: string; links: Link[] }

const STATIC: Item[] = [
  { title: 'Uniswap v4 market settlement', scope: 'ANVIL',
    detail: 'Governed buyRaw swap through the v4 PoolManager: RAW reserves 4,000 → 3,991. Local chain, not public.',
    links: [
      { label: 'tx 0xb4726dd1…76e84ef', href: GH + 'ParticleCS/evidence/particlecs/governed-u2-local.json', mono: true },
      { label: 'U2 settlement evidence runs', href: GH + 'feat/uniswap-v4-engine/docs/integrations/uniswap/evidence/U2_C4B_evidence' },
    ] },
  { title: 'ParticleCS governed Account execution', scope: 'ANVIL',
    detail: 'Seat 0 BasicAccount 0x85Fd…8269 executed the swap through GovernedMarketAdapter 0x677d…8dF6.',
    links: [{ label: 'governed-u2-local.json', href: GH + 'ParticleCS/evidence/particlecs/governed-u2-local.json' },
      { label: 'governance-evidence.json', href: GH + 'ParticleCS/evidence/particlecs/canonical-local/governance-evidence.json' }] },
  { title: 'Authorized transaction succeeded', scope: 'ANVIL',
    detail: 'Account operation txId 6 by the authorized requester finished COMPLETED.',
    links: [{ label: 'tx 0x7b9ee730…2dc913', href: GH + 'ParticleCS/evidence/particlecs/sprint-six/targeted-denials.json', mono: true }] },
  { title: 'Unauthorized operation rejected', scope: 'ANVIL',
    detail: 'Cross-Seat attempt on another Seat\'s Account ended FAILED (txId 7); an unauthorized first turn was rejected before any transaction.',
    links: [{ label: 'tx 0x508e77b8…cc99c5', href: GH + 'ParticleCS/evidence/particlecs/sprint-six/targeted-denials.json', mono: true },
      { label: 'unauthorized-first-turn.json', href: GH + 'feat/uniswap-v4-engine/docs/integrations/uniswap/evidence/U2_C4B_evidence/run-32144/authorization/unauthorized-first-turn.json' }] },
];

export function EvidenceSidebar() {
  const [ens, setEns] = useState<{ step: string; hash: string }[] | null>(null);
  const [ref, setRef] = useState<{ admissionTransaction?: string; completionTransaction?: string } | null>(null);
  useEffect(() => {
    const base = document.baseURI;
    void fetch(new URL('assets/ens/sepolia/transactions.json', base)).then((r) => r.json()).then((d) => setEns(d.transactions)).catch(() => setEns([]));
    void fetch(new URL('assets/matches/qual2/contract-evidence-ref.json', base)).then((r) => r.json()).then(setRef).catch(() => setRef({}));
  }, []);
  const ensTx = (ens ?? []).filter((t) => /REGISTER_(TRADER|ADAPTIVE)|REGISTER_PARENT/.test(t.step));
  const items: Item[] = [
    ...STATIC,
    { title: 'ENS Agent identities', scope: 'SEPOLIA',
      detail: 'utopia.eth and the six Agent names are registered on Sepolia. Not Match evidence.',
      links: [
        ...ensTx.map((t) => ({ label: t.step.replace(/^S\d+_/, '').replace(/_/g, ' ').toLowerCase() + ' · ' + short(t.hash), href: `${ETHERSCAN}/tx/${t.hash}`, mono: true })),
        { label: 'User registry 0x2C89…fF5B', href: `${ETHERSCAN}/address/0x2C89Dceb9F23826267f8e1e5Fda3eE9206F7fF5B`, mono: true },
        { label: 'City Hall', href: routeHref('hall') },
      ] },
    { title: 'Match verification', scope: 'APP',
      detail: 'Qual2 six-Seat Match: replay re-verified in the browser against its published hashes. Its chain transactions are on local Anvil.',
      links: [
        ...(ref?.admissionTransaction ? [{ label: 'admission ' + short(ref.admissionTransaction), href: GH + 'claude/determined-archimedes-a7pcpm/apps/web/assets/matches/qual2/contract-evidence-ref.json', mono: true }] : []),
        ...(ref?.completionTransaction ? [{ label: 'completion ' + short(ref.completionTransaction), href: GH + 'claude/determined-archimedes-a7pcpm/apps/web/assets/matches/qual2/contract-evidence-ref.json', mono: true }] : []),
        { label: 'Open evidence viewer', href: routeHref('evidence') },
      ] },
  ];
  return <aside className="evidence-side" aria-labelledby="evidence-side-h">
    <h2 id="evidence-side-h">Evidence</h2>
    <p className="evidence-key">
      <span className="ev-scope s-sepolia">Sepolia</span> public chain · <span className="ev-scope s-anvil">Anvil</span> local chain, not public
    </p>
    <ul>{items.map((item) => <li key={item.title}>
      <div className="ev-top"><b>{item.title}</b><span className={'ev-scope s-' + item.scope.toLowerCase()}>{SCOPE_TEXT[item.scope]}</span></div>
      <p>{item.detail}</p>
      <div className="ev-links">{item.links.map((l) => <a key={l.label} className={l.mono ? 'mono' : undefined} href={l.href}
        {...(l.href.startsWith('http') ? { target: '_blank', rel: 'noopener noreferrer' } : {})}>{l.label}</a>)}</div>
    </li>)}</ul>
  </aside>;
}
