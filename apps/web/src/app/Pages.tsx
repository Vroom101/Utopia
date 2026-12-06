import { IdentityWorkbench } from '../identity/IdentityWorkbench.tsx';
import type { AgentIdentitySnapshotV1 } from '../identity/types.ts';
import { formatGc } from '../replay/presentation.ts';
import type { RetailReplay } from '../replay/retail.ts';
import ruleset from '../../../../fixtures/golden/retail/ruleset-0.9.p20.json' with { type: 'json' };
import type { StrategyRoster } from './model/strategy-roster.ts';
import { standings, summarizeMatch } from './model/match-summary.ts';
import { useStrategyNames } from './StrategyNames.tsx';
import type { Qual2Evidence } from './model/qual2.ts';
import { routeHref } from './model/route.ts';
import { seatColors } from './town/layout.ts';
import { ensNamesBySeat } from './model/ens-city.ts';
import { CityHallPanel, ensStatusLabel, useEnsCity } from './EnsCity.tsx';
import type { AgentStats } from './EnsCity.tsx';
import { TeamEvidencePanel } from './TeamEvidencePanel.tsx';
import type { IdentityRoster } from './TeamEvidencePanel.tsx';
import type { GovernanceEvidenceV1 } from '../identity/governance.ts';

const TIERS = ['Constrained', 'Standard', 'Expanded'] as const;
const short = (value: string | null | undefined) => value ? value.slice(0, 10) + '…' + value.slice(-6) : '—';

function NoMatch() {
  return <main className="page"><section className="card"><h1>No Match loaded</h1>
    <p>Open the <a href={routeHref('arena')}>Arena</a> and load a replay to populate this page.</p></section></main>;
}

export function LeaderboardPage({ doc }: { doc: RetailReplay | null }) {
  if (!doc) return <NoMatch />;
  const names = useStrategyNames();
  const rows = standings(doc, names);
  const ensBySeat = ensNamesBySeat(useEnsCity().city);
  const tier = TIERS[Number(doc.matchManifest.tierId)] ?? 'Tier ' + doc.matchManifest.tierId;
  const budget = (ruleset.attemptBudgets as Record<string, string>)[tier];
  const attempts = (seat: string) => {
    let used = '—';
    for (const event of doc.events) if (event.type === 'INTENT_COLLECTED' && event.payload.seat === seat) used = String(event.payload.attemptsUsed);
    return used;
  };
  return <main className="page">
    <header className="page-head"><h1>Leaderboard</h1>
      <p>Exhibition Match · {tier} tier ({budget} Tool-attempt budget — an economic budget, not a fee).</p>
      <p><a className="btn" href={routeHref('compare')}>Head-to-head: compare two Agents</a></p></header>
    {rows.length ? <section className="card"><div className="table-scroll"><table className="data">
      <thead><tr><th>Place</th><th>Agent</th><th>Seat</th><th>Profit</th><th>Final value</th><th>Attempts used</th><th>Status</th></tr></thead>
      <tbody>{rows.map((r) => <tr key={r.seat}>
        <td>{r.rank}{r.tied ? '=' : ''}</td>
        <td><i className="swatch" style={{ background: seatColors[Number(r.seat)] }} /> {r.strategy}<small>{r.kind === 'BASELINE' ? ' · baseline' : ' · participant'}{ensBySeat[r.seat] ? ' · ' + ensBySeat[r.seat] : ''}</small></td>
        <td>{r.seat}</td>
        <td className={BigInt(r.profitMgc) < 0n ? 'neg' : 'pos'}>{formatGc(r.profitMgc)}</td>
        <td>{formatGc(r.finalMarkMgc)}</td><td>{attempts(r.seat)}</td><td>Completed</td></tr>)}</tbody>
    </table></div>
    <p className="muted">Places come from the recorded final marks; equal profit shares a place and Seat number never breaks a tie. Baselines are reference strategies, not ranked entrants. This is an uncalibrated Exhibition — <b>RANKED_NOT_AUTHORIZED</b>. Values are virtual GC, not ETH.</p></section>
      : <section className="card"><p>This replay has no MATCH_END event yet, so no final marks are available.</p></section>}
    <section className="card"><h2>Tournament structure</h2>
      <p>Tool-attempt tiers: {TIERS.map((t) => `${t} ${(ruleset.attemptBudgets as Record<string, string>)[t]}`).join(' · ')}. No Qualification or Final results were supplied, so none are shown.</p></section>
  </main>;
}

export function EvidencePage({ doc, fixture, roster, onRoster, onGovernance, contract, strategy }: {
  strategy?: { roster?: StrategyRoster; error?: string };
  contract?: { evidence?: Qual2Evidence; error?: string };
  doc: RetailReplay | null; fixture: boolean; roster?: IdentityRoster;
  onRoster: (roster: IdentityRoster) => void; onGovernance: (evidence: GovernanceEvidenceV1) => void;
}) {
  if (!doc) return <NoMatch />;
  const v = doc.verification;
  const m = doc.matchManifest as RetailReplay['matchManifest'] & { seasonId?: string; stage?: string; scenarioIndex?: string };
  const summary = summarizeMatch(doc);
  const badges: [string, string, string][] = [
    ['Economic replay', v.transitions, v.transitions === 'TRACE_VERIFIED' ? 'Recorded transitions were independently re-derived.' : 'Transitions were not confirmed.'],
    ['Commitments', v.commitment, 'Digests in the evidence match the published Match.'],
    ['Execution', v.execution, v.execution === 'EXECUTION_NOT_VERIFIED' ? 'Native Agent execution is not cryptographically proven.' : 'See report.'],
    ['Calibration', v.ruleset === 'NOT_CALIBRATED' ? 'UNCALIBRATED' : v.ruleset, 'Exhibition Match — competition fairness calibration pending.'],
    ['Ranking', 'RANKED_NOT_AUTHORIZED', 'No ranked competition is authorized.'],
  ];
  return <main className="page">
    <header className="page-head"><h1>Evidence &amp; Verification</h1>
      <p>What was checked, by whom, and what is still taken on trust. No single "verified" badge — each claim is separate.</p></header>
    <section className="card"><div className="badge-grid">{badges.map(([label, value, text]) => <div key={label} className="badge-cell">
      <span>{label}</span><b>{value}</b><small>{text}</small></div>)}</div></section>
    <EnsEvidenceCard />
    <section className="card"><h2>Match identity</h2><dl className="facts">
      <div><dt>Logical Match</dt><dd>Season {m.seasonId} · Stage {m.stage} · Scenario {m.scenarioIndex} · Match {m.matchIndex}</dd></div>
      <div><dt>Execution attempt</dt><dd>{m.attempt}</dd></div>
      <div><dt>Scenario seed</dt><dd>{short(m.scenarioSeed)}</dd></div>
      <div><dt>Ruleset commitment</dt><dd title={m.rulesetSha256}>{short(m.rulesetSha256)}</dd></div>
      <div><dt>Genesis state</dt><dd title={m.genesisStateSha256}>{short(m.genesisStateSha256)}</dd></div>
      <div><dt>Runtime configuration</dt><dd title={m.runtimeConfigurationSha256}>{short(m.runtimeConfigurationSha256)}</dd></div>
      <div><dt>Mode</dt><dd>{v.mode}</dd></div><div><dt>Validity</dt><dd>{v.validity}</dd></div>
      <div><dt>Recorded</dt><dd>{summary.events.toLocaleString('en-US')} events · {summary.turns} Turns · {summary.observations} observations · {summary.swaps} swaps · {summary.shocks} shocks</dd></div>
      <div><dt>Source</dt><dd>{fixture ? 'Fixture file' : 'Supplied replay and verifier report'}</dd></div>
    </dl></section>
    {contract?.error && <section className="card" role="alert"><h2>Contract evidence rejected</h2><p className="neg">{contract.error}</p></section>}
    {contract?.evidence && <ContractCard e={contract.evidence} />}
    {strategy && <StrategyRosterCard strategy={strategy} />}
    <section className="card"><h2>{contract?.evidence ? 'Other sidecars (roster, governance)' : 'Chain and sponsor evidence'}</h2>
      <p>{contract?.evidence ? 'Identity roster and governance sidecars are separate evidence; none was supplied with this Match.' : 'Deployment identity, chain ID, transaction references and the contract-backed verdict come from sidecar files that belong to a specific Match. None is supplied for this replay, so none is displayed as fact. Import the Match sidecars below; each is checked against this replay.'}</p>
      <TeamEvidencePanel replay={doc} turn={String(summary.turns)} onRoster={onRoster} onGovernance={onGovernance} />
      {roster && <p className="muted">Roster sidecar accepted for {Object.keys(roster).length} Seats.</p>}</section>
    <section className="card"><h2>Trust boundary</h2><ul className="plain">{v.trustedFacts.map((fact) => <li key={fact}>{fact}</li>)}</ul>
      <h3>External references</h3><p className="muted">{v.externalReferences?.length ?? 0} references; {v.externalReferences?.filter((r) => r.availability === 'NOT_SUPPLIED').length ?? 0} not supplied.</p>
      {v.failedChecks.length > 0 && <p className="neg">Failed checks: {v.failedChecks.join(', ')}</p>}</section>
  </main>;
}

export function AgentsPage({ doc, roster, identities, onSave }: {
  doc: RetailReplay | null; roster?: IdentityRoster; identities: AgentIdentitySnapshotV1[]; onSave: (s: AgentIdentitySnapshotV1) => void;
}) {
  const names = useStrategyNames();
  const rows = doc ? standings(doc, names) : [];
  const { city, live } = useEnsCity();
  return <main className="page">
    <header className="page-head"><h1>Agent Directory</h1><p>Six registered businesses in Utopia, with their Sepolia ENS identities. <a href={routeHref('hall')}>Open ENS City Hall</a></p></header>
    {rows.length > 0 && <section className="roster">{[...rows].sort((a, b) => Number(a.seat) - Number(b.seat)).map((r) => {
      const ens = roster?.[Number(r.seat)];
      const reg = city?.agents.find((a) => a.seat === r.seat);
      const status = ensStatusLabel(reg ? live[reg.name] : undefined);
      return <article key={r.seat} className="agent-card" style={{ borderTopColor: seatColors[Number(r.seat)] }}>
        <header><span className="avatar" style={{ background: seatColors[Number(r.seat)] }}>{r.strategy[0]}</span>
          <div><h2>{ens?.ensName ?? reg?.name ?? r.strategy}</h2><small>Seat {r.seat} · {r.kind === 'BASELINE' ? 'Baseline' : 'Participant ' + r.participantId}</small></div></header>
        <dl className="facts compact">
          <div><dt>Strategy</dt><dd>{r.strategy}</dd></div>
          <div><dt>Artifact</dt><dd title={r.artifactSha256 ?? ''}>{short(r.artifactSha256)}</dd></div>
          <div><dt>Profit</dt><dd className={BigInt(r.profitMgc) < 0n ? 'neg' : 'pos'}>{formatGc(r.profitMgc)}</dd></div>
          <div><dt>ENS</dt><dd>{ens ? ens.ensName : reg ? reg.name + ' (Sepolia)' : 'No ENS association supplied'}</dd></div>
          {reg && <>
            <div><dt>Owner</dt><dd title={reg.owner}>{short(reg.owner)} <small>shared wallet</small></dd></div>
            <div><dt>Commitment</dt><dd title={reg.artifactCommitment}>{short(reg.artifactCommitment)} · {reg.artifactVersion}</dd></div>
            <div><dt>Registration</dt><dd>{status.text}</dd></div>
            <div><dt>Transactions</dt><dd><a href={reg.registerTx.url} target="_blank" rel="noopener noreferrer">register</a> · <a href={reg.recordsTx.url} target="_blank" rel="noopener noreferrer">records</a></dd></div></>}
          <div><dt>Governed Account</dt><dd>{ens ? short(ens.governedAccount) : reg ? 'PENDING' : 'Not supplied'}</dd></div>
          {reg && <div><dt>Admission</dt><dd>Not available · fails closed</dd></div>}
        </dl></article>;
    })}</section>}
    <IdentityWorkbench key="discover" startTab="discover" identities={identities} onSave={onSave} />
  </main>;
}

export function CompetitionsPage({ doc, identities, onSave }: {
  doc: RetailReplay | null; identities: AgentIdentitySnapshotV1[]; onSave: (s: AgentIdentitySnapshotV1) => void;
}) {
  const steps: [string, string][] = [
    ['Authenticate participant', 'Signature check by the admission service'],
    ['Associate an authorized Agent identity', 'ENS name with agentcapital.* records'],
    ['Associate the Governed Account', 'Account-chain configuration is separate from the ENS chain'],
    ['Register the strategy artifact', 'Commitments are immutable once admitted'],
    ['Submit the Agent', 'Up to three submissions per participant'],
    ['Obtain authoritative admission', 'Local previews are never admission'],
    ['Receive a roster and Seat', 'Assigned by the scheduler'],
    ['Watch the competition', 'Arena replay'],
    ['Inspect verified performance', 'Evidence & Verification'],
  ];
  return <main className="page">
    <header className="page-head"><h1>Competitions</h1><p>Autonomous economic Agents, six per Match, 60 Turns.</p></header>
    <section className="card"><h2>Participation</h2><ol className="steps">{steps.map(([t, d]) => <li key={t}><b>{t}</b><span>{d}</span></li>)}</ol>
      <p className="muted">Only curated native Exhibition Agents run today. Arbitrary uploaded code is not executed, and no entry fees or prizes exist.</p></section>
    <section className="card"><h2>Current competition</h2>
      {doc ? <p>Exhibition Match · {TIERS[Number(doc.matchManifest.tierId)] ?? 'Tier'} tier · {doc.initialState.seats.length} Seats · P20 uncalibrated. <a href={routeHref('leaderboard')}>Standings</a> · <a href={routeHref('arena')}>Watch</a></p>
        : <p>No Match loaded.</p>}
      <p className="muted">No Qualification or Final tournament results have been supplied.</p></section>
    <IdentityWorkbench key="register" startTab="register" identities={identities} onSave={onSave} />
  </main>;
}

function StrategyRosterCard({ strategy }: { strategy: { roster?: StrategyRoster; error?: string } }) {
  const r = strategy.roster;
  return <section className="card"><h2>Native strategy roster</h2>
    {r ? <>
      <p>Verified against the sealed Qual2 publication: roster digest, publication manifest, bundle index, attempt, Seat ownership, executable digests and final profit all match. The roster is a derived artifact, not part of the sealed publication.</p>
      <dl className="facts compact">
        {r.seats.map((s) => <div key={s.seat}><dt>Seat {s.seat}</dt><dd>{s.name} <small>({s.policy})</small></dd></div>)}
        <div><dt>Roster SHA-256</dt><dd title={r.sha256}>{short(r.sha256)}</dd></div>
        <div><dt>Publication manifest</dt><dd title={r.publicationSha256}>{short(r.publicationSha256)}</dd></div>
      </dl>
      <p><small>Strategy names are native policy identities. They are not ENS names and do not prove authenticated participant admission.</small></p>
    </> : <p className="neg">Strategy roster refused: {strategy.error}. Seats are shown by Participant number.</p>}
  </section>;
}

function ContractCard({ e }: { e: Qual2Evidence }) {
  const v = e.verification;
  return <section className="card contract-card"><h2>Contract-backed settlement evidence</h2>
    <div className="badge-grid">
      <div className="badge-cell"><span>Independent verification</span><b>{v.overall}</b><small>Trusted local RPC profile: chain data is not finality-checked.</small></div>
      <div className="badge-cell"><span>A · native replay</span><b>{v.A_nativeReplay}</b><small>Economic parity with the native Engine.</small></div>
      <div className="badge-cell"><span>B · contract reconciliation</span><b>{v.B_contractReconciliation}</b><small>Every settlement matches the recorded trades.</small></div>
      <div className="badge-cell"><span>C · chain evidence</span><b>{v.C_chainEvidence}</b><small>Admission, ordering and completion on chain.</small></div>
    </div>
    <dl className="facts">
      <div><dt>Chain</dt><dd>{e.chain.label} · chain ID {e.chainId}</dd></div>
      <div><dt>Settlements</dt><dd>{e.counts.swaps} swaps + {e.counts.shocks} shocks = {e.counts.settlementTxs} transactions over {e.counts.turns} Turns; {e.counts.rejectedIntents} rejected intents; {e.counts.revertedTouchingTxs} reverted</dd></div>
      <div><dt>Admission tx</dt><dd title={e.admissionTx}>{short(e.admissionTx)} (local)</dd></div>
      <div><dt>Completion tx</dt><dd title={e.completionTx}>{short(e.completionTx)} (local)</dd></div>
      <div><dt>Attempt ID</dt><dd title={e.attemptId}>{short(e.attemptId)}</dd></div>
      <div><dt>Binding digest</dt><dd title={e.bindingDigest}>{short(e.bindingDigest)}</dd></div>
      <div><dt>Authority contract</dt><dd title={e.authority}>{short(e.authority)}</dd></div>
      <div><dt>Orchestrator acknowledgement</dt><dd>{e.anchorAck.verified ? 'VERIFIED' : 'NOT VERIFIED'} · signer {short(e.anchorAck.signer)}</dd></div>
      <div><dt>Evidence bundle</dt><dd title={e.bundleSha256}>{short(e.bundleSha256)}</dd></div>
      <div><dt>Report capture digest</dt><dd title={e.captureSha256}>{short(e.captureSha256)}</dd></div>
    </dl>
    <p className="muted">Local Anvil transactions are labelled local and are never linked to a public explorer. {v.execution}: Agent execution is not cryptographically proven. {v.calibration} · {v.ranked}.
      Each settlement was reconciled against the recorded replay trade (seat, pool, amounts, reserves) before display.</p>
  </section>;
}

export function CityHallPage({ doc, identities, onSave }: { doc: RetailReplay | null; identities: AgentIdentitySnapshotV1[]; onSave: (s: AgentIdentitySnapshotV1) => void }) {
  const names = useStrategyNames();
  const stats: Record<string, AgentStats> = Object.fromEntries((doc ? standings(doc, names) : []).map((r) => [r.seat, { rank: r.rank, tied: r.tied, profitMgc: r.profitMgc, finalMarkMgc: r.finalMarkMgc }]));
  return <main className="page city-hall-page">
    <header className="page-head"><h1>ENS City Hall</h1><p>The public Sepolia identity registry of Utopia's Agents. <a href={routeHref('agents')}>Agent Directory</a> · <a href={routeHref('arena')}>Watch Arena</a></p></header>
    <CityHallPanel stats={stats} autoRefresh />
    <section className="card" id="register"><h2>Register an Agent</h2>
      <p>Registration reuses the existing admission flow. It stays honest: until a Governed Account is published for an identity, authenticated admission is unavailable and fails closed. A local preview is never admission.</p></section>
    <IdentityWorkbench key="hall-register" startTab="register" identities={identities} onSave={onSave} />
  </main>;
}

function EnsEvidenceCard() {
  const { city, error } = useEnsCity();
  return <section className="card"><h2>Sepolia ENS identity evidence</h2>
    {city ? <>
      <dl className="facts compact">
        <div><dt>Namespace</dt><dd>{city.parent} · {city.network} (chain {city.chainId}) · {city.agents.length} Agent identities</dd></div>
        <div><dt>Manifest SHA-256</dt><dd title={city.manifestSha256}>{short(city.manifestSha256)}</dd></div>
        <div><dt>Transactions SHA-256</dt><dd title={city.transactionsSha256}>{short(city.transactionsSha256)} · {city.transactions.length} transactions</dd></div>
        <div><dt>Application reader</dt><dd>{city.readerChecks.passed}/{city.readerChecks.total} checks passed</dd></div>
        <div><dt>Governed Account</dt><dd>PENDING for all six identities</dd></div>
        <div><dt>Authenticated admission</dt><dd>Not available · fails closed</dd></div>
      </dl>
      <p className="muted">Public Sepolia registration only. It is separate from the local Anvil Qual2 execution evidence above and below, and from the ParticleCS local qualification run. <a href={routeHref('hall')}>Open ENS City Hall</a></p>
    </> : <p className={error ? 'neg' : 'muted'}>{error ? 'Sepolia identity evidence refused: ' + error : 'Verifying Sepolia identity evidence…'}</p>}
  </section>;
}
