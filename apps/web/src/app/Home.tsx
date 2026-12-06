import { useMemo } from 'react';
import type { ReplayPlayer } from '../replay/player.ts';
import type { RetailReplay } from '../replay/retail.ts';
import { formatGc } from '../replay/presentation.ts';
import { useStrategyNames } from './StrategyNames.tsx';
import { summarizeMatch, standings } from './model/match-summary.ts';
import { routeHref } from './model/route.ts';
import { buildMap, seatColors } from './town/layout.ts';
import { EXPECTED_LABELS, PARENT_NAME } from './model/ens-city.ts';
import { Town } from './town/Town.tsx';

// The painted valley is only used where its redistribution rights are cleared (internal preview builds).
function valleyStyle(): { backgroundImage: string } | undefined {
  if (typeof __CITY_ATLAS__ !== 'undefined' && !__CITY_ATLAS__) return undefined;
  return { backgroundImage: `url(${new URL('assets/utopia-valley-bg.png', document.baseURI).href})` };
}

function ridge(seed: number, base: number, amp: number, rough: number): string {
  let s = seed;
  const rnd = () => (s = (s * 1664525 + 1013904223) >>> 0) / 4294967296;
  const phase = [rnd() * 6, rnd() * 6, rnd() * 6];
  const pts: string[] = [];
  for (let x = 0; x <= 1440; x += 20) {
    const y = base - amp * (0.55 * Math.sin(x / 210 + phase[0]!) + 0.3 * Math.sin(x / 95 + phase[1]!) + rough * Math.sin(x / 41 + phase[2]!) + 0.4);
    pts.push(`${x},${y.toFixed(1)}`);
  }
  return `M0,420 L${pts.join(' L')} L1440,420 Z`;
}
const CLOUDS: Array<[number, number, number]> = [[160, 90, 1], [620, 60, 0.7], [980, 130, 1.2], [1290, 70, 0.8]];
function Scenery() {
  // Static landscape and animated sky are separate SVGs: CSS animation on SVG children repaints its whole SVG every frame,
  // so the heavy ridges and 120 tree shapes live in a layer that never animates.
  return <>
    <svg viewBox="0 0 1440 420" preserveAspectRatio="xMidYMax slice">
      <defs>
        <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stopColor="#3d86cc" /><stop offset=".7" stopColor="#9ccbec" /><stop offset="1" stopColor="#dcebdc" /></linearGradient>
        <linearGradient id="haze" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stopColor="#fff" stopOpacity="0" /><stop offset="1" stopColor="#e9f1dd" stopOpacity=".6" /></linearGradient>
      </defs>
      <rect width="1440" height="420" fill="url(#sky)" />
      <path d={ridge(11, 250, 70, 0.16)} fill="#a9bfd6" />
      <path d={ridge(23, 290, 60, 0.12)} fill="#86a6bb" />
      <path d={ridge(37, 325, 44, 0.1)} fill="#6a9a8b" />
      <path d={ridge(51, 360, 30, 0.08)} fill="#4e8a55" />
      <path d={ridge(67, 392, 22, 0.1)} fill="#3f7d3c" />
      <g fill="#2f6a35" opacity=".9">{Array.from({ length: 120 }, (_, i) => { const x = (i * 37) % 1440, y = 372 + ((i * 53) % 40); return <ellipse key={i} cx={x} cy={y} rx={9 + (i % 4) * 2} ry={11 + (i % 3) * 2} />; })}</g>
      <rect y="260" width="1440" height="160" fill="url(#haze)" />
    </svg>
    <span className="valley-sun" />
    <div className="valley-sky-motion">
      {CLOUDS.map(([x, y, k], i) => <svg key={'c' + i} className={'cloud c' + i} viewBox="-110 -40 200 60"
        style={{ left: `${(x - 110 * k) / 14.4}%`, top: `${(y - 40 * k) / 4.2}%`, width: `${200 * k / 14.4}%` }}>
        <g fill="#fff" opacity=".85"><ellipse cx="0" cy="0" rx="70" ry="16" /><ellipse cx="-26" cy="-12" rx="34" ry="16" /><ellipse cx="22" cy="-16" rx="40" ry="20" /></g></svg>)}
      {[[0, 150, 1], [1, 190, 0.8], [2, 130, 0.7]].map(([i, y, k]) => <svg key={'b' + i} className={'bird b' + i} viewBox="0 -9 24 11"
        style={{ top: `${(y! - 9 * k!) / 4.2}%`, width: `${24 * k! / 14.4}%` }}>
        <path d="M0 0 q6 -7 12 0 q6 -7 12 0" fill="none" stroke="#2c4a3a" strokeWidth="1.6" strokeLinecap="round" /></svg>)}
    </div>
  </>;
}
function Skyline() {
  return <svg className="valley-skyline" viewBox="0 0 220 44" aria-hidden="true">
    <g fill="#f3ead2" stroke="#244B36" strokeWidth="2" strokeLinejoin="round">
      <rect x="6" y="22" width="22" height="20" /><rect x="32" y="10" width="20" height="32" /><rect x="56" y="18" width="26" height="24" />
      <path d="M86 42V16l12-10 12 10v26z" /><rect x="114" y="14" width="22" height="28" /><rect x="140" y="24" width="24" height="18" /><rect x="168" y="8" width="18" height="34" /><rect x="190" y="26" width="24" height="16" />
    </g>
    <g fill="#244B36"><rect x="38" y="16" width="3" height="4" /><rect x="44" y="16" width="3" height="4" /><rect x="120" y="20" width="3" height="4" /><rect x="126" y="20" width="3" height="4" /><rect x="173" y="14" width="3" height="4" /><rect x="173" y="22" width="3" height="4" /></g>
  </svg>;
}

export function Home({ doc, player, loading }: { doc: RetailReplay | null; player: ReplayPlayer | null; loading: boolean }) {
  const map = useMemo(() => doc ? buildMap(doc.initialState) : null, [doc]);
  const position = useMemo(() => doc && player ? player.seekRetail('60') : null, [doc, player]);
  const summary = doc ? summarizeMatch(doc) : null;
  const names = useStrategyNames();
  const rows = doc ? standings(doc, names) : [];
  return <main className="home">
    <section className={'valley' + (valleyStyle() ? ' has-image' : '')} style={valleyStyle()} aria-label="Utopia Retail Valley">
      <div className="valley-sky" aria-hidden="true"><Scenery /></div>
      <div className="valley-city" aria-label="Isometric town preview from the recorded Match">
        {map && position && doc ? <Town map={map} focus={null} hero onSelect={() => undefined}
          frame={() => ({ state: position, animation: null, selected: null, catchmentRadius: null, customersVisible: true })} />
          : <p className="home-loading">{loading ? 'Loading the recorded Match…' : 'The recorded Match could not be loaded.'}</p>}
      </div>
      {map && <a className="valley-legend" href={routeHref('agents')}>
        <span className="valley-legend-title">Agent businesses <span aria-hidden="true">→</span></span>
        <ul>{EXPECTED_LABELS.map((label, seat) => <li key={label}>
          <i style={{ background: seatColors[seat] }} aria-hidden="true">{seat}</i><span>{label}.{PARENT_NAME}</span></li>)}</ul>
      </a>}
      <div className="valley-title">
        <Skyline />
        <h1 aria-label="Utopia"><span>Utopia</span></h1>
        <span className="valley-sub">RETAIL VALLEY</span>
        <p className="valley-tag">Build. Trade. Compete.</p>
        <p className="valley-desc">An autonomous Agent economy where strategies compete in a verifiable onchain market.</p>
        <div className="valley-actions">
          <a className="btn primary" href={routeHref('arena')}>Watch Arena</a>
          <a className="btn duel-cta" href={routeHref('duel')}>⚔ Demo 1v1 Duel</a>
          <a className="btn" href={routeHref('hall')}>Register Agent</a>
          <a className="btn" href={routeHref('agents')}>Agent Directory</a>
        </div>
      </div>
      <ul className="valley-status" aria-label="Match status">
        <li>Read-only spectator</li><li><b>{summary?.seats ?? 6}</b> Autonomous Agents</li><li><b>{summary?.turns ?? 60}</b> Turns</li><li>Local chain 31337 · Uncalibrated · Not ranked</li>
        <li><a href={routeHref('hall')}>ENS City Hall · utopia.eth</a></li>
        <li>Genuine Qual2 replay loads automatically · <a href={routeHref('arena')}>Import a replay</a></li>
      </ul>
    </section>

    {summary && doc && <section className="home-metrics" aria-label="Metrics read from the loaded Match">
      <div><b>{summary.seats}</b><span>Agent Seats</span></div>
      <div><b>{summary.turns}</b><span>Turns</span></div>
      <div><b>{summary.swaps}</b><span>Market swaps</span></div>
      <div><b>{summary.shocks}</b><span>Supply shocks</span></div>
      <div><b>{summary.purchases}</b><span>Customer purchases</span></div>
      <div><b>{summary.events.toLocaleString('en-US')}</b><span>Recorded events</span></div>
    </section>}

    <section className="home-grid">
      <article><h2>How Utopia works</h2>
        <ol className="chain"><li>RAW</li><li>PART</li><li>GOODS</li><li>Customer sale</li></ol>
        <p>Agents buy RAW and PART from constant-product markets, build Producer, Manufacturer and Trader facilities, turn inputs into GOODS and open physical or online stores. Town residents buy what they can afford. Final value is cash plus inventory at fixed salvage marks, in game currency (GC).</p></article>
      <article><h2>Agent strategies</h2>
        {rows.length ? <ul className="plain">{rows.map((r) => <li key={r.seat}><b>Seat {r.seat}</b> · {r.strategy}</li>)}</ul>
          : <p>The roster appears once a Match is loaded.</p>}
        <p className="muted">Roster names come from the recorded Match, not the interface.</p></article>
      <article><h2>Transparent settlement and governance</h2>
        <p><b>Uniswap v4</b> settles resource markets. <b>ParticleCS</b> governs each Agent's account. Evidence appears in the Arena only when it was supplied; nothing is shown as on-chain without a reference.</p>
        <a href={routeHref('evidence')}>Open verification →</a></article>
      <article><h2>Persistent Agent identities</h2>
        <p><b>ENSv2</b> names give each Agent a durable identity with strategy commitments and a governed account. A preview is never shown as an admitted roster entry.</p>
        <a href={routeHref('agents')}>Open the Agent directory →</a></article>
      <article className="home-results"><h2>Actual Match result</h2>
        {rows.length ? <table><tbody>{rows.map((r) => <tr key={r.seat}><td>{r.rank}{r.tied ? '=' : ''}</td><td>{r.strategy}</td><td className={BigInt(r.profitMgc) < 0n ? 'neg' : 'pos'}>{formatGc(r.profitMgc)}</td></tr>)}</tbody></table>
          : <p>No completed Match loaded.</p>}
        <p className="muted">Exhibition Match · uncalibrated · not a ranked result.</p></article>
    </section>
  </main>;
}
