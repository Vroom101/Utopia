import { useEffect, useRef, useState } from 'react';
import type { ChangeEvent, FormEvent } from 'react';
import { ReplayError, ReplayPlayer } from '../replay/index.ts';
import { matchingVerifierReport, p20RulesetDigest } from '../replay/retail.ts';
import type { RetailReplay } from '../replay/retail.ts';
import { loadVerifiedIdentities, persistIdentityDirectory } from '../identity/storage.ts';
import type { AgentIdentitySnapshotV1 } from '../identity/types.ts';
import { fetchReplayJson } from '../replay/remote-source.ts';
import { loadPublishedQual2 } from '../replay/published-match.ts';
import type { PublishedMatchEvidence } from '../replay/published-match.ts';
import { IsoCanvas } from './IsoCanvas.tsx';
import { RetailViewer } from './RetailViewer.tsx';
import { IdentityWorkbench } from '../identity/IdentityWorkbench.tsx';
import './styles/tokens.css';
import './styles/app.css';
import './styles/city-workspace.css';

type Loaded = {
  id: number;
  player: ReplayPlayer;
  fixture: boolean;
  origin: 'FIXTURE' | 'LOCAL' | 'REMOTE';
  retail: RetailReplay | null;
  standaloneReport?: RetailReplay['verification'];
  publishedEvidence?: PublishedMatchEvidence;
};
type Page = 'arena' | 'register' | 'discover';

function isVerifierResponse(value: unknown): boolean {
  return value !== null && typeof value === 'object' && 'ok' in value;
}

function TycoonTitleLogo() {
  return (
    <div className="tycoon-logo-lockup">
      <h1 className="sr-only">Utopia Retail Tycoon</h1>
      <svg className="tycoon-logo-svg" viewBox="0 0 680 185" role="img" aria-label="Utopia Retail Tycoon">
        <defs>
          <linearGradient id="logo-face" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#edffc8" />
            <stop offset="48%" stopColor="#a9e86f" />
            <stop offset="100%" stopColor="#62ad4b" />
          </linearGradient>
          <linearGradient id="logo-ribbon" x1="0" y1="0" x2="1" y2="0">
            <stop offset="0%" stopColor="#1b5e38" />
            <stop offset="50%" stopColor="#2a804c" />
            <stop offset="100%" stopColor="#1b5e38" />
          </linearGradient>
          <filter id="logo-shadow" x="-10%" y="-10%" width="120%" height="135%">
            <feDropShadow dx="0" dy="4" stdDeviation="0" floodColor="#164126" floodOpacity="0.9" />
            <feDropShadow dx="0" dy="9" stdDeviation="8" floodColor="#123423" floodOpacity="0.28" />
          </filter>
        </defs>

        {/* Subtle skyline crown perched above the wordmark */}
        <g transform="translate(278, 8)" opacity="0.96">
          <rect x="48" y="8" width="16" height="24" rx="2" fill="#7cd4f5" stroke="#0b2c22" strokeWidth="2.5" />
          <polygon points="56,0 60,8 52,8" fill="#f5be4f" stroke="#0b2c22" strokeWidth="2" />
          <polygon points="24,18 36,10 48,18 48,32 24,32" fill="#f4b56a" stroke="#0b2c22" strokeWidth="2.5" />
          <polygon points="64,16 78,9 92,16 92,32 64,32" fill="#6be088" stroke="#0b2c22" strokeWidth="2.5" />
          <rect x="96" y="19" width="16" height="13" rx="2" fill="#f9e29c" stroke="#0b2c22" strokeWidth="2.5" />
          <rect x="10" y="21" width="14" height="11" rx="2" fill="#82e0aa" stroke="#0b2c22" strokeWidth="2.5" />
        </g>

        {/* Sculpted 3D game wordmark */}
        <text
          x="340"
          y="108"
          textAnchor="middle"
          fontFamily='"Arial Rounded MT Bold", "Trebuchet MS", "Segoe UI", sans-serif'
          fontWeight="900"
          fontSize="72"
          letterSpacing="-2.2"
          fill="url(#logo-face)"
          stroke="#0b2c22"
          strokeWidth="8"
          strokeLinejoin="round"
          paintOrder="stroke fill"
          filter="url(#logo-shadow)"
        >
          Utopia
        </text>

        {/* Cozy meadow-green tycoon ribbon badge */}
        <g transform="translate(205, 128)" filter="url(#logo-shadow)">
          <rect x="0" y="0" width="270" height="36" rx="18" fill="#f2f7df" stroke="#47804a" strokeWidth="2" />
          <text
            x="135"
            y="24"
            textAnchor="middle"
            fontFamily='"Trebuchet MS", "Segoe UI", sans-serif'
            fontWeight="800"
            fontSize="14"
            letterSpacing="3.2"
            fill="#285838"
          >
            RETAIL VALLEY
          </text>
        </g>
      </svg>
    </div>
  );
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
  const [showRemoteModal, setShowRemoteModal] = useState(false);
  const loadId = useRef(0);
  const remoteRequest = useRef<AbortController | null>(null);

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

  async function loadInputs(inputs: unknown[], origin: Loaded['origin'], id: number, publishedEvidence?: PublishedMatchEvidence) {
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
    setLoaded({ id, player, retail, fixture: isFixture, origin, standaloneReport: hasReport ? retail?.verification : undefined, publishedEvidence });
    setTurn(0);
    setError(null);
    setShowRemoteModal(false);
  }

  async function loadPublished() {
    const id = ++loadId.current;
    setError(null);
    try {
      const published = await loadPublishedQual2();
      await loadInputs([published.replay, published.viewerReport], 'LOCAL', id, published.evidence);
    } catch (e) {
      if (id === loadId.current) setError(e instanceof Error ? e.message : String(e));
    }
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
    <header className={'masthead' + (page === 'arena' ? '' : ' identity-masthead')}>
      <div className="masthead-inner">
        <div className="brand">
          <span className="brand-mark" aria-hidden="true"><i /><i /><i /></span>
          <span className="brand-name">Utopia</span>
          <span className="brand-context">Tycoon</span>
        </div>

        <nav className="primary-nav" aria-label="Main navigation">
          <button type="button" aria-current={page === 'arena' ? 'page' : undefined} onClick={() => setPage('arena')}>Arena</button>
          <button type="button" aria-current={page === 'register' ? 'page' : undefined} onClick={() => setPage('register')}>Register</button>
          <button type="button" aria-current={page === 'discover' ? 'page' : undefined} onClick={() => setPage('discover')}>Agent directory</button>
        </nav>

        <div className="masthead-actions">
          {loaded && (
            <p className="synthetic-badge">
              <span aria-hidden="true" />
              {loaded.origin === 'FIXTURE' ? 'FIXTURE' : loaded.origin === 'REMOTE' ? 'REMOTE REPLAY' : 'IMPORTED REPLAY'}
              {loaded.retail && <small>{loaded.retail.matchManifest.rulesetSha256 === p20RulesetDigest ? 'P20 · UNCALIBRATED' : 'Ruleset 0.9'}</small>}
            </p>
          )}
          <div className="replay-file">
            <button type="button" className="round-icon-btn" title="Load remote replay URL" aria-label="Load remote replay URL" onClick={() => setShowRemoteModal(true)}>↗</button>
            <label className="file-picker">
              Open replay / report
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

    {page !== 'arena' && (
      <IdentityWorkbench
        key={page}
        startTab={page === 'register' ? 'register' : 'discover'}
        identities={identities}
        onSave={saveIdentity}
      />
    )}

    {page === 'arena' && !loaded && (
      <main className="tycoon-title-screen">
        <img className="tycoon-bg-img" src="./assets/utopia-valley-bg.png" alt="" aria-hidden="true" />
        <div className="tycoon-sky-scrim" aria-hidden="true" />

        <div className="quest-badge-card">
          <div className="quest-badge-text">
            <strong>Ruleset 0.9 P20<br />Town Spectator</strong>
            <label className="quest-play-pill">
              • LOAD REPLAY •
              <input type="file" multiple accept=".json,application/json" onChange={onFile} />
            </label>
          </div>
          <div className="quest-emblem" aria-hidden="true">🏙️</div>
        </div>

        <div className="tycoon-hero-center">
          <TycoonTitleLogo />
          <div className="tycoon-cta-stack">
            <label className="tycoon-main-pill">
              Open Match Replay
              <input type="file" multiple accept=".json,application/json" onChange={onFile} />
            </label>
            <button type="button" className="tycoon-mini-pill tycoon-published-pill" onClick={() => void loadPublished()}>
              Load verified Qual2 replay
            </button>
            <span className="tycoon-cta-dot" aria-hidden="true" />
            <div className="tycoon-secondary-pills">
              <button type="button" className="tycoon-mini-pill" onClick={() => setShowRemoteModal(true)}>Paste Replay URL</button>
              <button type="button" className="tycoon-mini-pill" onClick={() => setPage('register')}>ENSv2 City Hall</button>
            </div>
          </div>
        </div>

        <div className="tycoon-bottom-bar">
          <div className="tycoon-spec-pills">
            <span className="tycoon-spec-pill"><span className="empty-pulse" aria-hidden="true" /> Spectator mode · Read-only</span>
            <span className="tycoon-spec-pill"><b>6</b> Autonomous Merchants</span>
            <span className="tycoon-spec-pill"><b>60</b> Turns</span>
            <span className="tycoon-spec-pill"><b>P20</b> Uncalibrated</span>
          </div>
        </div>
      </main>
    )}

    {page === 'arena' && loaded && (
      <>
        {loaded.retail && (
          <RetailViewer
            key={loaded.id}
            player={loaded.player}
            doc={loaded.retail}
            fixture={loaded.fixture}
            standaloneReport={loaded.standaloneReport}
            identities={identities}
            publishedEvidence={loaded.publishedEvidence}
          />
        )}
        {!loaded.retail && (
          <main className="identity-page">
            <section className="panel" style={{ padding: '20px', display: 'grid', gap: '12px' }}>
              <div>
                <p className="map-region">LEGACY REPLAY VIEWER</p>
                <h1>Ruleset 0.8 replay</h1>
              </div>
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
  </>;
}
