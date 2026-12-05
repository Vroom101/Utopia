import { formatGc } from '../replay/presentation.ts';
import type { RetailPosition } from '../replay/retail-position.ts';
import type { RetailReplay } from '../replay/retail.ts';
import type { AgentIdentitySnapshotV1 } from '../identity/types.ts';
import { governanceFixture } from '../identity/governance-fixture.ts';
import type { GovernanceEvidenceV1 } from '../identity/governance.ts';
import ruleset from '../../../../fixtures/golden/retail/ruleset-0.9.p20.json' with { type: 'json' };
import { Panel } from './RetailPanels.tsx';

const getOwnerArtifact = (doc: RetailReplay, seat: string): string | undefined => {
  const owner = doc.seatOwnership[Number(seat)] as { artifactSha256?: string } | undefined;
  const manifest = doc.matchManifest.seats[Number(seat)] as { artifactSha256?: string } | undefined;
  return owner?.artifactSha256 ?? manifest?.artifactSha256;
};

export function AgentProfiles({ doc, position, seat, identities }: {
  doc: RetailReplay; position: RetailPosition; seat: string; identities: AgentIdentitySnapshotV1[];
}) {
  const owner = doc.seatOwnership[Number(seat)] as { participantId?: string; baselineId?: string; kind?: string } | undefined;
  const agent = position.seats[Number(seat)]!;
  const artifact = getOwnerArtifact(doc, seat);
  const identity = owner?.kind === '0' ? identities.find((entry) =>
    entry.participantId === owner.participantId && entry.submittedArtifactCommitment.toLowerCase() === artifact?.toLowerCase()) : undefined;
  const mark = position.finalMarks?.find((entry) => entry.seat === seat);
  const transfers = position.events.filter((event) => event.type === 'LEDGER_TRANSFER');
  const receipts = transfers.filter((event) => event.payload.to.kind === 'AGENT' && event.payload.to.seat === seat)
    .reduce((sum, event) => sum + BigInt(event.payload.amountMgc), 0n);
  const expenses = transfers.filter((event) => event.payload.from.kind === 'AGENT' && event.payload.from.seat === seat)
    .reduce((sum, event) => sum + BigInt(event.payload.amountMgc), 0n);
  const swaps = position.events.filter((event) => event.type === 'SWAP_EXECUTED' && event.payload.seat === seat);
  const salvage = Object.entries(agent.inventory).reduce((sum, [resource, quantity]) =>
    sum + BigInt(quantity) * BigInt(ruleset.salvageMgc[resource as keyof typeof ruleset.salvageMgc]), 0n);
  const markedCapital = mark?.finalMarkMgc ?? String(BigInt(agent.cashMgc) + salvage);
  const ownerLabel = owner?.kind === '1' ? `Baseline · ${owner.baselineId ?? 'reference'}` : `Participant ${owner?.participantId ?? 'unknown'}`;
  const resources = Object.entries(agent.inventory);
  return <Panel title="Agent profile" subtitle={identity?.agentName ?? ownerLabel}>
    <div className="identity-profile">
      <div className="identity-pill">{ownerLabel} · Seat {seat}</div>
      {identity ? <><div className="identity-pill">Local identity preview · not roster-admitted</div><p className="profile-name">{identity.agentName}</p>
        <dl className="profile-facts"><div><dt>Governed Account</dt><dd>{identity.governedAccount}</dd></div>
          <div><dt>Identity snapshot</dt><dd>{identity.snapshotSha256.slice(0, 16)}…</dd></div>
          <div><dt>ENS record block</dt><dd>{identity.ens.network} · {identity.ens.blockNumber}</dd></div>
          <div><dt>Submitted artifact version</dt><dd>{identity.submittedArtifactVersion}</dd></div>
          <div><dt>Record to submission</dt><dd>{identity.recordComparison.artifactCommitmentMatches === null ? 'No matching ENS commitment record' : identity.recordComparison.artifactCommitmentMatches ? 'Matches' : 'Mismatch'}</dd></div></dl>
      </> : <p className="identity-muted">No identity snapshot matches this replay’s artifact commitment. Profile remains based on recorded match data.</p>}
      <dl className="profile-facts"><div><dt>Current cash</dt><dd>{formatGc(agent.cashMgc)}</dd></div>
        <div><dt>Current marked capital</dt><dd>{formatGc(markedCapital)}</dd></div>
        <div><dt>Inventory</dt><dd>{resources.map(([key, value]) => `${key} ${value}`).join(' · ')}</dd></div>
        <div><dt>Facilities</dt><dd>{Object.entries(agent.activeFacilities).map(([role, count]) => `${role} ${count}`).join(' · ')}</dd></div>
        <div><dt>Physical stores / online</dt><dd>{agent.outlets.filter((row) => row.outlet.channel === 'STORE').length} / {agent.outlets.some((row) => row.outlet.channel === 'ONLINE') ? 'open' : 'none'}</dd></div>
        <div><dt>Recorded market operations</dt><dd>{swaps.length} pool swaps</dd></div>
        <div><dt>Recorded revenue / expenses</dt><dd>{formatGc(String(receipts))} / {formatGc(String(expenses))}</dd></div>
        <div><dt>Tool attempts</dt><dd>{agent.attemptsUsed}</dd></div>
        <div><dt>Governance evidence</dt><dd>Not connected · fixture panel below</dd></div>
        {mark && <div><dt>Final marked profit</dt><dd>{formatGc(mark.profitMgc)}</dd></div>}
      </dl>
    </div>
  </Panel>;
}

function displayPrice(reserveMgc: string, reserveQty: string): string {
  if (BigInt(reserveQty) === 0n) return 'Unavailable';
  return formatGc(String(BigInt(reserveMgc) / BigInt(reserveQty))) + ' per unit (reserve ratio)';
}

export function MarketDashboard({ doc, position }: { doc: RetailReplay; position: RetailPosition }) {
  const pools = ['RAW', 'PART'] as const;
  const swaps = position.events.filter((event) => event.type === 'SWAP_EXECUTED');
  const shocks = position.events.filter((event) => event.type === 'SHOCK_APPLIED');
  const supply = pools.map((pool) => {
    const initial = doc.initialState.pools[pool]!;
    const current = position.pools[pool]!;
    const deltaCash = BigInt(current.reserveMgc) - BigInt(initial.reserveMgc);
    const deltaQty = BigInt(current.reserveQty) - BigInt(initial.reserveQty);
    return { pool, initial, current, deltaCash, deltaQty };
  });
  return <Panel title="Market desk" className="market-dashboard" subtitle="Recorded pool reserves and activity at this replay position">
    <div className="market-cards">{supply.map(({ pool, initial, current, deltaCash, deltaQty }) => <article key={pool}>
      <div><b>{pool}</b><span>Recorded reserve-ratio price</span></div>
      <strong>{displayPrice(current.reserveMgc, current.reserveQty)}</strong>
      <small>Reserves · {current.reserveQty} units · {formatGc(current.reserveMgc)}</small>
      <small>Change since genesis · {deltaQty > 0n ? '+' : ''}{deltaQty.toString()} units · {formatGc(String(deltaCash))}</small>
      <small>Genesis · {initial.reserveQty} units · {formatGc(initial.reserveMgc)}</small>
    </article>)}</div>
    <section className="facility-district" aria-label="Production facilities">
      <div className="district-heading"><h3>Industrial district</h3><span>Recorded asset counts · facility locations are not encoded in this replay</span></div>
      <div className="district-grid">{position.seats.map((agent) => <article key={agent.seatId}>
        <b>Seat {agent.seatId}</b><span>Producer · {agent.activeFacilities.Producer} active / {agent.pendingFacilities.Producer} pending</span>
        <span>Manufacturer · {agent.activeFacilities.Manufacturer} active / {agent.pendingFacilities.Manufacturer} pending</span>
        <span>Trader · {agent.activeFacilities.Trader} active / {agent.pendingFacilities.Trader} pending</span>
      </article>)}</div>
    </section>
    <div className="market-activity"><span>{swaps.length} recorded pool trades</span><span>{shocks.length} recorded supply shocks</span></div>
    <ol className="market-events">{position.events.filter((event) => ['SWAP_EXECUTED', 'SHOCK_APPLIED'].includes(event.type)).slice(-12).reverse().map((event) => <li key={event.sequence}>
      <b>T{event.turn} · #{event.sequence} · {event.type === 'SHOCK_APPLIED' ? 'Supply shock' : `${event.payload.pool} ${event.payload.direction}`}</b>
      <span>{event.type === 'SHOCK_APPLIED'
        ? `${event.payload.direction} · ${event.payload.realizedQty} RAW units`
        : `${event.payload.amountIn} in · ${event.payload.amountOut} out`}</span>
    </li>)}</ol>
    <p className="identity-muted">No transaction references are present in this native replay. Prices show the recorded reserve cash-to-quantity ratio, not an external quote.</p>
  </Panel>;
}

export function FairnessRules({ doc }: { doc: RetailReplay }) {
  const starting = doc.initialState.seats.map((seat) => seat.cashMgc);
  const equalStart = starting.every((cash) => cash === starting[0]);
  return <Panel title="Competition rules" subtitle="Ruleset and match evidence · unchanged by this interface">
    <div className="identity-profile"><div className="fairness-status"><b>UNCALIBRATED</b><b>RANKED_NOT_AUTHORIZED</b></div>
      <dl className="profile-facts"><div><dt>Starting cash</dt><dd>{equalStart ? formatGc(starting[0]!) + ' for each Seat' : 'Recorded separately by Seat'}</dd></div>
        <div><dt>Duration</dt><dd>{ruleset.match.turns} Turns · {doc.initialState.seats.length} Seats</dd></div>
        <div><dt>Turn order</dt><dd>Base Seat {doc.matchManifest.priorityBaseSeat}; rotates by Turn</dd></div>
        <div><dt>Scoring</dt><dd>Final cash plus inventory salvage; rank by marked profit</dd></div>
        <div><dt>Scenario</dt><dd>Scenario seed {doc.matchManifest.scenarioSeed}</dd></div>
        <div><dt>Calibration</dt><dd>{doc.verification.ruleset}</dd></div>
      </dl>
      <h3>Tool-attempt budgets by Tier</h3><div className="tier-budget">{Object.entries(ruleset.attemptBudgets).map(([tier, budget]) => <div key={tier}><b>{tier}</b><span>{String(budget)} attempts</span></div>)}</div>
      <p className="identity-muted">A trace can be replayed consistently while the economy remains uncalibrated. This match does not authorize ranked results.</p>
    </div>
  </Panel>;
}

export function GovernancePresentation({ evidence = governanceFixture }: { evidence?: GovernanceEvidenceV1 }) {
  const fixtureOnly = evidence.evidenceClass === 'ILLUSTRATIVE_FIXTURE';
  return <Panel title="Governance" subtitle={fixtureOnly ? 'Fixture only · Person B has not supplied governance evidence' : 'Governance references supplied for review'}>
    <div className="identity-profile"><div className="fixture-watermark">{evidence.evidenceClass} · {fixtureOnly ? 'NOT EVIDENCE' : 'SOURCE REFERENCES REQUIRED'}</div>
      <p className="identity-muted">{fixtureOnly
        ? 'The entries below only demonstrate the planned presentation. They do not describe a real account, transaction, treasury or reviewer.'
        : 'Governance data must be paired with verifiable source references before it can be presented as contract-backed evidence.'}</p>
      <h3>Governed Account</h3><p>{evidence.governedAccount ?? 'No governance account address supplied.'} · {evidence.accountStatus}</p>
      <h3>Authorized and rejected market operations</h3><ul>{evidence.marketOperations.map((row, index) => <li key={`${row.operation}-${index}`}>
        {row.operation} · {row.status}{row.transactionReference ? ` · ${row.transactionReference}` : ''}{row.evidenceReference ? ` · evidence ${row.evidenceReference}` : ''}</li>)}</ul>
      <h3>Pending treasury releases and timelock</h3><ul>{evidence.treasuryReleases.map((row, index) => <li key={`${row.status}-${index}`}>
        {row.status}{row.amount && row.asset ? ` · ${row.amount} ${row.asset}` : ''} · timelock {row.timelockStatus}{row.transactionReference ? ` · ${row.transactionReference}` : ''}</li>)}</ul>
      <h3>Reviewer actions</h3><ul>{evidence.reviewerActions.map((row, index) => <li key={`${row.action}-${index}`}>
        {row.action}{row.reviewer ? ` · ${row.reviewer}` : ''}{row.transactionReference ? ` · ${row.transactionReference}` : ''}</li>)}</ul>
    </div>
  </Panel>;
}
