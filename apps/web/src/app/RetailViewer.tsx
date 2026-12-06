import { useEffect, useMemo, useRef, useState } from 'react';
import type { CSSProperties } from 'react';
import type { ReplayPlayer } from '../replay/player.ts';
import { getPositionIndex } from '../replay/position-index.ts';
import { formatGc } from '../replay/presentation.ts';
import { PurchaseAnimation, PURCHASE_DURATION_MS } from '../replay/purchase-animation.ts';
import type { PurchaseFrame } from '../replay/purchase-animation.ts';
import { isPurchase, p20RulesetDigest } from '../replay/retail.ts';
import type { RetailReplay } from '../replay/retail.ts';
import type { ReplayEvent } from '../replay/types.ts';
import { loadViewerPrefs, saveViewerPrefs } from '../identity/storage.ts';
import ruleset from '../../../../fixtures/golden/retail/ruleset-0.9.p20.json' with { type: 'json' };
import { Competition, Evidence, Inspection, Merchant, Ticker } from './RetailPanels.tsx';
import { buildMap } from './town/layout.ts';
import { worldFromSearch } from './town/world.ts';
import type { Selection } from './town/scene.ts';
import { Town } from './town/Town.tsx';
import { FairnessRules } from './SpectatorPanels.tsx';
import { AgentWindow, BuildingWindow, GovernanceWindow, MarketWindow } from './Windows.tsx';
import { Minimap } from './Minimap.tsx';
import { EnsOverlay, HallLabel } from './EnsOverlay.tsx';
import { CityHallPanel, useEnsCity } from './EnsCity.tsx';
import { ensNamesBySeat } from './model/ens-city.ts';
import { inspectBuilding } from './model/building.ts';
import { useStrategyNames } from './StrategyNames.tsx';
import { PLAYBACK_SPEEDS, standings } from './model/match-summary.ts';
import { TeamEvidencePanel } from './TeamEvidencePanel.tsx';
import type { IdentityRoster } from './TeamEvidencePanel.tsx';
import type { GovernanceEvidenceV1 } from '../identity/governance.ts';
import type { AgentIdentitySnapshotV1 } from '../identity/types.ts';

const clock = {
  now: () => performance.now(),
  request: (tick: FrameRequestCallback) => requestAnimationFrame(tick),
  cancel: (handle: number) => cancelAnimationFrame(handle),
};
type Position = { turn: string; sequence?: string };
type DockTab = 'agents' | 'inspect' | 'markets' | 'govern' | 'integrity' | 'hall';

function poolSpotGc(reserveMgc: string, reserveQty: string): string {
  const qty = BigInt(reserveQty);
  if (qty === 0n) return '—';
  return formatGc(String(BigInt(reserveMgc) / qty));
}

export function RetailViewer({ doc, player, fixture, standaloneReport, identities = [], roster, governance, onRoster, onGovernance, contractTx }: {
  contractTx?: Map<string, import('./model/qual2.ts').TxInfo>;
  doc: RetailReplay; player: ReplayPlayer; fixture: boolean; origin?: string; standaloneReport?: RetailReplay['verification'];
  identities?: AgentIdentitySnapshotV1[]; roster?: IdentityRoster; governance?: GovernanceEvidenceV1;
  onRoster: (roster: IdentityRoster) => void; onGovernance: (evidence: GovernanceEvidenceV1) => void;
}) {
  const initialPrefs = useMemo(() => loadViewerPrefs(), []);
  const [cursor, setCursor] = useState<Position>({ turn: '0' });
  const [playing, play] = useState(false);
  const [speed, setSpeed] = useState(() => initialPrefs.speed ?? 1);
  const [reduced, reduce] = useState(() => matchMedia('(prefers-reduced-motion: reduce)').matches);
  const [showCatchment, setCatchment] = useState(() => initialPrefs.showCatchment ?? false);
  const [seat, setSeat] = useState('0');
  const [selected, select] = useState<Selection | null>(null);
  const [focus, setFocus] = useState<{ selection: Selection } | null>(null);
  const [showEns, setShowEns] = useState(false);
  const [nativeFullscreen, setNativeFullscreen] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [activity, setActivity] = useState<PurchaseFrame['kind'] | null>(null);
  const [dockTab, setDockTab] = useState<DockTab>(() => initialPrefs.dockTab ?? 'agents');
  const [dockCollapsed, setDockCollapsed] = useState(false);
  const frame = useRef<PurchaseFrame | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const playbackEpoch = useRef(0);
  const panel = useRef<HTMLElement>(null);
  const completed = doc.events.at(-1)?.type === 'MATCH_END';
  const rawTravel = doc.matchManifest.rulesetSha256 === p20RulesetDigest
    ? Number(ruleset.npc.retail.physicalTravelLimit) : null;
  const map = useMemo(() => buildMap(doc.initialState, worldFromSearch(window.location.search)), [doc]);
  const position = useMemo(() => player.seekRetail(cursor.turn, cursor.sequence), [player, cursor]);
  const posIndex = useMemo(() => getPositionIndex(position), [position]);
  const positionRef = useRef(position);
  positionRef.current = position;
  const { city } = useEnsCity();
  // An authenticated roster sidecar wins; otherwise the verified Sepolia manifest supplies the Seat -> ENS association.
  const ensNames = useMemo(() => ({ ...ensNamesBySeat(city), ...Object.fromEntries((roster ?? []).flatMap((entry, seatIndex) => entry?.ensName ? [[String(seatIndex), entry.ensName]] : [])) }) as Record<string, string>, [roster, city]);
  const nextIndex = position.events.length;
  const animation = useMemo(() => new PurchaseAnimation(doc.initialState.town, doc.initialState.customers,
    clock, (value) => {
      frame.current = value;
      setActivity(value?.kind ?? null);
    }), [doc]);

  function changeDockTab(nextTab: DockTab) {
    setDockTab(nextTab);
    setDockCollapsed(false);
    saveViewerPrefs({ dockTab: nextTab });
  }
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
    if (value?.kind === 'hall') { changeDockTab('hall'); setDockCollapsed(false); return; }
    select(value);
    if (value?.kind === 'store') setSeat(value.id.split('/')[0]!);
    if (value) changeDockTab('inspect');
  }
  const previous = position.events.at(-2);
  const next = doc.events[nextIndex];
  const active = position.events.at(-1);
  const totalTurns = Number(ruleset.match.turns);
  const roster_ = useStrategyNames();
  const names = useMemo(() => new Map<string, string>(standings(doc, roster_).map((row): [string, string] => [row.seat, row.strategy])), [doc, roster_]);
  const seatLabel = (id: string) => `Seat ${id}${names.get(id) ? ' · ' + names.get(id) : ''}`;
  const rawSpot = poolSpotGc(position.pools.RAW!.reserveMgc, position.pools.RAW!.reserveQty);
  const partSpot = poolSpotGc(position.pools.PART!.reserveMgc, position.pools.PART!.reserveQty);

  return <main className="tycoon-arena">
    <header className="tycoon-top-hud">
      <div className="tycoon-city-pill">
        <h1>Utopia Arena <span className={'match-state' + (playing ? ' is-playing' : '')}>{playing ? 'REPLAY · PLAYING' : 'REPLAY · PAUSED'}</span></h1>
        <div className="map-stats">
          <span><b>{doc.initialState.town.width} × {doc.initialState.town.height}</b></span>
          <span><b>{map.people.length}</b> citizens</span>
          <span><b>{map.sites.length}</b> sites</span>
          {fixture && <span className="fullscreen-fixture">FIXTURE</span>}
        </div>
      </div>

      <div className="match-hud" aria-label="Current replay status">
        <div><span>TURN</span><b>{cursor.turn}<small>/{totalTurns}</small></b></div>
        <div><span>EVENTS</span><b>{position.events.length}<small>/{doc.events.length}</small></b></div>
        <div><span>AGENTS</span><b>{position.seats.length}</b></div>
        <div className="hud-pool"><span>RAW</span><b>{rawSpot}</b></div>
        <div className="hud-pool"><span>PART</span><b>{partSpot}</b></div>
      </div>

      <div className="match-evidence"><i />{doc.verification.commitment.replaceAll('_', ' ')}<small>{doc.verification.validity.replaceAll('_', ' ')}</small></div>
    </header>

    <section className="map-panel" ref={panel} data-expanded={expanded || undefined}>
      <div className="map-viewport">
        <Town map={map} focus={focus} onSelect={selectMap} overlay={(api) => <>
          <Minimap map={map} api={api} position={() => positionRef.current} />
          {showEns && <EnsOverlay map={map} api={api} position={() => positionRef.current} names={ensNames} onPick={(s) => { setSeat(s); changeDockTab('agents'); }} />}
          <HallLabel api={api} onOpen={() => { changeDockTab('hall'); setDockCollapsed(false); }} />
        </>} frame={() => ({
          state: position, animation: frame.current, selected, catchmentRadius: showCatchment ? rawTravel : null,
          customersVisible: completed,
        })} />
        <div className="tycoon-left-tools">
          <button type="button" className="fullscreen-button" onClick={() => void fullscreen()}
            aria-label={expanded || nativeFullscreen ? 'Exit fullscreen town' : 'Fullscreen town'}>
            {expanded || nativeFullscreen ? '×' : '↗'}
          </button>
        </div>
        <div className="tycoon-legend-pill">
          <span><i className="legend-home" />Homes</span>
          <span><i className="legend-business" />Sites &amp; Hub</span>
          <span><i className="legend-resident" />Citizens</span>
          <label title={Object.keys(ensNames).length ? 'Show ENS names on owned stores and the hub' : 'No ENS association supplied in a roster'}>
            <input type="checkbox" checked={showEns} disabled={!Object.keys(ensNames).length} onChange={(e) => setShowEns(e.target.checked)} /> ENS names</label>
          {rawTravel !== null && <label><input type="checkbox" checked={showCatchment}
            onChange={(e) => { setCatchment(e.target.checked); saveViewerPrefs({ showCatchment: e.target.checked }); }} /> Store catchments</label>}
        </div>
        {activity && <p className="activity">{activity === 'walk' ? 'Recorded physical purchase' : 'Recorded online fulfilment'}</p>}
      </div>
    </section>

    <section className="tycoon-event-feed" aria-label="Recent match events">
      <Ticker position={position} completed={completed} select={(event) => seek({ turn: event.turn, sequence: event.sequence })} />
    </section>

    <section className="replay-deck" aria-label="Match replay controls">
      <div className="timeline-top">
        <div className="timeline-heading">
          <h2>Match replay</h2>
          <span className={'play-state' + (playing ? ' running' : '')}>{playing ? 'Playing' : 'Paused'}</span>
        </div>
        <p className="turn-count">Turn {cursor.turn} / {totalTurns}</p>
      </div>
      <input type="range" aria-label="Replay Turn" min={0} max={totalTurns} value={cursor.turn}
        style={{ '--played': (Number(cursor.turn) / totalTurns * 100) + '%' } as CSSProperties}
        onChange={(e) => seek({ turn: e.target.value })} />
      <div className="transport">
        <button type="button" className="play-button" disabled={!playing && !next} onClick={togglePlay}>{playing ? 'Ⅱ Pause' : '▶ Play'}</button>
        <div className="step-controls">
          <button type="button" aria-label="Reset replay" onClick={() => seek({ turn: '0' })}>↤</button>
          <button type="button" aria-label="Previous Turn" title="Previous Turn" disabled={Number(cursor.turn) <= 0}
            onClick={() => seek({ turn: String(Math.max(0, Number(cursor.turn) - 1)) })}>T−</button>
          <button type="button" aria-label="Previous event" disabled={!active}
            onClick={() => seek(previous ? { turn: previous.turn, sequence: previous.sequence } : { turn: '0' })}>‹</button>
          <button type="button" aria-label="Next event" disabled={!next} onClick={() => {
            if (next) { cancelPlayback(); play(false); animation.seek(); advance(next); }
          }}>›</button>
          <button type="button" aria-label="Next Turn" title="Next Turn" disabled={Number(cursor.turn) >= totalTurns}
            onClick={() => seek({ turn: String(Math.min(totalTurns, Number(cursor.turn) + 1)) })}>T+</button>
        </div>
        <span className="event-sequence" aria-live="polite">{active ? '#' + active.sequence : 'Genesis'}</span>
        <label className="speed-select">Speed
          <select value={speed} onChange={(e) => { const v = Number(e.target.value); setSpeed(v); saveViewerPrefs({ speed: v }); }}>
            {PLAYBACK_SPEEDS.map((value) => <option key={value} value={value}>{value}×</option>)}
          </select>
        </label>
        <label className="motion-toggle"><input type="checkbox" checked={reduced}
          onChange={(e) => { animation.seek(); reduce(e.target.checked); }} /> Reduced motion</label>
      </div>
    </section>

    <aside className="arena-dock" data-collapsed={dockCollapsed || undefined} aria-label="Match management panels">
      <div className="dock-header-bar">
        <button type="button" className="dock-collapse-btn" aria-label={dockCollapsed ? 'Expand inspector' : 'Collapse inspector'}
          onClick={() => setDockCollapsed((v) => !v)}>{dockCollapsed ? '◂' : '▸'}</button>
        {!dockCollapsed && (
          <nav className="dock-tabs" aria-label="Arena panels">
            <button type="button" aria-pressed={dockTab === 'agents'} onClick={() => changeDockTab('agents')}><span>♟</span> Agents</button>
            <button type="button" aria-pressed={dockTab === 'inspect'} onClick={() => changeDockTab('inspect')}><span>⌖</span> Inspect</button>
            <button type="button" aria-pressed={dockTab === 'markets'} onClick={() => changeDockTab('markets')}><span>↗</span> Market</button>
            <button type="button" aria-pressed={dockTab === 'govern'} onClick={() => changeDockTab('govern')}><span>⚖</span> Govern</button>
            <button type="button" aria-pressed={dockTab === 'integrity'} onClick={() => changeDockTab('integrity')}><span>◇</span> Rules</button>
            <button type="button" aria-pressed={dockTab === 'hall'} onClick={() => changeDockTab('hall')}><span>⌂</span> City Hall</button>
          </nav>
        )}
      </div>
      {!dockCollapsed && (
        <div className="dock-content">
          {dockTab === 'agents' && <>
            <Competition doc={doc} position={position} index={posIndex} seat={seat} select={setSeat} />
            <AgentWindow doc={doc} position={position} index={posIndex} seat={seat} roster={roster} identities={identities} evidence={governance} />
          </>}
          {dockTab === 'inspect' && <>
            <BuildingWindow info={inspectBuilding(selected, doc, position, { strategies: names, ens: ensNames })}
              focus={() => selected && setFocus({ selection: selected })} />
            <Inspection doc={doc} position={position} index={posIndex} selected={selected} select={selectMap} focus={(selection) => setFocus({ selection })} completed={completed} />
            <Merchant doc={doc} position={position} seat={seat} />
          </>}
          {dockTab === 'markets' && <MarketWindow doc={doc} position={position} index={posIndex} seatLabel={seatLabel} tx={contractTx}
            seek={(turn, sequence) => seek({ turn, sequence })} />}
          {dockTab === 'hall' && <CityHallPanel embedded seat={seat} onSeat={setSeat} autoRefresh stats={Object.fromEntries(standings(doc, roster_).map((r) => [r.seat, { rank: r.rank, tied: r.tied, profitMgc: r.profitMgc, finalMarkMgc: r.finalMarkMgc }]))} />}
          {dockTab === 'govern' && <GovernanceWindow doc={doc} position={position} evidence={governance} seat={seat} roster={roster} />}
          {dockTab === 'integrity' && <>
            <FairnessRules doc={doc} />
            <Evidence doc={doc} fixture={fixture} standaloneReport={standaloneReport} />
            <TeamEvidencePanel replay={doc} turn={cursor.turn} onRoster={onRoster} onGovernance={onGovernance} />
          </>}
        </div>
      )}
    </aside>
  </main>;
}
