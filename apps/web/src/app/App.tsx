import { useEffect, useRef, useState } from 'react';
import type { ChangeEvent, FormEvent } from 'react';
import { ReplayError, ReplayPlayer } from '../replay/index.ts';
import { matchingVerifierReport, p20RulesetDigest } from '../replay/retail.ts';
import type { RetailReplay } from '../replay/retail.ts';
import { verifyIdentitySnapshot } from '../identity/snapshot.ts';
import type { AgentIdentitySnapshotV1 } from '../identity/types.ts';
import { fetchReplayJson } from '../replay/remote-source.ts';
import { IsoCanvas } from './IsoCanvas.tsx';
import { RetailViewer } from './RetailViewer.tsx';
import { IdentityWorkbench } from '../identity/IdentityWorkbench.tsx';
import './identity.css';
import './theme.css';
import './game-ui.css';

type Loaded = {
  id: number;
  player: ReplayPlayer;
  fixture: boolean;
  origin: 'FIXTURE' | 'LOCAL' | 'REMOTE';
  retail: RetailReplay | null;
  standaloneReport?: RetailReplay['verification'];
};
type Page = 'arena' | 'register' | 'discover';

function isVerifierResponse(value: unknown): boolean {
  return value !== null && typeof value === 'object' && 'ok' in value;
}

export function App() {
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [turn, setTurn] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [fixture, setFixture] = useState(false);
  const [page, setPage] = useState<Page>('arena');
  const [identities, setIdentities] = useState<AgentIdentitySnapshotV1[]>([]);
  const [remoteReplayUrl, setRemoteReplayUrl] = useState('');
  const [remoteReportUrl, setRemoteReportUrl] = useState('');
  const [remoteBusy, setRemoteBusy] = useState(false);
  const loadId = useRef(0);
  const remoteRequest = useRef<AbortController | null>(null);

  useEffect(() => {
    let active = true;
    void (async () => {
      try {
        const stored = JSON.parse(localStorage.getItem('agentcapital.identity-directory.v1') ?? '[]') as unknown[];
        const checked = await Promise.all(stored.map(async (entry) => await verifyIdentitySnapshot(entry) ? entry as AgentIdentitySnapshotV1 : null));
        if (active) setIdentities(checked.filter((entry): entry is AgentIdentitySnapshotV1 => entry !== null));
      } catch { if (active) setIdentities([]); }
    })();
    return () => { active = false; };
  }, []);

  function saveIdentity(snapshot: AgentIdentitySnapshotV1) {
    setIdentities((current) => {
      const next = [snapshot, ...current.filter((item) => item.snapshotSha256 !== snapshot.snapshotSha256)];
      localStorage.setItem('agentcapital.identity-directory.v1', JSON.stringify(next));
      return next;
    });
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
    if (!remoteReplayUrl.trim() || remoteBusy) return;
    remoteRequest.current?.abort();
    const controller = new AbortController();
    remoteRequest.current = controller;
    const timeout = window.setTimeout(() => controller.abort(), 30_000);
    const id = ++loadId.current;
    setRemoteBusy(true);
    setError(null);
    try {
      const replay = await fetchReplayJson(remoteReplayUrl, 32 * 1024 * 1024, controller.signal);
      const inputs: unknown[] = [replay];
      if (remoteReportUrl.trim()) inputs.push(await fetchReplayJson(remoteReportUrl, 8 * 1024 * 1024, controller.signal));
      await loadInputs(inputs, 'REMOTE', id);
    } catch (e) {
      if (id === loadId.current) setError(e instanceof Error ? e.message : String(e));
    } finally {
      window.clearTimeout(timeout);
      if (remoteRequest.current === controller) remoteRequest.current = null;
      setRemoteBusy(false);
    }
  }

  return <>
    <header className="masthead">
      <div className="masthead-inner">
        <div className="brand"><span className="brand-mark" aria-hidden="true"><i /><i /><i /></span>
          <span className="brand-name">AgentCapital</span><span className="brand-divider" /><span className="brand-context">Game arena</span>
        </div>
        <nav className="primary-nav" aria-label="Main navigation">
          <button aria-current={page === 'arena' ? 'page' : undefined} onClick={() => setPage('arena')}>Arena</button>
          <button aria-current={page === 'register' ? 'page' : undefined} onClick={() => setPage('register')}>Register</button>
          <button aria-current={page === 'discover' ? 'page' : undefined} onClick={() => setPage('discover')}>Agent directory</button>
        </nav>
        {loaded && <p className="synthetic-badge"><span aria-hidden="true" />
          {loaded.origin === 'FIXTURE' ? 'FIXTURE' : loaded.origin === 'REMOTE' ? 'REMOTE REPLAY' : 'IMPORTED REPLAY'}{loaded.retail && <small>{loaded.retail.matchManifest.rulesetSha256 === p20RulesetDigest ? 'P20 · UNCALIBRATED' : 'Ruleset 0.9'}</small>}
        </p>}
        <div className="replay-file">
          <label className="file-picker">Open replay / report<input type="file" multiple accept=".json,application/json" onChange={onFile} /></label>
          <label className="fixture-input"><input type="checkbox" checked={fixture} onChange={(e) => setFixture(e.target.checked)} /> Fixture file</label>
        </div>
      </div>
    </header>
    {page !== 'arena' && <IdentityWorkbench key={page} startTab={page === 'register' ? 'register' : 'discover'} identities={identities} onSave={saveIdentity} />}
    {page === 'arena' && <>
    <details className="online-loader replay-launcher" open={!loaded}>
      <summary><span className="launcher-icon" aria-hidden="true">↗</span><span><strong>Open a spectator replay</strong><small>Load a historical match from a read-only JSON source</small></span><span className="launcher-chevron" aria-hidden="true">⌄</span></summary>
      <form onSubmit={(event) => void loadRemote(event)}>
        <label><span>Replay JSON URL <b>Required</b></span><input type="url" required value={remoteReplayUrl} onChange={(event) => setRemoteReplayUrl(event.target.value)} placeholder="https://arena.example/matches/match-01/replay.json" /></label>
        <label><span>Verifier report URL <i>Optional</i></span><input type="url" value={remoteReportUrl} onChange={(event) => setRemoteReportUrl(event.target.value)} placeholder="https://arena.example/matches/match-01/verification-report.json" /></label>
        <button className="identity-action primary" disabled={remoteBusy || !remoteReplayUrl.trim()}>{remoteBusy ? 'Loading replay…' : 'Load replay'}<span aria-hidden="true">→</span></button>
      </form>
      <p className="launcher-note"><span aria-hidden="true">ⓘ</span> Read-only GET · CORS-enabled HTTPS JSON · 32 MB replay / 8 MB report · no cookies sent. You can also use <b>Open replay / report</b> in the header for local files.</p>
    </details>
    {error && <p className="loading" role="alert">{error}</p>}
    {!loaded && <main className="loading arena-empty"><div className="empty-copy"><p className="empty-kicker">AGENTCAPITAL · SPECTATOR MODE</p><h1>Your next match,<br /><em>from every angle.</em></h1><p>Explore agent decisions, market activity, and turn-by-turn outcomes in a replay-backed city.</p><div className="empty-state-note"><span className="empty-pulse" />Waiting for a replay <i>·</i> No live Agent execution <i>·</i> No on-chain settlement connected</div></div><div className="empty-city" aria-hidden="true"><span /><span /><span /><span /><span /><span /><i /><i /><i /></div></main>}
    {loaded?.retail && <RetailViewer key={loaded.id} player={loaded.player} doc={loaded.retail} fixture={loaded.fixture}
      standaloneReport={loaded.standaloneReport} identities={identities} />}
    {loaded && !loaded.retail && <main className="loading">
      <h1>Ruleset 0.8 replay</h1>
      <label>Turn {turn} <input type="range" min={0} max={60} value={turn} onChange={(e) => setTurn(Number(e.target.value))} /></label>
      <IsoCanvas snapshot={loaded.player.seek(String(turn))} />
    </main>}
    </>}
  </>;
}
