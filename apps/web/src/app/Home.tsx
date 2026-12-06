import { useMemo } from 'react';
import type { ReplayPlayer } from '../replay/player.ts';
import type { RetailReplay } from '../replay/retail.ts';
import { formatGc } from '../replay/presentation.ts';
import { useStrategyNames } from './StrategyNames.tsx';
import { summarizeMatch, standings } from './model/match-summary.ts';
import { routeHref } from './model/route.ts';
import { buildMap } from './town/layout.ts';
import { Town } from './town/Town.tsx';

// The painted valley is only used where its redistribution rights are cleared (internal preview builds).
function valleyStyle(): { backgroundImage: string } | undefined {
  if (typeof __CITY_ATLAS__ !== 'undefined' && !__CITY_ATLAS__) return undefined;
  return { backgroundImage: `url(${new URL('assets/utopia-valley-bg.png', document.baseURI).href})` };
}

export function Home({ doc, player, loading }: { doc: RetailReplay | null; player: ReplayPlayer | null; loading: boolean }) {
  const map = useMemo(() => doc ? buildMap(doc.initialState) : null, [doc]);
  const position = useMemo(() => doc && player ? player.seekRetail('60') : null, [doc, player]);
  const summary = doc ? summarizeMatch(doc) : null;
  const names = useStrategyNames();
  const rows = doc ? standings(doc, names) : [];
  return <main className="home">
    <section className={'valley' + (valleyStyle() ? ' has-image' : '')} style={valleyStyle()} aria-label="Utopia Retail Valley">
      <div className="valley-sky" aria-hidden="true">
        <svg viewBox="0 0 1440 300" preserveAspectRatio="none">
          <circle cx="1120" cy="120" r="46" fill="#ffe9a8" opacity=".95" />
          <polygon points="0,300 0,150 120,70 240,130 380,40 520,120 660,60 820,130 980,30 1140,110 1300,50 1440,100 1440,300" fill="#9db8cf" />
          <polygon points="0,300 0,190 160,120 330,180 520,110 720,175 920,100 1120,170 1300,115 1440,160 1440,300" fill="#6f9fb0" />
          <polygon points="0,300 0,235 220,175 420,225 640,170 860,225 1080,175 1260,220 1440,190 1440,300" fill="#4f8a55" />
          <g fill="#2f6a3c">{Array.from({ length: 46 }, (_, i) => <polygon key={i} points={`${i * 32 + 10},${250 - (i * 7) % 30} ${i * 32 + 2},${278 - (i * 7) % 30} ${i * 32 + 18},${278 - (i * 7) % 30}`} />)}</g>
        </svg>
      </div>
      <div className="valley-river" aria-hidden="true" />
      <div className="valley-city" aria-label="Isometric town preview from the recorded Match">
        {map && position && doc ? <Town map={map} focus={null} autoFit onSelect={() => undefined}
          frame={() => ({ state: position, animation: null, selected: null, catchmentRadius: null, customersVisible: true })} />
          : <p className="home-loading">{loading ? 'Loading the recorded Match…' : 'The recorded Match could not be loaded.'}</p>}
      </div>
      <div className="valley-title">
        <h1>Utopia</h1>
        <span className="valley-sub">RETAIL VALLEY</span>
        <div className="valley-actions">
          <a className="btn primary" href={routeHref('arena')}>Watch Arena</a>
          <a className="btn" href={routeHref('agents')}>Register Agent</a>
          <a className="btn" href={routeHref('agents')}>Agent Directory</a>
        </div>
        <p className="valley-note">Genuine Qual2 replay loads automatically · <a href={routeHref('arena')}>Open a different replay from the Arena</a></p>
      </div>
      <ul className="valley-status" aria-label="Match status">
        <li>Read-only spectator</li><li><b>{summary?.seats ?? 6}</b> Autonomous Agents</li><li><b>{summary?.turns ?? 60}</b> Turns</li><li>Local chain 31337 · Uncalibrated</li>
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
