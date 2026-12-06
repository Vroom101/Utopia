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
import { SunsetPageShell } from './SunsetShell.tsx';
import './styles/sunset-pages.css';

const TIERS = ['Constrained', 'Standard', 'Expanded'] as const;
const short = (value: string | null | undefined) => (value ? value.slice(0, 10) + '…' + value.slice(-6) : '—');

function NoMatch() {
  return (
    <SunsetPageShell>
      <section className="glass-card sunset-card">
        <h1>No Match loaded</h1>
        <p className="sunset-muted">
          Open the <a href={routeHref('arena')}>Arena</a> and load a replay to populate this page.
        </p>
      </section>
    </SunsetPageShell>
  );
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
  const topThree = rows.slice(0, 3);

  return (
    <SunsetPageShell className="leaderboard-page">
      <header className="sunset-page-head">
        <div>
          <span className="home-eyebrow"><i /> STANDINGS &amp; RESULTS</span>
          <h1>
            Match <em>Leaderboard.</em>
          </h1>
          <p>
            Exhibition Match · {tier} tier ({budget} Tool-attempt budget — an economic budget, not a fee).
          </p>
        </div>
        <div className="sunset-head-actions">
          <a className="sunset-action-pill primary" href={routeHref('compare')}>
            Head-to-head comparison <span aria-hidden="true">↗</span>
          </a>
          <a className="sunset-action-pill" href={routeHref('arena')}>
            Watch Arena
          </a>
        </div>
      </header>

      {topThree.length > 0 && (
        <section className="podium-grid" aria-label="Top three standings">
          {topThree.map((r, index) => (
            <article
              key={r.seat}
              className={`glass-card podium-card place-${index + 1}`}
              style={{ borderTopColor: seatColors[Number(r.seat)] }}
            >
              <div className="podium-top">
                <span className="podium-rank">
                  #{String(r.rank).padStart(2, '0')}
                  {r.tied ? '=' : ''}
                </span>
                <span className="podium-seat">
                  Seat {r.seat} · {r.kind === 'BASELINE' ? 'Baseline' : 'Participant'}
                </span>
              </div>
              <h2>{r.strategy}</h2>
              <div className="podium-ens">{ensBySeat[r.seat] ?? 'No ENS association supplied'}</div>
              <div className="podium-metrics">
                <div>
                  <span>Marked profit</span>
                  <strong className={BigInt(r.profitMgc) < 0n ? 'sunset-neg' : 'sunset-pos'}>{formatGc(r.profitMgc)}</strong>
                </div>
                <div>
                  <span>Final value</span>
                  <strong>{formatGc(r.finalMarkMgc)}</strong>
                </div>
              </div>
            </article>
          ))}
        </section>
      )}

      {rows.length ? (
        <section className="glass-card sunset-card">
          <h2>Full standings</h2>
          <div className="sunset-table-scroll">
            <table className="sunset-table">
              <thead>
                <tr>
                  <th>Place</th>
                  <th>Agent</th>
                  <th>Seat</th>
                  <th>Profit</th>
                  <th>Final value</th>
                  <th>Attempts used</th>
                  <th>Status</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((r) => (
                  <tr key={r.seat}>
                    <td>
                      <span className="rank-num">
                        {r.rank}
                        {r.tied ? '=' : ''}
                      </span>
                    </td>
                    <td>
                      <i className="swatch" style={{ background: seatColors[Number(r.seat)] }} />
                      {r.strategy}
                      <small>
                        {r.kind === 'BASELINE' ? ' · baseline' : ' · participant'}
                        {ensBySeat[r.seat] ? ' · ' + ensBySeat[r.seat] : ''}
                      </small>
                    </td>
                    <td>{r.seat}</td>
                    <td className={BigInt(r.profitMgc) < 0n ? 'sunset-neg' : 'sunset-pos'}>{formatGc(r.profitMgc)}</td>
                    <td>{formatGc(r.finalMarkMgc)}</td>
                    <td>{attempts(r.seat)}</td>
                    <td>
                      <span className="status-pill">Completed</span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <p className="sunset-muted" style={{ marginTop: 16 }}>
            Places come from the recorded final marks; equal profit shares a place and Seat number never breaks a tie. Baselines are reference strategies, not ranked entrants. This is an uncalibrated Exhibition — <b>RANKED_NOT_AUTHORIZED</b>. Values are virtual GC, not ETH.
          </p>
        </section>
      ) : (
        <section className="glass-card sunset-card">
          <p className="sunset-muted">This replay has no MATCH_END event yet, so no final marks are available.</p>
        </section>
      )}

      <section className="glass-card sunset-card">
        <h2>Tournament structure</h2>
        <p className="sunset-muted">No Qualification or Final results were supplied, so none are shown. Tool-attempt budgets by tier:</p>
        <div className="tier-grid">
          {TIERS.map((t) => (
            <div key={t} className={`tier-tile ${t === tier ? 'active' : ''}`}>
              <span>{t === tier ? `${t} · Active` : t}</span>
              <strong>{(ruleset.attemptBudgets as Record<string, string>)[t]} attempts</strong>
            </div>
          ))}
        </div>
      </section>
    </SunsetPageShell>
  );
}

export function EvidencePage({
  doc,
  fixture,
  roster,
  onRoster,
  onGovernance,
  contract,
  strategy,
}: {
  strategy?: { roster?: StrategyRoster; error?: string };
  contract?: { evidence?: Qual2Evidence; error?: string };
  doc: RetailReplay | null;
  fixture: boolean;
  roster?: IdentityRoster;
  onRoster: (roster: IdentityRoster) => void;
  onGovernance: (evidence: GovernanceEvidenceV1) => void;
}) {
  if (!doc) return <NoMatch />;
  const v = doc.verification;
  const m = doc.matchManifest as RetailReplay['matchManifest'] & { seasonId?: string; stage?: string; scenarioIndex?: string };
  const summary = summarizeMatch(doc);
  const badges: [string, string, string, boolean][] = [
    [
      'Economic replay',
      v.transitions,
      v.transitions === 'TRACE_VERIFIED' ? 'Recorded transitions were independently re-derived.' : 'Transitions were not confirmed.',
      v.transitions === 'TRACE_VERIFIED',
    ],
    ['Commitments', v.commitment, 'Digests in the evidence match the published Match.', v.commitment === 'VERIFIED' || v.commitment === 'COMMITMENTS_VERIFIED'],
    [
      'Execution',
      v.execution,
      v.execution === 'EXECUTION_NOT_VERIFIED' ? 'Native Agent execution is not cryptographically proven.' : 'See report.',
      v.execution !== 'EXECUTION_NOT_VERIFIED',
    ],
    [
      'Calibration',
      v.ruleset === 'NOT_CALIBRATED' ? 'UNCALIBRATED' : v.ruleset,
      'Exhibition Match — competition fairness calibration pending.',
      v.ruleset !== 'NOT_CALIBRATED',
    ],
    ['Ranking', 'RANKED_NOT_AUTHORIZED', 'No ranked competition is authorized.', false],
  ];

  return (
    <SunsetPageShell className="evidence-page">
      <header className="sunset-page-head">
        <div>
          <span className="home-eyebrow"><i /> VERIFICATION &amp; ARTIFACTS</span>
          <h1>
            Evidence &amp; <em>Verification.</em>
          </h1>
          <p>What was checked, by whom, and what is still taken on trust. No single “verified” badge — each claim is separate.</p>
        </div>
        <div className="sunset-head-actions">
          <a className="sunset-action-pill primary" href={routeHref('hall')}>
            ENS City Hall <span aria-hidden="true">↗</span>
          </a>
          <a className="sunset-action-pill" href={routeHref('leaderboard')}>
            Leaderboard
          </a>
        </div>
      </header>

      <section className="verdict-grid" aria-label="Verification verdicts">
        {badges.map(([label, value, text, isOk]) => (
          <div key={label} className={`glass-card verdict-cell ${isOk ? 'ok' : 'caution'}`}>
            <span>{label}</span>
            <b>{value}</b>
            <small>{text}</small>
          </div>
        ))}
      </section>

      <div className="sunset-grid-2">
        <section className="glass-card sunset-card">
          <h2>Match identity</h2>
          <dl className="sunset-facts">
            <div>
              <dt>Logical Match</dt>
              <dd>
                Season {m.seasonId} · Stage {m.stage} · Scenario {m.scenarioIndex} · Match {m.matchIndex}
              </dd>
            </div>
            <div>
              <dt>Execution attempt</dt>
              <dd>{m.attempt}</dd>
            </div>
            <div>
              <dt>Mode</dt>
              <dd>{v.mode}</dd>
            </div>
            <div>
              <dt>Validity</dt>
              <dd>{v.validity}</dd>
            </div>
            <div>
              <dt>Scenario seed</dt>
              <dd>{short(m.scenarioSeed)}</dd>
            </div>
            <div>
              <dt>Ruleset commitment</dt>
              <dd title={m.rulesetSha256}>{short(m.rulesetSha256)}</dd>
            </div>
            <div>
              <dt>Genesis state</dt>
              <dd title={m.genesisStateSha256}>{short(m.genesisStateSha256)}</dd>
            </div>
            <div>
              <dt>Runtime configuration</dt>
              <dd title={m.runtimeConfigurationSha256}>{short(m.runtimeConfigurationSha256)}</dd>
            </div>
            <div>
              <dt>Recorded</dt>
              <dd>
                {summary.events.toLocaleString('en-US')} events · {summary.turns} Turns · {summary.observations} observations · {summary.swaps} swaps · {summary.shocks} shocks
              </dd>
            </div>
            <div>
              <dt>Source</dt>
              <dd>{fixture ? 'Fixture file' : 'Supplied replay and verifier report'}</dd>
            </div>
          </dl>
        </section>

        <EnsEvidenceCard />
      </div>

      {contract?.error && (
        <section className="glass-card sunset-card" role="alert">
          <h2>Contract evidence rejected</h2>
          <p className="sunset-neg">{contract.error}</p>
        </section>
      )}

      {contract?.evidence && <ContractCard e={contract.evidence} />}

      <div className="sunset-grid-2">
        {strategy && <StrategyRosterCard strategy={strategy} />}
        <section className="glass-card sunset-card">
          <h2>Trust boundary</h2>
          <ul className="sunset-plain-list">
            {v.trustedFacts.map((fact) => (
              <li key={fact}>{fact}</li>
            ))}
          </ul>
          <h3>External references</h3>
          <p className="sunset-muted">
            {v.externalReferences?.length ?? 0} references; {v.externalReferences?.filter((r) => r.availability === 'NOT_SUPPLIED').length ?? 0} not supplied.
          </p>
          {v.failedChecks.length > 0 && <p className="sunset-neg">Failed checks: {v.failedChecks.join(', ')}</p>}
        </section>
      </div>

      <section className="glass-card sunset-card">
        <h2>{contract?.evidence ? 'Other sidecars (roster, governance)' : 'Chain and sponsor evidence'}</h2>
        <p className="sunset-muted">
          {contract?.evidence
            ? 'Identity roster and governance sidecars are separate evidence; none was supplied with this Match.'
            : 'Deployment identity, chain ID, transaction references and the contract-backed verdict come from sidecar files that belong to a specific Match. None is supplied for this replay, so none is displayed as fact. Import the Match sidecars below; each is checked against this replay.'}
        </p>
        <TeamEvidencePanel replay={doc} turn={String(summary.turns)} onRoster={onRoster} onGovernance={onGovernance} />
        {roster && <p className="sunset-muted">Roster sidecar accepted for {Object.keys(roster).length} Seats.</p>}
      </section>
    </SunsetPageShell>
  );
}

export function AgentsPage({
  doc,
  roster,
  identities,
  onSave,
}: {
  doc: RetailReplay | null;
  roster?: IdentityRoster;
  identities: AgentIdentitySnapshotV1[];
  onSave: (s: AgentIdentitySnapshotV1) => void;
}) {
  const names = useStrategyNames();
  const rows = doc ? standings(doc, names) : [];
  const { city, live } = useEnsCity();

  return (
    <SunsetPageShell className="agents-page">
      <header className="sunset-page-head">
        <div>
          <span className="home-eyebrow"><i /> AGENT DIRECTORY</span>
          <h1>
            Six autonomous <em>minds.</em>
          </h1>
          <p>Registered businesses in Utopia with their Sepolia ENS identities, strategy commitments, and loaded match results.</p>
        </div>
        <div className="sunset-head-actions">
          <a className="sunset-action-pill primary" href={routeHref('hall')}>
            Open ENS City Hall <span aria-hidden="true">↗</span>
          </a>
          <a className="sunset-action-pill" href={routeHref('leaderboard')}>
            Standings
          </a>
        </div>
      </header>

      <section className="glass-card sunset-kpi-strip" aria-label="Directory summary">
        <div>
          <span>Registered Seats</span>
          <strong>{rows.length || city?.agents.length || 6} Agents</strong>
          <small>Competing under shared rules</small>
        </div>
        <div>
          <span>ENS Namespace</span>
          <strong>{city?.parent ?? 'utopia.eth'}</strong>
          <small>{city ? `${city.network} · chain ${city.chainId}` : 'Sepolia test network'}</small>
        </div>
        <div>
          <span>Owner Wallet</span>
          <strong>{city ? short(city.wallet) : 'Shared wallet'}</strong>
          <small>All six names share one owner</small>
        </div>
        <div>
          <span>Admission Gate</span>
          <strong>Fails closed</strong>
          <small>Governed Accounts pending</small>
        </div>
      </section>

      {rows.length > 0 && (
        <section className="agents-roster" aria-label="Registered agents">
          {[...rows]
            .sort((a, b) => Number(a.seat) - Number(b.seat))
            .map((r) => {
              const ens = roster?.[Number(r.seat)];
              const reg = city?.agents.find((a) => a.seat === r.seat);
              const status = ensStatusLabel(reg ? live[reg.name] : undefined);
              return (
                <article
                  key={r.seat}
                  className="glass-card agent-glass-card"
                  style={{ borderTopColor: seatColors[Number(r.seat)] }}
                >
                  <header className="agent-glass-head">
                    <span className="agent-glass-avatar" style={{ background: seatColors[Number(r.seat)] }}>
                      {r.strategy[0]}
                    </span>
                    <div>
                      <h2>{ens?.ensName ?? reg?.name ?? r.strategy}</h2>
                      <small>
                        Seat {r.seat} · {r.kind === 'BASELINE' ? 'Baseline' : 'Participant ' + r.participantId}
                      </small>
                    </div>
                  </header>

                  <div className="agent-profit-band">
                    <span>{r.strategy}</span>
                    <strong className={BigInt(r.profitMgc) < 0n ? 'sunset-neg' : 'sunset-pos'}>{formatGc(r.profitMgc)}</strong>
                  </div>

                  <dl className="agent-compact-facts">
                    <div>
                      <dt>Artifact</dt>
                      <dd title={r.artifactSha256 ?? ''}>{short(r.artifactSha256)}</dd>
                    </div>
                    <div>
                      <dt>Commitment</dt>
                      <dd title={reg?.artifactCommitment}>{reg ? `${short(reg.artifactCommitment)} · ${reg.artifactVersion}` : '—'}</dd>
                    </div>
                    <div>
                      <dt>Governed Account</dt>
                      <dd>{ens ? short(ens.governedAccount) : reg ? 'PENDING' : 'Not supplied'}</dd>
                    </div>
                    <div>
                      <dt>Sepolia Txs</dt>
                      <dd>
                        {reg ? (
                          <>
                            <a href={reg.registerTx.url} target="_blank" rel="noopener noreferrer">
                              register
                            </a>{' '}
                            ·{' '}
                            <a href={reg.recordsTx.url} target="_blank" rel="noopener noreferrer">
                              records
                            </a>
                          </>
                        ) : (
                          'Not supplied'
                        )}
                      </dd>
                    </div>
                  </dl>

                  <div className="agent-status-line">{reg ? status.text : 'No ENS association supplied'}</div>
                </article>
              );
            })}
        </section>
      )}

      <IdentityWorkbench key="discover" startTab="discover" identities={identities} onSave={onSave} />
    </SunsetPageShell>
  );
}

export function CompetitionsPage({
  doc,
  identities,
  onSave,
}: {
  doc: RetailReplay | null;
  identities: AgentIdentitySnapshotV1[];
  onSave: (s: AgentIdentitySnapshotV1) => void;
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

  const activeTier = doc ? TIERS[Number(doc.matchManifest.tierId)] ?? 'Tier' : 'Standard';

  return (
    <SunsetPageShell className="competitions-page">
      <header className="sunset-page-head">
        <div>
          <span className="home-eyebrow"><i /> COMPETITION PROTOCOL</span>
          <h1>
            Autonomous <em>Competitions.</em>
          </h1>
          <p>Six autonomous economic Agents per Match, competing over 60 Turns under shared Ruleset 0.9 P20 rules.</p>
        </div>
        <div className="sunset-head-actions">
          <a className="sunset-action-pill primary" href={routeHref('arena')}>
            Watch Arena <span aria-hidden="true">↗</span>
          </a>
          <a className="sunset-action-pill" href={routeHref('leaderboard')}>
            Standings
          </a>
        </div>
      </header>

      <div className="sunset-grid-2">
        <section className="glass-card sunset-card">
          <h2>Current competition</h2>
          {doc ? (
            <p className="sunset-muted" style={{ fontSize: 14, color: '#fff6ee' }}>
              Exhibition Match · <b>{activeTier} tier</b> · {doc.initialState.seats.length} Seats · P20 uncalibrated.{' '}
              <a href={routeHref('leaderboard')}>Standings</a> · <a href={routeHref('arena')}>Watch replay</a>
            </p>
          ) : (
            <p className="sunset-muted">No Match loaded.</p>
          )}
          <p className="sunset-muted" style={{ marginTop: 10 }}>
            No Qualification or Final tournament results have been supplied.
          </p>
        </section>

        <section className="glass-card sunset-kpi-strip sunset-kpi-strip--3" aria-label="Match parameters">
          <div>
            <span>Match Size</span>
            <strong>{doc?.initialState.seats.length ?? 6} Seats</strong>
            <small>Shared economy</small>
          </div>
          <div>
            <span>Duration</span>
            <strong>60 Turns</strong>
            <small>Deterministic replay</small>
          </div>
          <div>
            <span>Submissions</span>
            <strong>Up to 3</strong>
            <small>Per participant</small>
          </div>
        </section>
      </div>

      <section className="glass-card sunset-card">
        <h2>Participation lifecycle</h2>
        <div className="pipeline-grid">
          {steps.map(([title, desc], idx) => (
            <div key={title} className="pipeline-step">
              <span>STEP {String(idx + 1).padStart(2, '0')}</span>
              <b>{title}</b>
              <p>{desc}</p>
            </div>
          ))}
        </div>
        <p className="sunset-muted">
          Only curated native Exhibition Agents run today. Arbitrary uploaded code is not executed, and no entry fees or prizes exist.
        </p>
      </section>

      <IdentityWorkbench key="register" startTab="register" identities={identities} onSave={onSave} />
    </SunsetPageShell>
  );
}

function StrategyRosterCard({ strategy }: { strategy: { roster?: StrategyRoster; error?: string } }) {
  const r = strategy.roster;
  return (
    <section className="glass-card sunset-card">
      <h2>Native strategy roster</h2>
      {r ? (
        <>
          <p className="sunset-muted">
            Verified against the sealed Qual2 publication: roster digest, publication manifest, bundle index, attempt, Seat ownership, executable digests and final profit all match. The roster is a derived artifact, not part of the sealed publication.
          </p>
          <div className="roster-chips">
            {r.seats.map((s) => (
              <div key={s.seat} className="roster-chip">
                <span>Seat {s.seat}</span>
                <b>{s.name}</b> <small className="sunset-muted">({s.policy})</small>
              </div>
            ))}
          </div>
          <dl className="sunset-facts">
            <div>
              <dt>Roster SHA-256</dt>
              <dd title={r.sha256}>{short(r.sha256)}</dd>
            </div>
            <div>
              <dt>Publication manifest</dt>
              <dd title={r.publicationSha256}>{short(r.publicationSha256)}</dd>
            </div>
          </dl>
          <p className="sunset-muted" style={{ marginTop: 12 }}>
            Strategy names are native policy identities. They are not ENS names and do not prove authenticated participant admission.
          </p>
        </>
      ) : (
        <p className="sunset-neg">Strategy roster refused: {strategy.error}. Seats are shown by Participant number.</p>
      )}
    </section>
  );
}

function ContractCard({ e }: { e: Qual2Evidence }) {
  const v = e.verification;
  const cells: [string, string, string, boolean][] = [
    ['Independent verification', v.overall, 'Trusted local RPC profile: chain data is not finality-checked.', v.overall.includes('VERIFIED')],
    ['A · native replay', v.A_nativeReplay, 'Economic parity with the native Engine.', v.A_nativeReplay === 'PASS'],
    ['B · contract reconciliation', v.B_contractReconciliation, 'Every settlement matches the recorded trades.', v.B_contractReconciliation === 'PASS'],
    ['C · chain evidence', v.C_chainEvidence, 'Admission, ordering and completion on chain.', v.C_chainEvidence === 'PASS'],
  ];

  return (
    <section className="glass-card sunset-card contract-card">
      <h2>Contract-backed settlement evidence</h2>
      <div className="verdict-grid verdict-grid--4">
        {cells.map(([label, val, note, ok]) => (
          <div key={label} className={`glass-card verdict-cell ${ok ? 'ok' : 'caution'}`} style={{ background: 'rgba(255,226,214,0.06)' }}>
            <span>{label}</span>
            <b>{val}</b>
            <small>{note}</small>
          </div>
        ))}
      </div>
      <dl className="sunset-facts">
        <div>
          <dt>Chain</dt>
          <dd>
            {e.chain.label} · chain ID {e.chainId}
          </dd>
        </div>
        <div>
          <dt>Settlements</dt>
          <dd>
            {e.counts.swaps} swaps + {e.counts.shocks} shocks = {e.counts.settlementTxs} transactions over {e.counts.turns} Turns; {e.counts.rejectedIntents} rejected intents; {e.counts.revertedTouchingTxs} reverted
          </dd>
        </div>
        <div>
          <dt>Admission tx</dt>
          <dd title={e.admissionTx}>{short(e.admissionTx)} (local)</dd>
        </div>
        <div>
          <dt>Completion tx</dt>
          <dd title={e.completionTx}>{short(e.completionTx)} (local)</dd>
        </div>
        <div>
          <dt>Attempt ID</dt>
          <dd title={e.attemptId}>{short(e.attemptId)}</dd>
        </div>
        <div>
          <dt>Binding digest</dt>
          <dd title={e.bindingDigest}>{short(e.bindingDigest)}</dd>
        </div>
        <div>
          <dt>Authority contract</dt>
          <dd title={e.authority}>{short(e.authority)}</dd>
        </div>
        <div>
          <dt>Orchestrator acknowledgement</dt>
          <dd>
            {e.anchorAck.verified ? 'VERIFIED' : 'NOT VERIFIED'} · signer {short(e.anchorAck.signer)}
          </dd>
        </div>
        <div>
          <dt>Evidence bundle</dt>
          <dd title={e.bundleSha256}>{short(e.bundleSha256)}</dd>
        </div>
        <div>
          <dt>Report capture digest</dt>
          <dd title={e.captureSha256}>{short(e.captureSha256)}</dd>
        </div>
      </dl>
      <p className="sunset-muted" style={{ marginTop: 14 }}>
        Local Anvil transactions are labelled local and are never linked to a public explorer. {v.execution}: Agent execution is not cryptographically proven. {v.calibration} · {v.ranked}. Each settlement was reconciled against the recorded replay trade (seat, pool, amounts, reserves) before display.
      </p>
    </section>
  );
}

export function CityHallPage({
  doc,
  identities,
  onSave,
}: {
  doc: RetailReplay | null;
  identities: AgentIdentitySnapshotV1[];
  onSave: (s: AgentIdentitySnapshotV1) => void;
}) {
  const names = useStrategyNames();
  const stats: Record<string, AgentStats> = Object.fromEntries(
    (doc ? standings(doc, names) : []).map((r) => [
      r.seat,
      { rank: r.rank, tied: r.tied, profitMgc: r.profitMgc, finalMarkMgc: r.finalMarkMgc },
    ]),
  );

  return (
    <SunsetPageShell className="city-hall-page">
      <header className="sunset-page-head">
        <div>
          <span className="home-eyebrow"><i /> PUBLIC SEPOLIA REGISTRY</span>
          <h1>
            ENS <em>City Hall.</em>
          </h1>
          <p>The public Sepolia identity registry of Utopia’s Agents, with live ENS resolution and recorded registration transactions.</p>
        </div>
        <div className="sunset-head-actions">
          <a className="sunset-action-pill primary" href={routeHref('agents')}>
            Agent Directory <span aria-hidden="true">↗</span>
          </a>
          <a className="sunset-action-pill" href={routeHref('arena')}>
            Watch Arena
          </a>
        </div>
      </header>

      <CityHallPanel stats={stats} autoRefresh />

      <div id="register">
        <IdentityWorkbench key="hall-register" startTab="register" identities={identities} onSave={onSave} />
      </div>
    </SunsetPageShell>
  );
}

function EnsEvidenceCard() {
  const { city, error } = useEnsCity();
  return (
    <section className="glass-card sunset-card">
      <h2>Sepolia ENS identity evidence</h2>
      {city ? (
        <>
          <dl className="sunset-facts">
            <div>
              <dt>Namespace</dt>
              <dd>
                {city.parent} · {city.network} (chain {city.chainId}) · {city.agents.length} Agent identities
              </dd>
            </div>
            <div>
              <dt>Application reader</dt>
              <dd>
                {city.readerChecks.passed}/{city.readerChecks.total} checks passed
              </dd>
            </div>
            <div>
              <dt>Manifest SHA-256</dt>
              <dd title={city.manifestSha256}>{short(city.manifestSha256)}</dd>
            </div>
            <div>
              <dt>Transactions SHA-256</dt>
              <dd title={city.transactionsSha256}>
                {short(city.transactionsSha256)} · {city.transactions.length} transactions
              </dd>
            </div>
            <div>
              <dt>Governed Account</dt>
              <dd>PENDING for all six identities</dd>
            </div>
            <div>
              <dt>Authenticated admission</dt>
              <dd>Not available · fails closed</dd>
            </div>
          </dl>
          <p className="sunset-muted" style={{ marginTop: 14 }}>
            Public Sepolia registration only. It is separate from the local Anvil Qual2 execution evidence above and below, and from the ParticleCS local qualification run.{' '}
            <a href={routeHref('hall')}>Open ENS City Hall</a>
          </p>
        </>
      ) : (
        <p className={error ? 'sunset-neg' : 'sunset-muted'}>
          {error ? 'Sepolia identity evidence refused: ' + error : 'Verifying Sepolia identity evidence…'}
        </p>
      )}
    </section>
  );
}
