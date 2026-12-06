import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { formatGc } from '../replay/presentation.ts';
import { resolveAgentIdentity } from '../identity/ens.ts';
import { verifyEnsCity } from './model/ens-city.ts';
import type { EnsAgent, EnsCity } from './model/ens-city.ts';
import { refreshAgent, SEPOLIA_PUBLIC_RPC } from './model/ens-live.ts';
import type { LiveResult, Resolver } from './model/ens-live.ts';
import { routeHref } from './model/route.ts';
import { seatColors } from './town/layout.ts';

export interface EnsCityState {
  city?: EnsCity; error?: string; live: Record<string, LiveResult>; refreshing: boolean; refresh: () => void;
}
const Ctx = createContext<EnsCityState>({ live: {}, refreshing: false, refresh: () => undefined });
export const useEnsCity = () => useContext(Ctx);

const short = (v: string | null | undefined, n = 8) => v ? v.slice(0, n + 2) + '…' + v.slice(-6) : '—';

const resolver: Resolver = async (name) => {
  const r = await resolveAgentIdentity(name, 'sepolia', SEPOLIA_PUBLIC_RPC);
  return { blockNumber: r.blockNumber, records: r.records, registration: r.registration ?? null };
};

/** Loads and verifies the Sepolia ENS evidence; cross-checks each Seat's strategy against the verified Qual2 roster. */
export function EnsCityProvider({ strategies, settled, children }: { strategies?: ReadonlyMap<string, string>; settled: boolean; children: ReactNode }) {
  const [state, setState] = useState<{ city?: EnsCity; error?: string }>({});
  const [live, setLive] = useState<Record<string, LiveResult>>({});
  const [refreshing, setRefreshing] = useState(false);
  const cityRef = useRef<EnsCity>();
  useEffect(() => {
    if (!settled) return;
    const controller = new AbortController();
    void (async () => {
      try {
        const base = new URL('assets/ens/sepolia/', document.baseURI).href;
        const get = async (name: string) => {
          const response = await fetch(base + name, { signal: controller.signal });
          if (!response.ok) throw new Error(`${name}: HTTP ${response.status}`);
          return new Uint8Array(await response.arrayBuffer());
        };
        const [manifestBytes, transactionsBytes, checksBytes] = await Promise.all([get('identity-manifest.json'), get('transactions.json'), get('app-reader-checks.json')]);
        const city = await verifyEnsCity({ manifestBytes, transactionsBytes, checksBytes, strategies: strategies && strategies.size ? new Map(strategies) : undefined });
        cityRef.current = city;
        setState({ city });
      } catch (e) { if (!controller.signal.aborted) setState({ error: e instanceof Error ? e.message : String(e) }); }
    })();
    return () => controller.abort();
  }, [strategies, settled]);
  const refresh = useCallback(() => {
    const city = cityRef.current;
    if (!city) return;
    setRefreshing(true);
    void Promise.all(city.agents.map(async (agent) => [agent.name, await refreshAgent(agent, resolver, { control: resolver })] as const))
      .then((rows) => setLive(Object.fromEntries(rows))).finally(() => setRefreshing(false));
  }, []);
  const value = useMemo(() => ({ ...state, live, refreshing, refresh }), [state, live, refreshing, refresh]);
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function ensStatusLabel(result?: LiveResult): { text: string; tone: 'ok' | 'warn' | 'bad' | 'idle' } {
  switch (result?.status) {
    case 'VERIFIED': return { text: 'Verified registration · live read matches', tone: 'ok' };
    case 'LAST_VERIFIED_REFRESH_UNAVAILABLE': return { text: 'Last verified registration · live refresh unavailable', tone: 'warn' };
    case 'RPC_UNAVAILABLE': return { text: 'RPC unavailable', tone: 'warn' };
    case 'CONFIRMED_UNREGISTERED': return { text: 'Confirmed unregistered', tone: 'bad' };
    case 'DIFFERS': return { text: 'Live read differs from verified manifest', tone: 'bad' };
    default: return { text: 'Verified registration · evidence manifest (live refresh not run)', tone: 'idle' };
  }
}

export interface AgentStats { rank: number; profitMgc: string; finalMarkMgc: string; tied: boolean }
const Ext = ({ href, children }: { href: string; children: ReactNode }) => <a href={href} target="_blank" rel="noopener noreferrer">{children}</a>;

export function AgentIdentityFacts({ agent, stats, result }: { agent: EnsAgent; stats?: AgentStats; result?: LiveResult }) {
  const status = ensStatusLabel(result);
  return <>
    <p className={'ens-status ens-' + status.tone} role="status">{status.text}{result && <small> · {result.detail}</small>}</p>
    <dl className="facts compact">
      <div><dt>ENS name</dt><dd>{agent.name} <small>(Sepolia)</small></dd></div>
      <div><dt>Native strategy</dt><dd>{agent.strategy} · Seat {agent.seat}</dd></div>
      <div><dt>Owner</dt><dd title={agent.owner}><Ext href={`https://sepolia.etherscan.io/address/${agent.owner}`}>{short(agent.owner, 6)}</Ext> <small>shared wallet</small></dd></div>
      <div><dt>Expiry</dt><dd>{agent.expiryUtc.slice(0, 10)}</dd></div>
      <div><dt>Artifact commitment</dt><dd title={agent.artifactCommitment}>{short(agent.artifactCommitment, 10)} · {agent.artifactVersion}</dd></div>
      <div><dt>Competition history</dt><dd>{agent.competitionHistory}<small> · local Anvil Qual2 run, not public-chain</small></dd></div>
      <div><dt>Qual2 result</dt><dd>{stats ? `${stats.rank}${stats.tied ? '=' : ''} · ${formatGc(stats.profitMgc)} profit (local Exhibition)` : 'Load the Qual2 Match for statistics'}</dd></div>
      <div><dt>Registration</dt><dd><Ext href={agent.registerTx.url}>{short(agent.registerTx.hash)}</Ext> · block {agent.registerTx.block}</dd></div>
      <div><dt>Records</dt><dd><Ext href={agent.recordsTx.url}>{short(agent.recordsTx.hash)}</Ext> · block {agent.recordsTx.block}</dd></div>
      <div><dt>Governed Account</dt><dd><b className="pending">PENDING</b> <small>no public Account yet</small></dd></div>
      <div><dt>Admission</dt><dd><b className="pending">NOT AVAILABLE</b> <small>fails closed until a Governed Account is published</small></dd></div>
    </dl></>;
}

/** The City Hall management window. `onOpenRegister` is shown in the Arena dock; the full page embeds registration itself. */
export function CityHallPanel({ stats, seat, onSeat, embedded, autoRefresh }: {
  stats?: Record<string, AgentStats>; seat?: string; onSeat?: (seat: string) => void; embedded?: boolean; autoRefresh?: boolean;
}) {
  const { city, error, live, refreshing, refresh } = useEnsCity();
  const [local, setLocal] = useState('0');
  const current = seat ?? local;
  const once = useRef(false);
  useEffect(() => { if (autoRefresh && city && !once.current) { once.current = true; refresh(); } }, [autoRefresh, city, refresh]);
  if (error) return <section className="window city-hall" aria-label="ENS City Hall"><header className="window-title"><h2>ENS City Hall</h2></header>
    <p className="neg">Sepolia identity evidence refused: {error}</p><p className="muted">No ENS identity is shown as verified.</p></section>;
  if (!city) return <section className="window city-hall" aria-label="ENS City Hall"><header className="window-title"><h2>ENS City Hall</h2></header><p className="muted">Verifying the Sepolia identity evidence…</p></section>;
  const agent = city.agents.find((a) => a.seat === current) ?? city.agents[0]!;
  const pick = (value: string) => { setLocal(value); onSeat?.(value); };
  const refreshed = Object.keys(live).length > 0;
  return <section className="window city-hall" aria-label="ENS City Hall">
    <header className="window-title"><h2>ENS City Hall</h2><span className="chip">{city.network} · {city.chainId}</span></header>
    <dl className="facts compact">
      <div><dt>Namespace</dt><dd><b>{city.parent}</b> · {city.agents.length} registered Agent identities</dd></div>
      <div><dt>ENS registry</dt><dd title={city.registry}>{short(city.registry, 10)}</dd></div>
      <div><dt>Resolver</dt><dd title={city.resolver}>{short(city.resolver, 10)}</dd></div>
      <div><dt>Owner wallet</dt><dd title={city.wallet}>{short(city.wallet, 8)} <small>all six names share this one wallet; not six independent participants</small></dd></div>
      <div><dt>Namespace expiry</dt><dd>{city.parentExpiryUtc.slice(0, 10)}</dd></div>
      <div><dt>Application reader</dt><dd>{city.readerChecks.passed}/{city.readerChecks.total} checks passed (live Sepolia, recorded)</dd></div>
    </dl>
    <p className="muted">ENS registration is public Sepolia evidence. Qual2 economic execution ran on a local Anvil chain, and ParticleCS qualification is a separate local run. They are not merged into one public-chain Match.</p>
    <div className="city-hall-actions">
      <button type="button" className="btn" onClick={refresh} disabled={refreshing}>{refreshing ? 'Refreshing…' : refreshed ? 'Refresh identities again' : 'Refresh identities from Sepolia'}</button>
      <small>Reads {new URL(SEPOLIA_PUBLIC_RPC).host}; retries up to 3×. A failed read never means unregistered.</small>
    </div>
    <h3>Registered Agents</h3>
    <ul className="city-hall-agents" role="list">{city.agents.map((a) => {
      const s = ensStatusLabel(live[a.name]);
      return <li key={a.name}><button type="button" aria-pressed={a.seat === agent.seat} onClick={() => pick(a.seat)} style={{ borderLeftColor: seatColors[Number(a.seat)] }}>
        <b>{a.name}</b><small>Seat {a.seat} · {a.strategy}</small><span className={'ens-dot ens-' + s.tone} title={s.text} /></button></li>;
    })}</ul>
    <h3>{agent.name}</h3>
    <AgentIdentityFacts agent={agent} stats={stats?.[agent.seat]} result={live[agent.name]} />
    <details><summary>All {city.transactions.length} Sepolia transactions</summary>
      <ol className="trade-list">{city.transactions.map((t) => <li key={t.hash}><span><b>{t.step.replace(/^S\d+_/, '').replaceAll('_', ' ').toLowerCase()}</b> · {t.functionName} · block {t.block}</span> <Ext href={t.url}>{short(t.hash)}</Ext></li>)}</ol></details>
    <div className="city-hall-register">
      <h3>Register an Agent</h3>
      <p className="muted">Registration needs an ENS name with agentcapital.* records, a Governed Account and a signed admission. No public Governed Account exists yet, so authenticated admission is unavailable and fails closed; previews are never admission.</p>
      {embedded && <a className="btn primary" href={routeHref('hall') + '/register'}>Open registration</a>}
    </div>
  </section>;
}
