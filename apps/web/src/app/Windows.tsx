import { useState } from 'react';
import { formatGc } from '../replay/presentation.ts';
import type { PositionIndex } from '../replay/position-index.ts';
import type { RetailPosition } from '../replay/retail-position.ts';
import type { RetailReplay } from '../replay/retail.ts';
import type { GovernanceEvidenceV1 } from '../identity/governance.ts';
import type { AgentIdentitySnapshotV1 } from '../identity/types.ts';
import { authorizationPath } from './model/governance-path.ts';
import { poolHistory, shockRows, tradeRows } from './model/market.ts';
import { chainRef } from './model/explorer.ts';
import type { TxInfo } from './model/qual2.ts';
import type { PoolName } from './model/market.ts';
import { describeEvent } from './model/ticker.ts';
import { standings } from './model/match-summary.ts';
import { seatTitle, useStrategyNames } from './StrategyNames.tsx';
import { AgentIdentityFacts, useEnsCity } from './EnsCity.tsx';
import { seatColors } from './town/layout.ts';
import type { IdentityRoster } from './TeamEvidencePanel.tsx';
import type { BuildingInfo } from './model/building.ts';

const short = (v: string | null | undefined) => v ? v.slice(0, 10) + '…' + v.slice(-6) : '—';
const ratio = (mgc: string | null, qty: string) => mgc === null || BigInt(qty) === 0n ? null : Number(BigInt(mgc)) / Number(BigInt(qty)) / 1000;

function Spark({ values, shocks }: { values: (number | null)[]; shocks: boolean[] }) {
  const pts = values.map((v, i) => ({ v, i })).filter((p): p is { v: number; i: number } => p.v !== null);
  if (pts.length < 2) return <p className="muted">Not enough recorded trades yet.</p>;
  const min = Math.min(...pts.map((p) => p.v)); const max = Math.max(...pts.map((p) => p.v));
  const x = (i: number) => 4 + (i / (values.length - 1)) * 232;
  const y = (v: number) => 44 - ((v - min) / (max - min || 1)) * 40;
  return <svg className="spark" viewBox="0 0 240 48" role="img" aria-label={`Price history, ${pts.length} points`}>
    <polyline fill="none" strokeWidth="1.6" points={pts.map((p) => `${x(p.i)},${y(p.v)}`).join(' ')} />
    {pts.filter((p) => shocks[p.i]).map((p) => <circle key={p.i} cx={x(p.i)} cy={y(p.v)} r="3.2" className="shock-dot" />)}
  </svg>;
}

/** In-game Uniswap market window: reserves, price history and every recorded trade; click a trade to jump to it. */
export function MarketWindow({ doc, position, index, seatLabel, seek, tx }: {
  tx?: Map<string, TxInfo>;
  doc: RetailReplay; position: RetailPosition; index: PositionIndex;
  seatLabel: (seat: string) => string; seek: (turn: string, sequence: string) => void;
}) {
  const [pool, setPool] = useState<PoolName>('RAW');
  const current = position.pools[pool]!;
  const initial = doc.initialState.pools[pool]!;
  const history = poolHistory(position.events, pool);
  const trades = tradeRows(position.events, tx).filter((t) => t.pool === pool).reverse();
  const price = ratio(current.reserveMgc, current.reserveQty);
  const start = ratio(initial.reserveMgc, initial.reserveQty);
  return <section className="window market-window" aria-label="Uniswap resource market">
    <header className="window-title"><h2>Resource market</h2><span className="chip">Uniswap v4 · constant product</span></header>
    <div className="tabs" role="tablist">{(['RAW', 'PART'] as const).map((name) => <button key={name} role="tab" type="button"
      aria-selected={pool === name} onClick={() => setPool(name)}>{name} market</button>)}</div>
    <div className="stat-row">
      <div><span>Price</span><b>{price === null ? '—' : price.toFixed(3) + ' GC'}</b><small>{start === null ? '' : `start ${start.toFixed(3)}`}</small></div>
      <div><span>{pool} reserve</span><b>{current.reserveQty}</b><small>start {initial.reserveQty}</small></div>
      <div><span>GC reserve</span><b>{formatGc(current.reserveMgc)}</b><small>start {formatGc(initial.reserveMgc)}</small></div>
    </div>
    <h3>Price history</h3>
    <Spark values={history.map((p) => ratio(p.reserveMgc, p.reserveQty))} shocks={history.map((p) => p.kind === 'shock')} />
    {pool === 'RAW' && <p className="muted">{index.shockCount} recorded supply shock{index.shockCount === 1 ? '' : 's'} (dots) change the RAW reserve; GC reserve is unchanged.</p>}
    {pool === 'RAW' && tx && <ol className="trade-list shock-list">{shockRows(position.events, tx).map((s) => <li key={s.sequence}><button type="button" onClick={() => seek(s.turn, s.sequence)}>
      <b>T{s.turn} · Supply shock {s.direction}</b><span>{s.realizedQty} RAW · reserve {s.previousQty} → {s.newQty}</span>
      {s.transactionReference && <small title={s.transactionReference}>Local chain 31337 (not public) · tx {short(s.transactionReference)}</small>}</button></li>)}</ol>}
    <h3>Trades · {trades.length}</h3>
    <ol className="trade-list">
      {trades.slice(0, 40).map((t) => <li key={t.sequence}><button type="button" onClick={() => seek(t.turn, t.sequence)}>
        <b>T{t.turn} · {seatLabel(t.seat)}</b>
        <span>{t.direction} · {t.direction === 'buy' ? `${formatGc(t.amountIn)} → ${t.amountOut} ${t.pool}` : `${t.amountIn} ${t.pool} → ${formatGc(t.amountOut)}`}</span>
        {t.transactionReference
          ? <small title={t.transactionReference}>{chainRef(31337, t.transactionReference).label} · tx {short(t.transactionReference)} · ordinal {t.ordinal}</small>
          : <small>Engine-recorded · no chain reference in this replay</small>}</button></li>)}
      {!trades.length && <li className="muted">No {pool} trades recorded yet.</li>}
    </ol>
    <p className="muted">GOODS are sold to town residents by the Engine; they do not clear through Uniswap.</p>
  </section>;
}

const STATUS_TEXT: Record<string, string> = {
  RECORDED: 'Recorded', REJECTED: 'Rejected', NOT_REACHED: 'Not reached', NOT_SUPPLIED: 'Evidence not supplied', EXAMPLE: 'Example only',
};
/** In-game ParticleCS window: the authorization path and treasury, populated only from supplied evidence. */
export function GovernanceWindow({ doc, position, evidence, seat, roster }: {
  doc: RetailReplay; position: RetailPosition; evidence?: GovernanceEvidenceV1; seat: string; roster?: IdentityRoster;
}) {
  const swaps = position.events.filter((e) => e.type === 'SWAP_EXECUTED').length;
  const stages = authorizationPath({ engineSwaps: swaps, evidence });
  const identity = roster?.[Number(seat)];
  const example = evidence?.evidenceClass === 'ILLUSTRATIVE_FIXTURE';
  return <section className="window gov-window" aria-label="ParticleCS governance">
    <header className="window-title"><h2>Account governance</h2><span className="chip">ParticleCS</span></header>
    {!evidence && <p className="notice">No governance evidence supplied for this Match. The combined governed-execution path is pending integration; nothing below is shown as on-chain.</p>}
    {example && <p className="notice">Illustrative layout only — not a real account, transaction or reviewer.</p>}
    <h3>Seat {seat} account</h3>
    <dl className="facts compact">
      <div><dt>Official BasicAccount</dt><dd>{evidence?.governedAccount ?? identity?.governedAccount ?? 'Not supplied'}</dd></div>
      <div><dt>Account chain</dt><dd>{identity ? String(identity.accountChainId) : 'Not supplied'}</dd></div>
      <div><dt>Account status</dt><dd>{evidence?.accountStatus ?? 'UNKNOWN'}</dd></div>
    </dl>
    <h3>Authorization path</h3>
    <ol className="stages">{stages.map((s, i) => <li key={s.id} data-status={s.status}>
      <span className="stage-n">{i + 1}</span><div><b>{s.label}</b><small>{STATUS_TEXT[s.status]} · {s.detail}</small></div></li>)}</ol>
    {evidence && <>
      <h3>Operations</h3>
      <ul className="plain">{evidence.marketOperations.length ? evidence.marketOperations.map((o, i) => <li key={i}>{o.operation} · <b>{o.status}</b>{o.transactionReference ? ' · ' + short(o.transactionReference) : ''}</li>) : <li>None supplied</li>}</ul>
      <h3>Treasury releases</h3>
      <ul className="plain">{evidence.treasuryReleases.length ? evidence.treasuryReleases.map((r, i) => <li key={i}><b>{r.status}</b>{r.amount && r.asset ? ` · ${r.amount} ${r.asset}` : ''} · timelock {r.timelockStatus}</li>) : <li>None supplied</li>}</ul>
      <h3>Reviewer actions</h3>
      <ul className="plain">{evidence.reviewerActions.length ? evidence.reviewerActions.map((r, i) => <li key={i}>{r.action}{r.reviewer ? ' · ' + short(r.reviewer) : ''}</li>) : <li>None supplied</li>}</ul>
    </>}
    <p className="muted">The delayed treasury demonstration is separate from the Uniswap reserves. No transfer or approval controls are exposed.</p>
    <p className="muted">Import governance evidence under Evidence → Chain and sponsor evidence.</p>
  </section>;
}

type AgentTab = 'Overview' | 'Business' | 'Inventory' | 'Transactions' | 'Governance' | 'Identity';
const AGENT_TABS: AgentTab[] = ['Overview', 'Business', 'Inventory', 'Transactions', 'Governance', 'Identity'];

/** Tabbed management window for one Seat, built only from recorded position data. */
export function AgentWindow({ doc, position, index, seat, roster, identities, evidence }: {
  doc: RetailReplay; position: RetailPosition; index: PositionIndex; seat: string; roster?: IdentityRoster;
  identities: AgentIdentitySnapshotV1[]; evidence?: GovernanceEvidenceV1;
}) {
  const names = useStrategyNames();
  const [tab, setTab] = useState<AgentTab>('Overview');
  const agent = position.seats[Number(seat)]!;
  const row = standings(doc, names).find((r) => r.seat === seat);
  const owner = doc.seatOwnership[Number(seat)] as { artifactSha256?: string; participantId?: string; submissionSeq?: string } | undefined;
  const ens = roster?.[Number(seat)];
  const preview = identities.find((i) => i.participantId === owner?.participantId
    && i.submittedArtifactCommitment.toLowerCase() === owner?.artifactSha256?.toLowerCase());
  const mine = position.events.filter((e) => (e.payload as any).seat === seat && describeEvent(e, (id) => seatTitle(names, id))).slice(-14).reverse();
  const stores = agent.outlets.filter((o) => o.outlet.channel === 'STORE');
  const online = agent.outlets.filter((o) => o.outlet.channel === 'ONLINE');
  const receipts = index.receiptsBySeat.get(seat) ?? 0n;
  const expenses = index.expensesBySeat.get(seat) ?? 0n;
  const reg = useEnsCity().city?.agents.find((a) => a.seat === seat);
  const liveStatus = useEnsCity().live[reg?.name ?? ''];
  const name = ens?.ensName ?? reg?.name ?? row?.strategy ?? 'Seat ' + seat;
  return <section className="window agent-window" aria-label={`Agent ${name}`}>
    <header className="window-title">
      <h2><i className="swatch" style={{ background: seatColors[Number(seat)] }} />{name}</h2>
      <span className="chip">Seat {seat} · {agent.status}</span></header>
    <div className="tabs" role="tablist">{AGENT_TABS.map((t) => <button key={t} role="tab" type="button" aria-selected={tab === t} onClick={() => setTab(t)}>{t}</button>)}</div>
    {tab === 'Overview' && <dl className="facts compact">
      <div><dt>Strategy</dt><dd>{row?.strategy ?? '—'} ({row?.kind === 'BASELINE' ? 'baseline' : 'participant'})</dd></div>
      <div><dt>Cash</dt><dd>{formatGc(agent.cashMgc)}</dd></div>
      <div><dt>Profit</dt><dd>{row ? formatGc(row.profitMgc) + ' (final)' : 'Published at Match end'}</dd></div>
      <div><dt>Tool attempts used</dt><dd>{agent.attemptsUsed}</dd></div>
      <div><dt>Pool swaps</dt><dd>{index.swapsBySeat.get(seat) ?? 0}</dd></div>
      <div><dt>Revenue / expenses</dt><dd>{formatGc(String(receipts))} / {formatGc(String(expenses))}</dd></div></dl>}
    {tab === 'Business' && <>
      <dl className="facts compact">
        <div><dt>Active facilities</dt><dd>{Object.entries(agent.activeFacilities).map(([r, n]) => `${r} ${n}`).join(' · ')}</dd></div>
        <div><dt>Pending facilities</dt><dd>{Object.entries(agent.pendingFacilities).map(([r, n]) => `${r} ${n}`).join(' · ')}</dd></div>
        <div><dt>Physical stores</dt><dd>{stores.length ? stores.map((s) => `site ${(s.outlet as { siteId: string }).siteId} · ask ${formatGc(s.askMgc)} · stock ${s.stockQty}`).join('; ') : 'None'}</dd></div>
        <div><dt>Online store</dt><dd>{online.length ? online.map((s) => `ask ${formatGc(s.askMgc)} · stock ${s.stockQty}`).join('; ') : 'None'}</dd></div>
        <div><dt>Production jobs</dt><dd>{agent.jobs.length ? agent.jobs.map((j) => `#${j.id} ${j.role} ×${j.quantity} → T${j.completionTurn}`).join('; ') : 'None running'}</dd></div></dl>
      <p className="chain-inline">RAW → PART → GOODS → Customer sale</p></>}
    {tab === 'Inventory' && <dl className="facts compact">
      {Object.entries(agent.inventory).map(([k, v]) => <div key={k}><dt>{k}</dt><dd>{v}</dd></div>)}
      <div><dt>Warehouse GOODS</dt><dd>{agent.warehouseGoodsQty}</dd></div></dl>}
    {tab === 'Transactions' && <ol className="trade-list">{mine.map((e) => <li key={e.sequence}><span><b>T{e.turn} #{e.sequence}</b> {describeEvent(e, (id) => seatTitle(names, id))!.text}</span></li>)}
      {!mine.length && <li className="muted">No recorded actions yet.</li>}</ol>}
    {tab === 'Governance' && <dl className="facts compact">
      <div><dt>Governed Account</dt><dd>{evidence?.governedAccount ?? ens?.governedAccount ?? (reg ? 'PENDING · no public Account yet' : 'Not supplied')}</dd></div>
      <div><dt>Evidence</dt><dd>{evidence ? evidence.evidenceClass : 'None supplied — see the Govern tab'}</dd></div></dl>}
    {tab === 'Identity' && reg && !ens && <AgentIdentityFacts agent={reg} result={liveStatus} stats={row ? { rank: row.rank, tied: row.tied, profitMgc: row.profitMgc, finalMarkMgc: row.finalMarkMgc } : undefined} />}
    {tab === 'Identity' && !(reg && !ens) && <dl className="facts compact">
      <div><dt>ENS name</dt><dd>{ens?.ensName ?? 'No ENS association in a supplied roster'}</dd></div>
      <div><dt>Strategy commitment</dt><dd title={owner?.artifactSha256}>{short(owner?.artifactSha256)}</dd></div>
      <div><dt>Submission</dt><dd>{owner?.submissionSeq ? '#' + owner.submissionSeq : row?.kind === 'BASELINE' ? 'Baseline (not a submission)' : '—'}</dd></div>
      <div><dt>Admission</dt><dd>{ens ? 'Supplied roster sidecar, checked against this replay' : preview ? 'Local identity preview — not admission' : 'No roster supplied'}</dd></div></dl>}
  </section>;
}

const STATUS_LABEL: Record<string, string> = {
  VACANT: 'Vacant plot', OCCUPIED: 'Occupied', ACTIVE: 'Open', PENDING: 'Opening (pending)', SUSPENDED: 'Suspended',
  CLOSED: 'Closed — owner bankrupt', ONLINE_ACTIVE: 'Online sellers active', NO_SELLERS: 'No online sellers', RESIDENT: 'Resident',
};
/** Contextual inspection of the selected recorded building, from recorded position data only. */
export function BuildingWindow({ info, focus }: { info: BuildingInfo | null; focus: () => void }) {
  if (!info) return <section className="window building-window"><header className="window-title"><h2>Building</h2></header>
    <p className="muted">Click a recorded store, retail site, the fulfilment hub or a resident on the map. Scenery has no economic state.</p></section>;
  return <section className="window building-window" aria-label={info.title}>
    <header className="window-title"><h2>{info.title}</h2><span className="chip" data-status={info.status}>{STATUS_LABEL[info.status]}</span></header>
    {info.owners.length > 0 && <>
      <h3>{info.owners.length > 1 ? 'Owners' : 'Owner'}</h3>
      <ul className="plain owners">{info.owners.map((o) => <li key={o.seat}>
        <i className="swatch" style={{ background: seatColors[Number(o.seat)] }} />Seat {o.seat} · {o.strategy}
        {o.ensName && <b> · {o.ensName}</b>}{o.seatStatus === 'BANKRUPT' && <span className="neg"> · bankrupt</span>}</li>)}</ul></>}
    <dl className="facts compact">{info.rows.map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}</dl>
    <p className="muted">{info.note}</p>
    <button type="button" className="btn small" onClick={focus}>Focus on map</button>
  </section>;
}
