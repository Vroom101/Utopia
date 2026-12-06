import { formatGc } from '../replay/presentation.ts';
import { getPositionIndex } from '../replay/position-index.ts';
import type { PositionIndex } from '../replay/position-index.ts';
import type { RetailPosition } from '../replay/retail-position.ts';
import type { RetailReplay } from '../replay/retail.ts';
import type { AgentIdentitySnapshotV1 } from '../identity/types.ts';
import { governanceFixture } from '../identity/governance-fixture.ts';
import type { GovernanceEvidenceV1 } from '../identity/governance.ts';
import ruleset from '../../../../fixtures/golden/retail/ruleset-0.9.p20.json' with { type: 'json' };
import { Panel } from './RetailPanels.tsx';
import type { IdentityRoster } from './TeamEvidencePanel.tsx';

const getOwnerArtifact = (doc: RetailReplay, seat: string): string | undefined => {
  const owner = doc.seatOwnership[Number(seat)] as { artifactSha256?: string } | undefined;
  const manifest = doc.matchManifest.seats[Number(seat)] as { artifactSha256?: string } | undefined;
  return owner?.artifactSha256 ?? manifest?.artifactSha256;
};

import { useStrategyNames } from './StrategyNames.tsx';
export function AgentProfiles({ doc, position, index, seat, identities, rosterIdentity }: {
  doc: RetailReplay; position: RetailPosition; index?: PositionIndex; seat: string; identities: AgentIdentitySnapshotV1[];
  rosterIdentity?: IdentityRoster[number];
}) {
  const posIndex = index ?? getPositionIndex(position);
  const owner = doc.seatOwnership[Number(seat)] as { participantId?: string; baselineId?: string; kind?: string } | undefined;
  const agent = position.seats[Number(seat)]!;
  const artifact = getOwnerArtifact(doc, seat);
  const identity = owner?.kind === '0' ? identities.find((entry) =>
    entry.participantId === owner.participantId && entry.submittedArtifactCommitment.toLowerCase() === artifact?.toLowerCase()) : undefined;
  const mark = position.finalMarks?.find((entry) => entry.seat === seat);
  const receipts = posIndex.receiptsBySeat.get(seat) ?? 0n;
  const expenses = posIndex.expensesBySeat.get(seat) ?? 0n;
  const swapCount = posIndex.swapsBySeat.get(seat) ?? 0;
  const salvage = Object.entries(agent.inventory).reduce((sum, [resource, quantity]) =>
    sum + BigInt(quantity) * BigInt(ruleset.salvageMgc[resource as keyof typeof ruleset.salvageMgc]), 0n);
  const markedCapital = mark?.finalMarkMgc ?? String(BigInt(agent.cashMgc) + salvage);
  const strategy = useStrategyNames().get(seat);
  const ownerLabel = strategy ?? (owner?.kind === '1' ? `Baseline · ${owner.baselineId ?? 'reference'}` : `Participant ${owner?.participantId ?? 'unknown'}`);
  const resources = Object.entries(agent.inventory);
  const storeCount = agent.outlets.filter((row) => row.outlet.channel === 'STORE').length;
  const hasOnline = agent.outlets.some((row) => row.outlet.channel === 'ONLINE');

  return <Panel title="Agent profile" subtitle={rosterIdentity?.ensName ?? identity?.agentName ?? ownerLabel}>
    <div className="identity-profile">
      <div className="identity-pill">{ownerLabel} · Seat {seat}{strategy && ` · Participant ${owner?.participantId}`}</div>
      {rosterIdentity ? <>
        <div className="identity-pill">Supplied Utopia roster · Seat {seat}</div>
        <dl className="profile-facts">
          <div><dt>ENS name</dt><dd>{rosterIdentity.ensName}</dd></div>
          <div><dt>Agent ID</dt><dd>{rosterIdentity.agentId}</dd></div>
          <div><dt>Governed Account</dt><dd>{rosterIdentity.governedAccount} · chain {rosterIdentity.accountChainId}</dd></div>
          <div><dt>Frozen snapshot</dt><dd>{rosterIdentity.snapshotSha256}</dd></div>
        </dl>
      </> : identity ? <><div className="identity-pill">Local identity preview · not roster-admitted</div>
        <p className="profile-name">{identity.agentName}</p>
        <dl className="profile-facts">
          <div><dt>Governed Account</dt><dd>{identity.governedAccount}</dd></div>
          <div><dt>Identity snapshot</dt><dd>{identity.snapshotSha256.slice(0, 16)}…</dd></div>
          <div><dt>ENS record block</dt><dd>{identity.ens.network} · {identity.ens.blockNumber}</dd></div>
          <div><dt>Submitted artifact version</dt><dd>{identity.submittedArtifactVersion}</dd></div>
          <div><dt>Record to submission</dt><dd>{identity.recordComparison.artifactCommitmentMatches === null ? 'No matching ENS commitment' : identity.recordComparison.artifactCommitmentMatches ? 'Matches' : 'Mismatch'}</dd></div>
        </dl>
      </> : <p className="identity-muted" style={{ marginTop: '6px' }}>No matching ENS snapshot. Showing replay data.</p>}

      <div className="compact-grid">
        <div className="compact-cell"><span>Cash</span><b>{formatGc(agent.cashMgc)}</b></div>
        <div className="compact-cell"><span>Marked capital</span><b>{formatGc(markedCapital)}</b></div>
        <div className="compact-cell"><span>Stores / Online</span><b>{storeCount} / {hasOnline ? 'Open' : '—'}</b></div>
        <div className="compact-cell"><span>Pool swaps / Tools</span><b>{swapCount} / {agent.attemptsUsed}</b></div>
      </div>

      <dl className="profile-facts">
        <div><dt>Inventory</dt><dd>{resources.map(([key, value]) => `${key} ${value}`).join(' · ')}</dd></div>
        <div><dt>Facilities</dt><dd>{Object.entries(agent.activeFacilities).map(([role, count]) => `${role} ${count}`).join(' · ')}</dd></div>
        <div><dt>Revenue / Expenses</dt><dd>{formatGc(String(receipts))} / {formatGc(String(expenses))}</dd></div>
        <div><dt>Governance</dt><dd>Not connected · fixture</dd></div>
        {mark && <div><dt>Final marked profit</dt><dd>{formatGc(mark.profitMgc)}</dd></div>}
      </dl>
    </div>
  </Panel>;
}

function displayPrice(reserveMgc: string, reserveQty: string): string {
  if (BigInt(reserveQty) === 0n) return 'Unavailable';
  return formatGc(String(BigInt(reserveMgc) / BigInt(reserveQty))) + ' / unit';
}

export function MarketDashboard({ doc, position, index }: { doc: RetailReplay; position: RetailPosition; index?: PositionIndex }) {
  const posIndex = index ?? getPositionIndex(position);
  const pools = ['RAW', 'PART'] as const;
  const supply = pools.map((pool) => {
    const initial = doc.initialState.pools[pool]!;
    const current = position.pools[pool]!;
    const deltaCash = BigInt(current.reserveMgc) - BigInt(initial.reserveMgc);
    const deltaQty = BigInt(current.reserveQty) - BigInt(initial.reserveQty);
    return { pool, initial, current, deltaCash, deltaQty };
  });
  return <Panel title="Market desk" className="market-dashboard" subtitle="Recorded pool reserves and facility counts">
    <div className="market-cards">{supply.map(({ pool, initial, current, deltaCash, deltaQty }) => <article key={pool}>
      <div><b>{pool}</b><span>Ratio</span></div>
      <strong>{displayPrice(current.reserveMgc, current.reserveQty)}</strong>
      <small>{current.reserveQty}u · {formatGc(current.reserveMgc)}</small>
      <small>Δ {deltaQty > 0n ? '+' : ''}{deltaQty.toString()}u · {formatGc(String(deltaCash))}</small>
      <small>Init {initial.reserveQty}u</small>
    </article>)}</div>
    <section className="facility-district" aria-label="Production facilities">
      <div className="district-heading"><h3>Industrial district</h3><span>Asset counts per seat (not plotted on map)</span></div>
      <div className="district-grid">{position.seats.map((agent) => <article key={agent.seatId}>
        <b>Seat {agent.seatId}</b>
        <span>Prod · {agent.activeFacilities.Producer}/{agent.pendingFacilities.Producer}</span>
        <span>Mfg · {agent.activeFacilities.Manufacturer}/{agent.pendingFacilities.Manufacturer}</span>
        <span>Trad · {agent.activeFacilities.Trader}/{agent.pendingFacilities.Trader}</span>
      </article>)}</div>
    </section>
    <div className="market-activity"><span>{posIndex.swapCount} pool trades</span><span>{posIndex.shockCount} supply shocks</span></div>
    <ol className="market-events">{posIndex.marketEvents.slice(-12).reverse().map((event) => <li key={event.sequence}>
      <b>T{event.turn} · #{event.sequence} · {event.type === 'SHOCK_APPLIED' ? 'Supply shock' : `${event.payload.pool} ${event.payload.direction}`}</b>
      <span>{event.type === 'SHOCK_APPLIED'
        ? `${event.payload.direction} · ${event.payload.realizedQty} RAW units`
        : `${event.payload.amountIn} in · ${event.payload.amountOut} out`}</span>
    </li>)}</ol>
    <p className="identity-muted">Reserve cash-to-quantity ratio only; no external quote or chain tx hashes.</p>
  </Panel>;
}

export function FairnessRules({ doc }: { doc: RetailReplay }) {
  const starting = doc.initialState.seats.map((seat) => seat.cashMgc);
  const equalStart = starting.every((cash) => cash === starting[0]);
  return <Panel title="Competition rules" subtitle="Ruleset and match evidence · unchanged by this interface">
    <div className="identity-profile"><div className="fairness-status"><b>UNCALIBRATED</b><b>RANKED_NOT_AUTHORIZED</b></div>
      <dl className="profile-facts"><div><dt>Starting cash</dt><dd>{equalStart ? formatGc(starting[0]!) + ' / Seat' : 'Recorded per Seat'}</dd></div>
        <div><dt>Duration</dt><dd>{ruleset.match.turns} Turns · {doc.initialState.seats.length} Seats</dd></div>
        <div><dt>Turn order</dt><dd>Base Seat {doc.matchManifest.priorityBaseSeat}; rotates</dd></div>
        <div><dt>Scoring</dt><dd>Cash + salvage; marked profit</dd></div>
        <div><dt>Scenario</dt><dd>Seed {doc.matchManifest.scenarioSeed}</dd></div>
        <div><dt>Calibration</dt><dd>{doc.verification.ruleset}</dd></div>
      </dl>
      <h3>Tool-attempt budgets by Tier</h3><div className="tier-budget">{Object.entries(ruleset.attemptBudgets).map(([tier, budget]) => <div key={tier}><b>{tier}</b><span>{String(budget)} attempts</span></div>)}</div>
      <p className="identity-muted">Trace replay is deterministic while the economy remains uncalibrated; ranked competition is unauthorized.</p>
    </div>
  </Panel>;
}

export function GovernancePresentation({ evidence = governanceFixture }: { evidence?: GovernanceEvidenceV1 }) {
  const fixtureOnly = evidence.evidenceClass === 'ILLUSTRATIVE_FIXTURE';
  return <Panel title="Governance" subtitle={fixtureOnly ? 'Fixture only · Person B has not supplied governance evidence' : 'Governance references supplied for review'}>
    <div className="identity-profile"><div className="fixture-watermark">{fixtureOnly ? 'ILLUSTRATIVE FIXTURE' : 'SUPPLIED GOVERNANCE REFERENCES'}</div>
      <p className="identity-muted" style={{ marginTop: '6px' }}>{fixtureOnly
        ? 'Illustrative layout only; does not describe a real account, transaction, treasury or reviewer.'
        : 'Governance data must be paired with verifiable source references.'}</p>
      <h3>Governed Account</h3><p>{evidence.governedAccount ?? 'No governance account address supplied.'} · {evidence.accountStatus}</p>
      <h3>Market operations</h3><ul>{evidence.marketOperations.map((row, index) => <li key={`${row.operation}-${index}`}>
        {row.operation} · {row.status}{row.transactionReference ? ` · ${row.transactionReference}` : ''}{row.evidenceReference ? ` · evidence ${row.evidenceReference}` : ''}</li>)}</ul>
      <h3>Treasury releases &amp; timelock</h3><ul>{evidence.treasuryReleases.map((row, index) => <li key={`${row.status}-${index}`}>
        {row.status}{row.amount && row.asset ? ` · ${row.amount} ${row.asset}` : ''} · timelock {row.timelockStatus}{row.transactionReference ? ` · ${row.transactionReference}` : ''}</li>)}</ul>
      <h3>Reviewer actions</h3><ul>{evidence.reviewerActions.map((row, index) => <li key={`${row.action}-${index}`}>
        {row.action}{row.reviewer ? ` · ${row.reviewer}` : ''}{row.transactionReference ? ` · ${row.transactionReference}` : ''}</li>)}</ul>
    </div>
  </Panel>;
}
