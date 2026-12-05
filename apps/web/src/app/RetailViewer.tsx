import { useEffect, useMemo, useRef, useState } from 'react';
import type { CSSProperties } from 'react';
import type { ReplayPlayer } from '../replay/player.ts';
import { PurchaseAnimation, PURCHASE_DURATION_MS } from '../replay/purchase-animation.ts';
import type { PurchaseFrame } from '../replay/purchase-animation.ts';
import { isPurchase, p20RulesetDigest } from '../replay/retail.ts';
import type { RetailReplay } from '../replay/retail.ts';
import type { ReplayEvent } from '../replay/types.ts';
import ruleset from '../../../../fixtures/golden/retail/ruleset-0.9.p20.json' with { type: 'json' };
import { Competition, Evidence, Inspection, Merchant, Ticker } from './RetailPanels.tsx';
import { buildMap } from './town/layout.ts';
import type { Selection } from './town/scene.ts';
import { Town } from './town/Town.tsx';
import { AgentProfiles, FairnessRules, GovernancePresentation, MarketDashboard } from './SpectatorPanels.tsx';
import type { AgentIdentitySnapshotV1 } from '../identity/types.ts';

const clock = {
  now: () => performance.now(),
  request: (tick: FrameRequestCallback) => requestAnimationFrame(tick),
  cancel: (handle: number) => cancelAnimationFrame(handle),
};
type Position = { turn: string; sequence?: string };
type DockTab = 'agents' | 'inspect' | 'markets' | 'integrity';

export function RetailViewer({ doc, player, fixture, standaloneReport, identities = [] }: {
  doc: RetailReplay; player: ReplayPlayer; fixture: boolean; standaloneReport?: RetailReplay['verification'];
  identities?: AgentIdentitySnapshotV1[];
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
  const [dockTab, setDockTab] = useState<DockTab>('agents');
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
    if (value) setDockTab('inspect');
  }
  const previous = position.events.at(-2);
  const next = doc.events[nextIndex];
  const active = position.events.at(-1);
  const totalTurns = Number(ruleset.match.turns);
  return <main className="arena-shell">
    <header className="match-toolbar">
      <div className="match-title">
        <p className="match-eyebrow">AGENTCAPITAL <span>／</span> SPECTATOR ARENA</p>
        <h1>Retail Town <span className={'match-state' + (playing ? ' is-playing' : '')}>{playing ? 'REPLAYING' : 'PAUSED'}</span></h1>
        <p className="match-meta">MATCH {doc.matchManifest.matchIndex} · ATTEMPT {doc.matchManifest.attempt} · TIER {doc.matchManifest.tierId}
          {fixture && <span className="match-fixture"> · LOCAL FIXTURE</span>}</p>
      </div>
      <div className="match-hud" aria-label="Current replay status">
        <div><span>TURN</span><b>{cursor.turn}<small> / {totalTurns}</small></b></div>
        <div><span>EVENTS</span><b>{position.events.length}<small> / {doc.events.length}</small></b></div>
        <div><span>AGENTS</span><b>{position.seats.length}</b></div>
      </div>
      <div className="match-evidence"><i />{doc.verification.commitment.replaceAll('_', ' ')}<small>{doc.verification.validity.replaceAll('_', ' ')}</small></div>
    </header>
    <div className="arena-board">
    <div className="arena-stage">
      <section className="map-panel" ref={panel} data-expanded={expanded || undefined}>
        <header className="map-heading">
          <div><p className="map-region">Economic map · Replay view{fixture && <span className="fullscreen-fixture"> · FIXTURE</span>}</p>
            <h1>City view</h1></div>
          <div className="map-stats">
            <span><b>{map.width} × {map.height}</b> city grid</span>
            <span><b>{doc.initialState.town.width} × {doc.initialState.town.height}</b> replay economy</span>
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
      <section className="panel timeline replay-deck" aria-label="Match replay controls">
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
            <button aria-label="Previous Turn" title="Previous Turn" disabled={Number(cursor.turn) <= 0}
              onClick={() => seek({ turn: String(Math.max(0, Number(cursor.turn) - 1)) })}>T−</button>
            <button aria-label="Previous event" disabled={!active}
              onClick={() => seek(previous ? { turn: previous.turn, sequence: previous.sequence } : { turn: '0' })}>‹</button>
            <button aria-label="Next event" disabled={!next} onClick={() => {
              if (next) { cancelPlayback(); play(false); animation.seek(); advance(next); }
            }}>›</button>
            <button aria-label="Next Turn" title="Next Turn" disabled={Number(cursor.turn) >= totalTurns}
              onClick={() => seek({ turn: String(Math.min(totalTurns, Number(cursor.turn) + 1)) })}>T+</button>
          </div>
          <span className="event-sequence" aria-live="polite">{active ? 'Event #' + active.sequence : 'Genesis'}</span>
          <label className="speed-select">Speed<select value={speed} onChange={(e) => setSpeed(Number(e.target.value))}>
            <option value={1}>1×</option><option value={2}>2×</option><option value={4}>4×</option></select></label>
          <label className="motion-toggle"><input type="checkbox" checked={reduced}
            onChange={(e) => { animation.seek(); reduce(e.target.checked); }} /> Reduced motion</label>
        </div>
      </section>
      <Ticker position={position} completed={completed} select={(event) => seek({ turn: event.turn, sequence: event.sequence })} />
    </div>
    <aside className="arena-dock" aria-label="Match management panels">
      <nav className="dock-tabs" aria-label="Arena panels">
        <button aria-pressed={dockTab === 'agents'} onClick={() => setDockTab('agents')}><span>♟</span> Agents</button>
        <button aria-pressed={dockTab === 'inspect'} onClick={() => setDockTab('inspect')}><span>⌖</span> Inspect</button>
        <button aria-pressed={dockTab === 'markets'} onClick={() => setDockTab('markets')}><span>↗</span> Markets</button>
        <button aria-pressed={dockTab === 'integrity'} onClick={() => setDockTab('integrity')}><span>◇</span> Rules</button>
      </nav>
      <div className="dock-content">
        {dockTab === 'agents' && <>
          <Competition doc={doc} position={position} seat={seat} select={setSeat} />
          <AgentProfiles doc={doc} position={position} seat={seat} identities={identities} />
        </>}
        {dockTab === 'inspect' && <>
          <Inspection doc={doc} position={position} selected={selected} select={selectMap} focus={(selection) => setFocus({ selection })} completed={completed} />
          <Merchant doc={doc} position={position} seat={seat} />
        </>}
        {dockTab === 'markets' && <MarketDashboard doc={doc} position={position} />}
        {dockTab === 'integrity' && <>
          <FairnessRules doc={doc} />
          <Evidence doc={doc} fixture={fixture} standaloneReport={standaloneReport} />
          <GovernancePresentation />
        </>}
      </div>
    </aside>
    </div>
  </main>;
}
