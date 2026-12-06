import { useEffect, useMemo, useState } from 'react';
import type { ReplayPlayer } from '../replay/player.ts';
import type { RetailReplay } from '../replay/retail.ts';
import { formatGc } from '../replay/presentation.ts';
import { useEnsCity } from './EnsCity.tsx';
import { seatRecords } from './model/head-to-head.ts';
import { routeHref } from './model/route.ts';
import { useStrategyNames } from './StrategyNames.tsx';
import { buildMap, seatColors } from './town/layout.ts';
import { Town } from './town/Town.tsx';
import { EvidenceSidebar } from './EvidenceSidebar.tsx';

const LAST = 60;
const big = (v: unknown) => { try { return BigInt(String(v ?? '0')); } catch { return 0n; } };
const gc = (v: bigint) => formatGc(v.toString());

interface Tally { revenue: bigint; units: bigint; swaps: number; actions: number }
/** Cumulative per-turn tallies for the two Seats, read from the recorded events. */
function tallies(doc: RetailReplay, seats: string[]) {
  const out = new Map<string, Tally[]>(seats.map((s) => [s, Array.from({ length: LAST + 1 }, () => ({ revenue: 0n, units: 0n, swaps: 0, actions: 0 }))]));
  for (const e of doc.events) {
    const p = e.payload as Record<string, unknown> & { seat?: string };
    const rows = p.seat === undefined ? undefined : out.get(String(p.seat));
    if (!rows) continue;
    const row = rows[Math.min(LAST, Number(e.turn))]!;
    if (e.type === 'NPC_PURCHASED') { row.revenue += big(p.askMgc) * big(p.qty); row.units += big(p.qty); }
    else if (e.type === 'SWAP_EXECUTED') row.swaps++;
    else if (e.type === 'ACTION_ACCEPTED') row.actions++;
  }
  for (const rows of out.values()) for (let t = 1; t <= LAST; t++) {
    const a = rows[t]!, b = rows[t - 1]!;
    a.revenue += b.revenue; a.units += b.units; a.swaps += b.swaps; a.actions += b.actions;
  }
  return out;
}

export function DuelPage({ doc, player, loading }: { doc: RetailReplay | null; player: ReplayPlayer | null; loading: boolean }) {
  const names = useStrategyNames();
  const { city } = useEnsCity();
  const [seats, setSeats] = useState<[string, string]>(['4', '5']);   // Trader vs Adaptive by default
  const [turn, setTurn] = useState(0);
  const [playing, setPlaying] = useState(false);
  const map = useMemo(() => doc ? buildMap(doc.initialState) : null, [doc]);
  const position = useMemo(() => player ? player.seekRetail(String(turn)) : null, [player, turn]);
  const finals = useMemo(() => doc ? seatRecords(doc, names) : null, [doc, names]);
  const tally = useMemo(() => doc ? tallies(doc, seats) : null, [doc, seats]);
  const start = useMemo(() => new Map((doc?.initialState.seats ?? []).map((s, i) => [String(i), big(s.cashMgc)])), [doc]);

  useEffect(() => {
    if (!playing) return;
    const id = setInterval(() => setTurn((t) => { if (t >= LAST) { setPlaying(false); return t; } return t + 1; }), 420);
    return () => clearInterval(id);
  }, [playing]);

  if (!doc || !player || !map || !position || !finals || !tally) {
    return <main className="page"><section className="card"><h1>Demo 1v1 Duel</h1><p>{loading ? 'Loading the recorded Match…' : 'The recorded Match could not be loaded.'}</p></section></main>;
  }
  const ens = (s: string) => city?.agents.find((a) => a.seat === s)?.name ?? `Seat ${s}`;
  const done = turn >= LAST;
  const card = (s: string) => {
    const seat = position.seats.find((x) => x.seatId === s);
    const cash = big(seat?.cashMgc);
    const t = tally.get(s)![turn]!;
    const f = finals.get(s)!;
    return { s, cash, change: cash - (start.get(s) ?? 0n), t, f };
  };
  const [A, B] = seats.map(card) as [ReturnType<typeof card>, ReturnType<typeof card>];
  const leader = done ? (A.f.profitMgc === B.f.profitMgc ? null : A.f.profitMgc > B.f.profitMgc ? A : B)
    : (A.cash === B.cash ? null : A.cash > B.cash ? A : B);
  const pick = (i: 0 | 1, s: string) => { setSeats((p) => { const n: [string, string] = [...p]; n[i] = s; if (n[0] === n[1]) n[1 - i] = p[i]; return n; }); };

  return <main className="page duel-page">
    <header className="duel-head">
      <div>
        <h1>Demo 1v1 Duel</h1>
        <p className="duel-label"><b>Illustrative exhibition duel.</b> Both Agents are read from one recorded six-Seat Match (Qual2, local chain 31337). This is not a separately run or verified competitive Match.</p>
      </div>
      <div className="duel-controls" role="group" aria-label="Duel playback">
        <button type="button" className="btn primary" onClick={() => { if (done) setTurn(0); setPlaying(true); }} disabled={playing}>{turn === 0 ? 'Start Duel' : done ? 'Start again' : 'Resume'}</button>
        <button type="button" className="btn" onClick={() => setPlaying(false)} disabled={!playing}>Pause</button>
        <button type="button" className="btn" onClick={() => { setTurn(0); setPlaying(true); }}>Replay</button>
        <span className="duel-turn" aria-live="polite">Turn <b>{turn}</b> / {LAST}</span>
      </div>
    </header>
    <div className="duel-layout">
      <div className="duel-main">
        <div className="duel-board">
          {[A, B].map((x, i) => <section key={x.s} className={'duel-agent' + (leader === x ? ' is-leading' : '')} style={{ borderTopColor: seatColors[Number(x.s)] }}>
            <label className="duel-pick"><span>Agent {i === 0 ? 'A' : 'B'}</span>
              <select value={x.s} onChange={(e) => pick(i as 0 | 1, e.target.value)}>
                {['0', '1', '2', '3', '4', '5'].map((s) => <option key={s} value={s}>{ens(s)} · {finals.get(s)?.strategy}</option>)}
              </select></label>
            <dl>
              <div><dt>Capital (cash)</dt><dd>{gc(x.cash)}</dd></div>
              <div><dt>Cash change</dt><dd className={x.change < 0n ? 'neg' : 'pos'}>{gc(x.change)}</dd></div>
              <div><dt>Accepted actions</dt><dd>{x.t.actions}</dd></div>
              <div><dt>Market swaps</dt><dd>{x.t.swaps}</dd></div>
              <div><dt>Units sold · revenue</dt><dd>{String(x.t.units)} · {gc(x.t.revenue)}</dd></div>
              <div><dt>{done ? 'Final profit · rank of 6' : 'Standing in duel'}</dt><dd>{done ? `${gc(x.f.profitMgc)} · #${x.f.rank}` : leader === x ? 'Leading' : leader ? 'Trailing' : 'Level'}</dd></div>
            </dl>
            {leader === x && <span className="duel-badge">{done ? 'Winner' : 'Leading'}</span>}
          </section>)}
        </div>
        {done && <p className="duel-result" role="status">{leader ? <><b>{ens(leader.s)}</b> wins this exhibition duel on recorded marked profit ({gc(leader.f.profitMgc)}).</> : 'The duel ends level.'}</p>}
        <div className="duel-city" aria-label="Recorded city at the current turn">
          <Town map={map} focus={null} onSelect={() => undefined}
            frame={() => ({ state: position, animation: null, selected: null, catchmentRadius: null, customersVisible: true })} />
          <p className="duel-city-note">City shows the shared recorded Match at turn {turn}; all six businesses appear because both Agents played in it.</p>
        </div>
        <input className="duel-scrub" type="range" min={0} max={LAST} value={turn} aria-label="Turn" onChange={(e) => { setPlaying(false); setTurn(Number(e.target.value)); }} />
        <p className="muted"><a href={routeHref('compare') + `?a=${seats[0]}&b=${seats[1]}`}>Full head-to-head table</a> · <a href={routeHref('arena')}>Six-Agent Arena</a></p>
      </div>
      <EvidenceSidebar />
    </div>
  </main>;
}
