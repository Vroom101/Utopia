import { useRef, useState } from 'react';
import type { ChangeEvent } from 'react';
import { ReplayError, ReplayPlayer } from '../replay/index.ts';
import { matchingVerifierReport, p20RulesetDigest } from '../replay/retail.ts';
import type { RetailReplay } from '../replay/retail.ts';
import { IsoCanvas } from './IsoCanvas.tsx';
import { RetailViewer } from './RetailViewer.tsx';

type Loaded = {
  id: number;
  player: ReplayPlayer;
  fixture: boolean;
  retail: RetailReplay | null;
  standaloneReport?: RetailReplay['verification'];
};

function isVerifierResponse(value: unknown): boolean {
  return value !== null && typeof value === 'object' && 'ok' in value;
}

export function App() {
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [turn, setTurn] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [fixture, setFixture] = useState(false);
  const loadId = useRef(0);

  const onFile = async (event: ChangeEvent<HTMLInputElement>) => {
    const files = Array.from(event.target.files ?? []);
    if (!files.length) return;
    event.target.value = '';
    const id = ++loadId.current;
    try {
      const inputs: unknown[] = await Promise.all(files.map(async (file) => JSON.parse(await file.text())));
      if (id !== loadId.current) return;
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
      let retail = null;
      if (input && typeof input === 'object' && 'schemaVersion' in input && input.schemaVersion === '0.9') {
        retail = player.loadRetail(input, reports[0]);
      } else {
        if (hasReport) throw new ReplayError('INVALID_REPLAY', 'A retail verifier report requires a Ruleset 0.9 replay.');
        player.load(input);
      }
      setLoaded({ id, player, retail, fixture, standaloneReport: hasReport ? retail?.verification : undefined });
      setTurn(0);
      setError(null);
    } catch (e) {
      if (id === loadId.current) setError(e instanceof ReplayError ? e.code + ' · ' + e.message : String(e));
    }
  };

  return <>
    <header className="masthead">
      <div className="masthead-inner">
        <div className="brand"><span className="brand-mark" aria-hidden="true"><i /><i /><i /></span>
          <span className="brand-name">AgentCapital</span><span className="brand-divider" /><span className="brand-context">Town replay</span>
        </div>
        {loaded && <p className="synthetic-badge"><span aria-hidden="true" />
          {loaded.fixture ? 'FIXTURE' : 'IMPORTED REPLAY'}{loaded.retail && <small>{loaded.retail.matchManifest.rulesetSha256 === p20RulesetDigest ? 'P20 · UNCALIBRATED' : 'Ruleset 0.9'}</small>}
        </p>}
        <div className="replay-file">
          <label className="file-picker">Open replay / report<input type="file" multiple accept=".json,application/json" onChange={onFile} /></label>
          <label className="fixture-input"><input type="checkbox" checked={fixture} onChange={(e) => setFixture(e.target.checked)} /> Fixture file</label>
        </div>
      </div>
    </header>
    {error && <p className="loading" role="alert">{error}</p>}
    {!loaded && <main className="loading"><h1>Town replay</h1><p>Open a replay JSON for a selected Match attempt.</p></main>}
    {loaded?.retail && <RetailViewer key={loaded.id} player={loaded.player} doc={loaded.retail} fixture={loaded.fixture}
      standaloneReport={loaded.standaloneReport} />}
    {loaded && !loaded.retail && <main className="loading">
      <h1>Ruleset 0.8 replay</h1>
      <label>Turn {turn} <input type="range" min={0} max={60} value={turn} onChange={(e) => setTurn(Number(e.target.value))} /></label>
      <IsoCanvas snapshot={loaded.player.seek(String(turn))} />
    </main>}
  </>;
}
