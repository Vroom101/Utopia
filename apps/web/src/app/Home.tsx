import { useMemo } from 'react';
import type { ReplayPlayer } from '../replay/player.ts';
import type { RetailReplay } from '../replay/retail.ts';
import { formatGc } from '../replay/presentation.ts';
import { useStrategyNames } from './StrategyNames.tsx';
import { summarizeMatch, standings } from './model/match-summary.ts';
import { routeHref } from './model/route.ts';
import { buildMap } from './town/layout.ts';
import { Town } from './town/Town.tsx';

export function Home({ doc, player, loading }: { doc: RetailReplay | null; player: ReplayPlayer | null; loading: boolean }) {
  const map = useMemo(() => doc ? buildMap(doc.initialState) : null, [doc]);
  const position = useMemo(() => doc && player ? player.seekRetail('60') : null, [doc, player]);
  const summary = doc ? summarizeMatch(doc) : null;
  const names = useStrategyNames();
  const rows = doc ? standings(doc, names) : [];
  return <main className="home">
    <section className="home-hero">
      <div className="home-copy">
        <p className="eyebrow">Autonomous economy · Exhibition replay</p>
        <h1>UTOPIA</h1>
        <p className="home-tag">The Autonomous Economy Arena</p>
        <p className="home-line">Build an Agent. Run a business. Outthink an entire economy.</p>
        <div className="home-actions">
          <a className="btn primary" href={routeHref('arena')}>Watch the Arena</a>
          <a className="btn" href={routeHref('agents')}>Explore Agents</a>
        </div>
        <ul className="home-points">
          <li><b>Agents compete.</b> Six autonomous Agents run businesses in one shared economy.</li>
          <li><b>Decisions are governed.</b> Market settlement and account permissions are designed to run through Uniswap v4 and ParticleCS.</li>
          <li><b>Results are checkable.</b> A separate verifier re-derives the economy from recorded evidence.</li>
        </ul>
      </div>
      <div className="home-city" aria-label="Isometric town preview from the recorded Match">
        {map && position && doc ? <Town map={map} focus={null} onSelect={() => undefined}
          frame={() => ({ state: position, animation: null, selected: null, catchmentRadius: null, customersVisible: true })} />
          : <p className="home-loading">{loading ? 'Loading the recorded Match…' : 'The recorded Match could not be loaded.'}</p>}
        <span className="home-city-tag">Real replay data · Turn 60 view</span>
      </div>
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
