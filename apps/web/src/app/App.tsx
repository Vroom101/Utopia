import { useEffect, useRef, useState } from 'react';
import type { ChangeEvent, FormEvent } from 'react';
import { ReplayError, ReplayPlayer } from '../replay/index.ts';
import { matchingVerifierReport, p20RulesetDigest } from '../replay/retail.ts';
import type { RetailReplay } from '../replay/retail.ts';
import { loadVerifiedIdentities, persistIdentityDirectory } from '../identity/storage.ts';
import type { AgentIdentitySnapshotV1 } from '../identity/types.ts';
import { fetchReplayJson } from '../replay/remote-source.ts';
import { IsoCanvas } from './IsoCanvas.tsx';
import { RetailViewer } from './RetailViewer.tsx';
import { Home } from './Home.tsx';
import { readQual2Evidence, reconcileOperations } from './model/qual2.ts';
import type { Qual2Evidence, TxInfo } from './model/qual2.ts';
import { CityHallPage, AgentsPage, CompetitionsPage, EvidencePage, LeaderboardPage } from './Pages.tsx';
import { NAV_ROUTES, parseRoute, routeHref } from './model/route.ts';
import { HeadToHeadPage, MyAgentsPage } from './PlayerPages.tsx';
import { DuelPage } from './DuelPage.tsx';
import { WalletButton } from './wallet/WalletButton.tsx';
import { WalletProvider } from './wallet/WalletContext.tsx';
import type { Route } from './model/route.ts';
import type { IdentityRoster } from './TeamEvidencePanel.tsx';
import type { GovernanceEvidenceV1 } from '../identity/governance.ts';
import { loadPublishedQual2 } from '../replay/published-match.ts';
import { verifyStrategyRoster, type StrategyRoster } from './model/strategy-roster.ts';
import { StrategyNamesProvider } from './StrategyNames.tsx';
import { EnsCityProvider } from './EnsCity.tsx';
import './styles/tokens.css';
import './styles/app.css';
import './styles/arena-sunset.css';

type Loaded = {
  id: number;
  player: ReplayPlayer;
  fixture: boolean;
  origin: 'FIXTURE' | 'LOCAL' | 'REMOTE' | 'BUNDLED';
  retail: RetailReplay | null;
  standaloneReport?: RetailReplay['verification'];
};

function isVerifierResponse(value: unknown): boolean {
  return value !== null && typeof value === 'object' && 'ok' in value;
}

const NO_NAMES: ReadonlyMap<string, string> = new Map();

export function App() {
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [turn, setTurn] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [fixture, setFixture] = useState(false);
  const [route, setRoute] = useState<Route>(() => parseRoute(location.hash));
  const [bundledState, setBundledState] = useState<'loading' | 'ready' | 'failed'>('loading');
  const [contract, setContract] = useState<{ evidence?: Qual2Evidence; tx?: Map<string, TxInfo>; error?: string; loadId: number }>();
  const [strategy, setStrategy] = useState<{ roster?: StrategyRoster; error?: string; loadId: number }>();
  const [roster, setRoster] = useState<IdentityRoster>();
  const [governance, setGovernance] = useState<GovernanceEvidenceV1>();
  const [identities, setIdentities] = useState<AgentIdentitySnapshotV1[]>([]);
  const [remoteReplayUrl, setRemoteReplayUrl] = useState('');
  const [remoteReportUrl, setRemoteReportUrl] = useState('');
  const [remoteBusy, setRemoteBusy] = useState(false);
  const [showRemoteModal, setShowRemoteModal] = useState(false);
  const [matchScenario, setMatchScenario] = useState('1');
  const matchApi = (document.querySelector('meta[name="utopia-match-api"]')?.getAttribute('content') ?? '').replace(/[/]+$/, '');
  const loadId = useRef(0);
  const remoteRequest = useRef<AbortController | null>(null);

  useEffect(() => {
    const sync = () => setRoute(parseRoute(location.hash));
    window.addEventListener('hashchange', sync);
    return () => window.removeEventListener('hashchange', sync);
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    const id = ++loadId.current;
    (async () => {
      const base = new URL('assets/matches/qual2/', document.baseURI).href;
      try {
        // One byte-pinned load: every file is checked against the publication manifest (pinned SHA-256) and parsed by the
        // shared evidence readers; the viewer's own adapter below must then agree with them.
        const published = await loadPublishedQual2();
        const { raw } = published;
        const replay = raw['replay-viewer-input.json'], report = raw['viewer-report.json'], ref = raw['contract-evidence-ref.json'];
        const verification = raw['report.json'], operations = raw['operations.json'];
        if (id !== loadId.current) return;
        await loadInputs([replay, report], 'BUNDLED', id);
        try {
          const evidence = readQual2Evidence({ ref, report: verification, operations });
          const events = (replay as { events: Parameters<typeof reconcileOperations>[1] }).events;
          const { mismatches, bySequence } = reconcileOperations(evidence.operations, events);
          setContract(mismatches.length
            ? { error: 'Contract evidence does not reconcile with the replay: ' + mismatches.slice(0, 3).join('; '), loadId: id }
            : { evidence, tx: bySequence, loadId: id });
        } catch (e) { setContract({ error: e instanceof Error ? e.message : String(e), loadId: id }); }
        try {
          const bytes = async (name: string) => {
            const response = await fetch(base + name, { signal: controller.signal });
            if (!response.ok) throw new Error(`${name}: HTTP ${response.status}`);
            return new Uint8Array(await response.arrayBuffer());
          };
          const [rosterBytes, publicationBytes] = await Promise.all([bytes('roster/qual2-seat-roster.json'), bytes('publication-manifest.json')]);
          const verified = await verifyStrategyRoster({ rosterBytes, publicationBytes, ref: ref as { attemptId?: unknown }, replay: replay as Parameters<typeof verifyStrategyRoster>[0]['replay'] });
          if (id === loadId.current) setStrategy({ roster: verified, loadId: id });
        } catch (e) { if (id === loadId.current) setStrategy({ error: e instanceof Error ? e.message : String(e), loadId: id }); }
        setBundledState('ready');
      } catch (e) {
        if (!controller.signal.aborted) { console.error('bundled match', e); setBundledState('failed'); }
      }
    })();
    return () => controller.abort();
  }, []);

  useEffect(() => {
    let active = true;
    void loadVerifiedIdentities().then((verified) => {
      if (active) setIdentities(verified);
    });
    return () => { active = false; };
  }, []);

  function saveIdentity(snapshot: AgentIdentitySnapshotV1) {
    setIdentities((current) => persistIdentityDirectory(current, snapshot));
  }

  async function loadInputs(inputs: unknown[], origin: Loaded['origin'], id: number) {
    if (id !== loadId.current) return;
    const isFixture = origin === 'FIXTURE';
    const reports = inputs.filter(isVerifierResponse);
    const replays = inputs.filter((input) => !isVerifierResponse(input));
    if (reports.length > 1 || replays.length > 1) {
      throw new ReplayError('INVALID_REPLAY', 'Select one replay and optionally its verifier report.');
    }
    const hasReport = reports.length === 1;
    if (!replays.length) {
      if (!loaded?.retail) throw new ReplayError('INVALID_REPLAY', 'Open the retail replay with its verifier report or before it.');
      const standaloneReport = matchingVerifierReport(reports[0], loaded.retail.verification);
      setLoaded({ ...loaded, standaloneReport });
      setError(null);
      return;
    }
    const input = replays[0];
    const player = new ReplayPlayer();
    let retail: RetailReplay | null = null;
    if (input && typeof input === 'object' && 'schemaVersion' in input && input.schemaVersion === '0.9') {
      retail = player.loadRetail(input, reports[0]);
    } else {
      if (hasReport) throw new ReplayError('INVALID_REPLAY', 'A retail verifier report requires a Ruleset 0.9 replay.');
      player.load(input);
    }
    setLoaded({ id, player, retail, fixture: isFixture, origin, standaloneReport: hasReport ? retail?.verification : undefined });
    setTurn(0);
    setError(null);
    setShowRemoteModal(false);
  }

  const onFile = async (event: ChangeEvent<HTMLInputElement>) => {
    const files = Array.from(event.target.files ?? []);
    if (!files.length) return;
    event.target.value = '';
    remoteRequest.current?.abort();
    const id = ++loadId.current;
    try {
      const inputs: unknown[] = await Promise.all(files.map(async (file) => JSON.parse(await file.text())));
      await loadInputs(inputs, fixture ? 'FIXTURE' : 'LOCAL', id);
    } catch (e) {
      if (id === loadId.current) setError(e instanceof ReplayError ? e.code + ' · ' + e.message : String(e));
    }
  };

  async function loadRemote(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    await fetchRemote(remoteReplayUrl, remoteReportUrl, 30_000);
  }

  async function runNativeMatch(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const scenario = /^d{1,6}$/.test(matchScenario.trim()) ? matchScenario.trim() : '1';
    const query = '?scenario=' + scenario;
    await fetchRemote(matchApi + '/api/match/replay' + query, matchApi + '/api/match/report' + query, 180_000);
  }

  async function fetchRemote(replayUrl: string, reportUrl: string, timeoutMs: number) {
    if (!replayUrl.trim() || remoteBusy) return;
    remoteRequest.current?.abort();
    const controller = new AbortController();
    remoteRequest.current = controller;
    const timeout = window.setTimeout(() => controller.abort(), timeoutMs);
    const id = ++loadId.current;
    setRemoteBusy(true);
    setError(null);
    try {
      const replay = await fetchReplayJson(replayUrl, 32 * 1024 * 1024, controller.signal);
      const inputs: unknown[] = [replay];
      if (reportUrl.trim()) inputs.push(await fetchReplayJson(reportUrl, 8 * 1024 * 1024, controller.signal));
      await loadInputs(inputs, 'REMOTE', id);
      if (id === loadId.current) setShowRemoteModal(false);
    } catch (e) {
      if (id === loadId.current) setError(e instanceof Error ? e.message : String(e));
    } finally {
      window.clearTimeout(timeout);
      if (remoteRequest.current === controller) remoteRequest.current = null;
      setRemoteBusy(false);
    }
  }

  const labels: Record<Route, string> = {
    home: 'Home', arena: 'Arena', agents: 'Agents', competitions: 'Competitions', leaderboard: 'Leaderboard', evidence: 'Evidence', hall: 'City Hall',
    compare: 'Head-to-head', me: 'My Agents', duel: 'Demo 1v1 Duel',
  };
  const doc = loaded?.retail ?? null;
  // Contract evidence belongs to the bundled Match only; any other replay never inherits it.
  const activeStrategy = loaded && strategy && strategy.loadId === loaded.id ? strategy : undefined;
  const strategyNames = activeStrategy?.roster?.names ?? NO_NAMES;
  const activeContract = loaded && contract && contract.loadId === loaded.id ? contract : undefined;
  return <WalletProvider><StrategyNamesProvider value={strategyNames}><EnsCityProvider strategies={strategyNames} settled={bundledState !== 'loading'}>
    <header className={'masthead' + (route === 'arena' ? '' : ' identity-masthead') + (route === 'home' ? ' valley-masthead' : '') + (route === 'agents' || route === 'competitions' || route === 'leaderboard' || route === 'evidence' || route === 'hall' ? ' sunset-masthead' : '')}>
      <div className="masthead-inner">
        <a className="brand" href={routeHref('home')} aria-label="Utopia home">
          <span className="brand-mark" aria-hidden="true"><i /><i /><i /></span>
          <span className="brand-name">Utopia</span>
        </a>

        <nav className="primary-nav" aria-label="Main navigation">
          {NAV_ROUTES.map((name) => <a key={name} href={routeHref(name)} aria-current={route === name ? 'page' : undefined}>{labels[name]}</a>)}
        </nav>

        <div className="masthead-wallet"><WalletButton /></div>
        <div className="masthead-actions">
          {loaded && (
            <p className="synthetic-badge">
              <span aria-hidden="true" />
              {loaded.origin === 'BUNDLED' ? 'REPLAY' : loaded.origin === 'FIXTURE' ? 'FIXTURE' : loaded.origin === 'REMOTE' ? 'REMOTE REPLAY' : 'IMPORTED REPLAY'}
              {loaded.retail && <small>{loaded.retail.matchManifest.rulesetSha256 === p20RulesetDigest ? 'P20 · UNCALIBRATED' : 'Ruleset 0.9'}</small>}
            </p>
          )}
          <div className="replay-file">
            <button type="button" className="round-icon-btn" title="Load remote replay URL" aria-label="Load remote replay URL" onClick={() => setShowRemoteModal(true)}>↗</button>
            <label className="file-picker">
              Open replay
              <input type="file" multiple accept=".json,application/json" onChange={onFile} />
            </label>
            <label className="fixture-input">
              <input type="checkbox" checked={fixture} onChange={(e) => setFixture(e.target.checked)} />
              Fixture file
            </label>
          </div>
        </div>
      </div>
    </header>

    {error && <p className="title-error-toast" role="alert">{error}</p>}

    {showRemoteModal && (
      <div className="tycoon-modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="remote-modal-title">
        <div className="tycoon-modal">
          <div className="tycoon-modal-head">
            <h2 id="remote-modal-title">Load Remote Match Replay</h2>
            <button type="button" className="round-icon-btn" aria-label="Close modal" onClick={() => setShowRemoteModal(false)}>×</button>
          </div>
          {matchApi && (
            <form onSubmit={(event) => void runNativeMatch(event)} className="native-match-form">
              <label>
                <span>Run a new Match · Scenario number <i>0–999999</i></span>
                <input type="number" min="0" max="999999" step="1" value={matchScenario} onChange={(event) => setMatchScenario(event.target.value)} />
              </label>
              <p className="launcher-note">Runs the Rust Engine (P20 retail economy) with the six native Agents on the server, verifies the result with the independent verifier, then plays it here. Native economy only: no Uniswap or ParticleCS settlement, ranked competition not authorized. May take up to a minute.</p>
              <button className="identity-action primary" disabled={remoteBusy}>{remoteBusy ? 'Running Match…' : 'Run Match →'}</button>
            </form>
          )}
          <form onSubmit={(event) => void loadRemote(event)}>
            <label>
              <span>Replay JSON URL <b>Required</b></span>
              <input
                type="url"
                required
                autoFocus
                value={remoteReplayUrl}
                onChange={(event) => setRemoteReplayUrl(event.target.value)}
                placeholder="https://arena.example/matches/match-01/replay.json"
              />
            </label>
            <label>
              <span>Verifier report URL <i>Optional</i></span>
              <input
                type="url"
                value={remoteReportUrl}
                onChange={(event) => setRemoteReportUrl(event.target.value)}
                placeholder="https://arena.example/matches/match-01/verification-report.json"
              />
            </label>
            <p className="launcher-note">Read-only GET · CORS-enabled HTTPS JSON · 32 MB replay / 8 MB report · no cookies sent.</p>
            <button className="identity-action primary" disabled={remoteBusy || !remoteReplayUrl.trim()}>
              {remoteBusy ? 'Loading replay…' : 'Load replay →'}
            </button>
          </form>
        </div>
      </div>
    )}

    {route === 'home' && <Home doc={doc} player={loaded?.player ?? null} loading={bundledState === 'loading'} />}
    {route === 'agents' && <AgentsPage doc={doc} roster={roster} identities={identities} onSave={saveIdentity} />}
    {route === 'competitions' && <CompetitionsPage doc={doc} identities={identities} onSave={saveIdentity} />}
    {route === 'hall' && <CityHallPage doc={doc} identities={identities} onSave={saveIdentity} />}
    {route === 'leaderboard' && <LeaderboardPage doc={doc} />}
    {route === 'me' && <MyAgentsPage doc={doc} />}
    {route === 'duel' && <DuelPage doc={doc} player={loaded?.player ?? null} loading={bundledState === 'loading'} />}
    {route === 'arena' && <a className="duel-fab" href={routeHref('duel')}>⚔ Demo 1v1 Duel</a>}
    {route === 'arena' && matchApi && <button type="button" className="duel-fab" style={{ bottom: '4.5rem' }} onClick={() => setShowRemoteModal(true)}>▶ Run a new Match</button>}
    {route === 'compare' && <HeadToHeadPage doc={doc} />}
    {route === 'evidence' && <EvidencePage doc={doc} fixture={loaded?.fixture ?? false} roster={roster} contract={activeContract} strategy={activeStrategy}
      onRoster={setRoster} onGovernance={setGovernance} />}

    {route === 'arena' && !loaded && (
      <main className="page"><section className="card"><h1>Arena</h1>
        <p>{bundledState === 'loading' ? 'Loading the recorded Match…' : 'The bundled Match could not be loaded. Open a replay file or load a replay URL.'}</p></section></main>
    )}

    {route === 'arena' && loaded && (
      <>
        {loaded.retail && (
          <RetailViewer
            key={loaded.id}
            player={loaded.player}
            doc={loaded.retail}
            fixture={loaded.fixture}
            origin={loaded.origin}
            standaloneReport={loaded.standaloneReport}
            identities={identities}
            roster={roster}
            contractTx={activeContract?.tx}
            governance={governance}
            onRoster={setRoster}
            onGovernance={setGovernance}
          />
        )}
        {!loaded.retail && (
          <main className="page">
            <section className="card">
              <h1>Ruleset 0.8 replay</h1>
              <label style={{ display: 'grid', gap: '6px', maxWidth: '400px' }}>
                <span className="turn-count">Turn {turn} / 60</span>
                <input type="range" min={0} max={60} value={turn} onChange={(e) => setTurn(Number(e.target.value))} />
              </label>
              <IsoCanvas snapshot={loaded.player.seek(String(turn))} />
            </section>
          </main>
        )}
      </>
    )}
  </EnsCityProvider></StrategyNamesProvider></WalletProvider>;
}
