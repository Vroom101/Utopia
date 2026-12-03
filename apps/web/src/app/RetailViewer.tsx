import { useEffect, useMemo, useRef, useState } from 'react';
import type { CSSProperties } from 'react';
import type { ReplayPlayer } from '../replay/player.ts';
import { PurchaseAnimation, PURCHASE_DURATION_MS } from '../replay/purchase-animation.ts';
import type { PurchaseFrame } from '../replay/purchase-animation.ts';
import { formatGc } from '../replay/presentation.ts';
import { isPurchase, p20RulesetDigest } from '../replay/retail.ts';
import type { RetailReplay } from '../replay/retail.ts';
import type { ReplayEvent } from '../replay/types.ts';
import ruleset from '../../../../fixtures/golden/retail/ruleset-0.9.p20.json' with { type: 'json' };
import { Competition, Evidence, Inspection, Merchant, Panel, Ticker } from './RetailPanels.tsx';
import { buildMap } from './town/layout.ts';
import type { Selection } from './town/scene.ts';
import { Town } from './town/Town.tsx';

const clock = {
  now: () => performance.now(),
  request: (tick: FrameRequestCallback) => requestAnimationFrame(tick),
  cancel: (handle: number) => cancelAnimationFrame(handle),
};
type Position = { turn: string; sequence?: string };

export function RetailViewer({ doc, player, fixture, standaloneReport }: {
  doc: RetailReplay; player: ReplayPlayer; fixture: boolean; standaloneReport?: RetailReplay['verification'];
}) {
  const [cursor, setCursor] = useState<Position>({ turn: '0' });
  const [playing, play] = useState(false);
  const [speed, setSpeed] = useState(1);
  const [reduced, reduce] = useState(() => matchMedia('(prefers-reduced-motion: reduce)').matches);
  const [showCatchment, setCatchment] = useState(false);
  const [seat, setSeat] = useState('0');
  const [selected, select] = useState<Selection | null>(null);
  const [focus, setFocus] = useState<{ selection: Selection } | null>(null);
  const [nativeFullscreen, setNativeFullscreen] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [activity, setActivity] = useState<PurchaseFrame['kind'] | null>(null);
  const frame = useRef<PurchaseFrame | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const playbackEpoch = useRef(0);
  const panel = useRef<HTMLElement>(null);
  const completed = doc.events.at(-1)?.type === 'MATCH_END';
  const rawTravel = doc.matchManifest.rulesetSha256 === p20RulesetDigest
    ? Number(ruleset.npc.retail.physicalTravelLimit) : null;
  const map = useMemo(() => buildMap(doc.initialState), [doc]);
  const position = useMemo(() => player.seekRetail(cursor.turn, cursor.sequence), [player, cursor]);
  const nextIndex = position.events.length;
  const animation = useMemo(() => new PurchaseAnimation(doc.initialState.town, doc.initialState.customers,
    clock, (value) => {
      frame.current = value;
      setActivity(value?.kind ?? null);
    }), [doc]);
  function cancelPlayback() {
    playbackEpoch.current++;
    if (timer.current !== undefined) window.clearTimeout(timer.current);
    timer.current = undefined;
  }
  function seek(next: Position) {
    cancelPlayback();
    play(false);
    animation.seek();
    setCursor(next);
  }
  function advance(event: ReplayEvent) {
    setCursor({ turn: event.turn, sequence: event.sequence });
    if (!reduced) animation.start(event);
  }
  function togglePlay() {
    if (playing) {
      seek(cursor);
      return;
    }
    const event = doc.events[nextIndex];
    if (!event) return;
    cancelPlayback();
    advance(event);
    play(true);
  }
  useEffect(() => {
    if (!playing) return;
    const active = position.events.at(-1);
    const next = doc.events[nextIndex];
    if (!next) { play(false); return; }
    const delay = active && isPurchase(active) && !reduced ? PURCHASE_DURATION_MS + 75 : 240 / speed;
    const epoch = playbackEpoch.current;
    timer.current = window.setTimeout(() => {
      if (epoch !== playbackEpoch.current) return;
      setCursor({ turn: next.turn, sequence: next.sequence });
      if (!reduced) animation.start(next);
    }, delay);
    return () => window.clearTimeout(timer.current);
  }, [playing, position, doc, nextIndex, reduced, speed, animation]);
  useEffect(() => () => {
    if (timer.current !== undefined) window.clearTimeout(timer.current);
    animation.seek();
  }, [animation]);

  useEffect(() => {
    const sync = () => setNativeFullscreen(document.fullscreenElement === panel.current);
    function escape(event: KeyboardEvent) { if (event.key === 'Escape') setExpanded(false); }
    document.addEventListener('fullscreenchange', sync);
    window.addEventListener('keydown', escape);
    return () => {
      document.removeEventListener('fullscreenchange', sync);
      window.removeEventListener('keydown', escape);
    };
  }, []);
  async function fullscreen() {
    if (nativeFullscreen) { await document.exitFullscreen(); return; }
    if (expanded) { setExpanded(false); return; }
    const element = panel.current;
    if (element?.requestFullscreen) {
      try { await element.requestFullscreen(); return; } catch { /* Mobile browsers may omit element fullscreen. */ }
    }
    setExpanded(true);
  }
  function selectMap(value: Selection | null) {
    select(value);
    if (value?.kind === 'store') setSeat(value.id.split('/')[0]!);
  }
  const previous = position.events.at(-2);
  const next = doc.events[nextIndex];
  const active = position.events.at(-1);
  const totalTurns = Number(ruleset.match.turns);
  return <main className="workspace">
    <div className="play-area">
      <section className="map-panel" ref={panel} data-expanded={expanded || undefined}>
        <header className="map-heading">
          <div><p className="map-region">Match {doc.matchManifest.matchIndex} · Attempt {doc.matchManifest.attempt} · Tier {doc.matchManifest.tierId}{fixture && <span className="fullscreen-fixture"> · FIXTURE</span>}</p>
            <h1>Retail town</h1></div>
          <div className="map-stats">
            <span><b>{doc.initialState.town.width} × {doc.initialState.town.height}</b> economy</span>
            <span><b>{map.people.length}</b> customers</span><span><b>{map.sites.length}</b> sites</span>
          </div>
        </header>
        <div className="map-viewport">
          <Town map={map} focus={focus} onSelect={selectMap} frame={() => ({
            state: position, animation: frame.current, selected, catchmentRadius: showCatchment ? rawTravel : null,
            customersVisible: completed,
          })} />
          <button className="fullscreen-button" onClick={() => void fullscreen()}
            aria-label={expanded || nativeFullscreen ? 'Exit fullscreen town' : 'Fullscreen town'}>{expanded || nativeFullscreen ? '×' : '↗'}</button>
          {activity && <p className="activity">{activity === 'walk' ? 'Recorded physical purchase' : 'Recorded online fulfilment'}</p>}
        </div>
        <footer className="map-footer">
          <div className="map-legend">
            <span><i className="legend-home" />Homes</span><span><i className="legend-business" />Retail sites and hub</span>
            <span><i className="legend-resident" />Customers</span>
            {rawTravel !== null && <label><input type="checkbox" checked={showCatchment}
              onChange={(e) => setCatchment(e.target.checked)} /> Store catchments</label>}
          </div>
          <span id="map-controls-help">Drag to pan · Pinch or scroll to zoom · Skyline and roads are cosmetic</span>
        </footer>
      </section>
      <section className="panel timeline" aria-label="Match replay controls">
        <div className="timeline-heading"><div><h2>Match replay</h2><span className={'play-state' + (playing ? ' running' : '')}>{playing ? 'Playing' : 'Paused'}</span></div>
          <p className="turn-count">Turn {cursor.turn} / {totalTurns}</p></div>
        <input type="range" aria-label="Replay Turn" min={0} max={totalTurns} value={cursor.turn}
          style={{ '--played': (Number(cursor.turn) / totalTurns * 100) + '%' } as CSSProperties}
          onChange={(e) => seek({ turn: e.target.value })} />
        <div className="range-labels" aria-hidden="true"><span>0</span><span>15</span><span>30</span><span>45</span><span>60</span></div>
        <div className="transport">
          <button className="play-button" disabled={!playing && !next} onClick={togglePlay}>{playing ? 'Ⅱ Pause' : '▶ Play'}</button>
          <div className="step-controls">
            <button aria-label="Reset replay" onClick={() => seek({ turn: '0' })}>↤</button>
            <button aria-label="Previous event" disabled={!active}
              onClick={() => seek(previous ? { turn: previous.turn, sequence: previous.sequence } : { turn: '0' })}>‹</button>
            <button aria-label="Next event" disabled={!next} onClick={() => {
              if (next) { cancelPlayback(); play(false); animation.seek(); advance(next); }
            }}>›</button>
          </div>
          <span className="event-sequence" aria-live="polite">{active ? 'Event #' + active.sequence : 'Genesis'}</span>
          <label className="speed-select">Speed<select value={speed} onChange={(e) => setSpeed(Number(e.target.value))}>
            <option value={1}>1×</option><option value={2}>2×</option><option value={4}>4×</option></select></label>
          <label className="motion-toggle"><input type="checkbox" checked={reduced}
            onChange={(e) => { animation.seek(); reduce(e.target.checked); }} /> Reduced motion</label>
        </div>
      </section>
      <Ticker position={position} completed={completed} select={(event) => seek({ turn: event.turn, sequence: event.sequence })} />
      <Panel title="RAW and PART markets" subtitle="Recorded reserves at this position">
        <div className="market">{(['RAW', 'PART'] as const).map((pool) => <div key={pool}><h3>{pool}</h3>
          <p>{position.pools[pool]!.reserveQty} units · {formatGc(position.pools[pool]!.reserveMgc)}</p></div>)}</div>
      </Panel>
    </div>
    <aside className="town-sidebar">
      <Competition doc={doc} position={position} seat={seat} select={setSeat} />
      <Inspection doc={doc} position={position} selected={selected} select={selectMap} focus={(selection) => setFocus({ selection })} completed={completed} />
      <Merchant doc={doc} position={position} seat={seat} />
      <Evidence doc={doc} fixture={fixture} standaloneReport={standaloneReport} />
    </aside>
  </main>;
}
