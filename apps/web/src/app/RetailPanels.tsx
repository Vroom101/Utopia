import { useEffect, useRef } from 'react';
import type { ReactNode } from 'react';
import { formatGc, inventoryRows, matchStandings, toolRows } from '../replay/presentation.ts';
import { getPositionIndex } from '../replay/position-index.ts';
import type { PositionIndex } from '../replay/position-index.ts';
import { verdictDimensions } from '../replay/retail.ts';
import type { Outlet, Purchase, RetailReplay } from '../replay/retail.ts';
import type { RetailPosition } from '../replay/retail-position.ts';
import type { ReplayEvent } from '../replay/types.ts';
import { seatColors, storeKey } from './town/layout.ts';
import { describeEvent } from './model/ticker.ts';
import { seatTitle, useStrategyNames } from './StrategyNames.tsx';
import type { Selection } from './town/scene.ts';
import ruleset from '../../../../fixtures/golden/retail/ruleset-0.9.p20.json' with { type: 'json' };

// P4 collapsible panel layout with native keyboard and touch disclosure.
export function Panel({ title, subtitle, children, className = '', open }: {
  title: string; subtitle?: string; children: ReactNode; className?: string; open?: boolean;
}) {
  return <details className={'panel ' + className} open={open ?? !window.matchMedia('(max-width: 760px)').matches}>
    <summary className="panel-heading"><div><h2>{title}</h2>{subtitle && <p>{subtitle}</p>}</div></summary>
    <div className="panel-body">{children}</div>
  </details>;
}

const seatName = (doc: RetailReplay, id: string, names?: ReadonlyMap<string, string>) => {
  if (names?.get(id)) return names.get(id)!;
  const owner = doc.seatOwnership[Number(id)];
  return owner?.kind === '1' ? owner.baselineId : 'Participant ' + owner?.participantId;
};
const swatch = (id: string) => <i className="swatch" aria-hidden="true" style={{ background: seatColors[Number(id)] }} />;
const rows = (data: [string, ReactNode][]) => <dl className="metrics">
  {data.map(([key, value]) => <div key={key}><dt>{key}</dt><dd>{value}</dd></div>)}
</dl>;

function gross(sale: Purchase, position: RetailPosition): string {
  return position.events[Number(sale.payload.grossTransferSequence) - 1]!.payload.amountMgc;
}

export function Competition({ doc, position, index, seat, select }: {
  doc: RetailReplay; position: RetailPosition; index?: PositionIndex; seat: string; select: (id: string) => void;
}) {
  const names = useStrategyNames();
  const posIndex = index ?? getPositionIndex(position);
  const finalRanks = matchStandings(position, doc.seatOwnership);
  const provisional = position.seats.filter((s) => doc.seatOwnership[Number(s.seatId)]?.kind === '0').map((s) => {
    const salvage = Object.entries(s.inventory).reduce((sum, [resource, qty]) =>
      sum + BigInt(qty) * BigInt(ruleset.salvageMgc[resource as keyof typeof ruleset.salvageMgc]), 0n);
    const start = BigInt(doc.initialState.seats[Number(s.seatId)]!.cashMgc);
    return { seat: s.seatId, profitMgc: String(BigInt(s.cashMgc) + salvage - start), rank: 0, shared: false };
  }).sort((a, b) => BigInt(b.profitMgc) > BigInt(a.profitMgc) ? 1 : BigInt(b.profitMgc) < BigInt(a.profitMgc) ? -1 : Number(a.seat) - Number(b.seat))
    .map((row, rowIndex, list) => {
      const previousTie = list[rowIndex - 1]?.profitMgc === row.profitMgc;
      const nextTie = list[rowIndex + 1]?.profitMgc === row.profitMgc;
      return { ...row, rank: previousTie ? list[rowIndex - 1]!.rank : rowIndex + 1, shared: previousTie || nextTie };
    });
  const ranks = finalRanks.length ? finalRanks : provisional;
  const entries = finalRanks.length ? finalRanks.map(({ seat: id }) => position.seats[Number(id)]!) : position.seats;
  const channelGross = posIndex.channelGrossBySeat;
  const hasSales = Object.keys(channelGross).length > 0;
  return <Panel title="Competition" className="standings" subtitle={finalRanks.length ? 'Final standings · recorded marked profit' : 'Provisional marked profit using salvage values'}>
    <table>
      <thead><tr><th scope="col">Rank</th><th scope="col">Agent</th><th scope="col" className="num">Marked profit</th><th scope="col" className="num">Tools</th></tr></thead>
      <tbody>{entries.map((s) => {
        const mark = ranks.find(({ seat: id }) => id === s.seatId);
        const profitMgc = mark?.profitMgc ?? String(BigInt(s.cashMgc) + Object.entries(s.inventory).reduce((sum, [resource, qty]) => sum + BigInt(qty) * BigInt(ruleset.salvageMgc[resource as keyof typeof ruleset.salvageMgc]), 0n) - BigInt(doc.initialState.seats[Number(s.seatId)]!.cashMgc));
        const profitNum = BigInt(profitMgc);
        return <tr key={s.seatId} data-status={s.status} className={seat === s.seatId ? 'rank-active' : ''}>
          <td className="rank">{mark?.rank ?? '—'}{mark?.shared && <small className="rank-change">SHARED</small>}</td>
          <th scope="row"><button type="button" className="agent-button" onClick={() => select(s.seatId)}>{swatch(s.seatId)}
            <span className="agent-name">{seatName(doc, s.seatId, names)}
              <small className={s.status === 'BANKRUPT' ? 'status-chip bankrupt' : 'status-chip'}>
                {s.status}{mark && mark.rank === null ? ' · BASELINE' : ''}
              </small></span>
          </button></th>
          <td className={'num ' + (profitNum < 0n ? 'loss' : profitNum > 0n ? 'gain' : '')}>{formatGc(profitMgc)}</td>
          <td className="num">{s.attemptsUsed}</td>
        </tr>;
      })}</tbody>
    </table>
    {hasSales && <div className="share"><h3>Recorded customer spending</h3>
      <div className="share-bar">{entries.filter((s) => channelGross[s.seatId]).map((s) =>
        <button type="button" key={s.seatId} style={{ flexGrow: Number(channelGross[s.seatId]), background: seatColors[Number(s.seatId)] }}
          onClick={() => select(s.seatId)} aria-label={seatName(doc, s.seatId, names) + ' ' + formatGc(String(channelGross[s.seatId]))}
          title={seatName(doc, s.seatId, names) + ' · ' + formatGc(String(channelGross[s.seatId]))} />)}</div>
    </div>}
    {ranks.length > 0 && <p className="basis">{finalRanks.length ? 'Final rank' : 'Provisional'} · Equal marked profit shares a rank. Baselines unranked.</p>}
  </Panel>;
}

const toolValue = (value: unknown): ReactNode => {
  if (value === undefined) return null;
  return <pre>{JSON.stringify(value, (key, entry) =>
    key.endsWith('Mgc') && typeof entry === 'string' ? formatGc(entry) : entry, 2)}</pre>;
};

export function Merchant({ doc, position, seat }: { doc: RetailReplay; position: RetailPosition; seat: string }) {
  const names = useStrategyNames();
  const s = position.seats[Number(seat)]!;
  const mark = position.finalMarks?.find((entry) => entry.seat === seat);
  const actions = toolRows(position, seat);
  const startingCash = BigInt(doc.initialState.seats[Number(seat)]!.cashMgc);
  let returnText = '—';
  if (mark && startingCash > 0n) {
    const numerator = BigInt(mark.profitMgc) * 100n;
    const percent = numerator / startingCash - (numerator % startingCash < 0n ? 1n : 0n);
    returnText = percent.toString() + '%';
  }
  return <Panel title="Merchant inspection" subtitle={seatName(doc, seat, names) + ' · Seat ' + seat + ' · ' + s.status}>
    <div className="entity-detail">
      {rows([
        ['Cash', formatGc(s.cashMgc)],
        ['Cash change', formatGc(String(BigInt(s.cashMgc) - BigInt(doc.initialState.seats[Number(seat)]!.cashMgc)))],
        ...inventoryRows(s.inventory).map(([resource, qty]): [string, string] => [resource, qty]),
        ['Warehouse GOODS', s.warehouseGoodsQty],
        ['Physical stores', String(s.outlets.filter((o) => o.outlet.channel === 'STORE').length)],
        ['Online outlet', s.outlets.some((o) => o.outlet.channel === 'ONLINE') ? 'Open' : '—'],
        ['Production jobs', String(s.jobs.length)],
        ...Object.entries(s.activeFacilities).map(([role, n]): [string, string] => [role + ' facilities', n]),
        ['Tool attempts', s.attemptsUsed],
        ...(mark ? [
          ['Inventory salvage', formatGc(mark.salvageMgc)], ['Final marked value', formatGc(mark.finalMarkMgc)],
          ['Marked profit', formatGc(mark.profitMgc)], ['Return (rounded down)', returnText],
        ] as [string, string][] : []),
      ])}
      <h4>Recorded Agent Actions and Tools</h4>
      {!actions.length && <p className="inspection-hint">No recorded calls at this position.</p>}
      <ol className="actions">{actions.slice(-30).reverse().map((row) =>
        <li key={row.event.sequence}><details><summary>
          <b>{row.tool}</b> <span>#{row.event.sequence} · {row.outcome ?? row.event.type}</span>
        </summary>{row.detail && <p>{row.detail}</p>}
          {row.attemptsUsed && <p>{row.attemptsUsed} attempts used</p>}{toolValue(row.args)}
        </details></li>)}</ol>
    </div>
  </Panel>;
}

export function Inspection({ doc, position, index, selected, select, focus, completed }: {
  doc: RetailReplay; position: RetailPosition; index?: PositionIndex; selected: Selection | null; select: (value: Selection | null) => void;
  focus: (value: Selection) => void; completed: boolean;
}) {
  const names = useStrategyNames();
  const posIndex = index ?? getPositionIndex(position);
  const stores = doc.initialState.town.retailSites.map(({ siteId }) => {
    const listings = position.seats.flatMap((s) => s.outlets
      .filter((o) => o.outlet.channel === 'STORE' && o.outlet.siteId === siteId)
      .map((listing) => ({ seat: s.seatId, listing })));
    return { siteId, listings };
  });
  const customer = selected?.kind === 'npc' && completed
    ? position.customers.find((c) => c.customerId === selected.id) : undefined;
  const [owner, site] = selected?.kind === 'store' ? selected.id.split('/') : [];
  const siteId = selected?.kind === 'site' ? selected.id : site;
  const location = doc.initialState.town.retailSites.find((row) => row.siteId === siteId);
  const open = stores.find((store) => store.siteId === siteId)?.listings.find(({ seat }) => seat === owner);
  const home = customer && doc.initialState.town.homes.find(({ homeId }) => homeId === customer.homeId);
  const value = selected ? selected.kind + ':' + selected.id : '';
  const listingRows = (listing: Outlet, seat: string) => {
    const outlet = listing.outlet;
    const isStore = outlet.channel === 'STORE';
    const pending = isStore && !position.activatedStores.includes(storeKey(seat, outlet.siteId));
    const s = position.seats[Number(seat)]!;
    const reserved = position.reservations.find((r) => r.seat === seat && r.outlet.channel === outlet.channel &&
      (outlet.channel === 'ONLINE' || (r.outlet.channel === 'STORE' && r.outlet.siteId === outlet.siteId)));
    const sales = position.sales.filter(({ payload }) => payload.seat === seat && payload.outlet.channel === outlet.channel &&
      (outlet.channel === 'ONLINE' || (payload.outlet.channel === 'STORE' && payload.outlet.siteId === outlet.siteId)));
    return rows([
      ['Listing', pending ? 'PENDING' : listing.stockTargetQty === '0' ? 'SUSPENDED' : 'ACTIVE'],
      ['Merchant status', s.status],
      ['Ask per GOODS', formatGc(listing.askMgc)],
      ['Assigned GOODS', listing.stockQty],
      ['Target GOODS', listing.stockTargetQty],
      ['Reserved GOODS', reserved?.qty ?? '0'],
      ['Warehouse GOODS', s.warehouseGoodsQty],
      ['Recorded sales', String(sales.reduce((qty, sale) => qty + BigInt(sale.payload.qty), 0n))],
      ['Gross sales', formatGc(String(sales.reduce((total, sale) => total + BigInt(gross(sale, position)), 0n)))],
    ]);
  };
  const customerSales = customer ? (posIndex.salesByCustomer.get(customer.customerId) ?? []) : [];
  return <Panel title="Town inspection" className="inspection">
    <label className="sr-only" htmlFor="town-directory">Town directory</label>
    <select id="town-directory" className="directory" value={value} onChange={(e) => {
      const [kind, id] = e.target.value.split(':');
      select(id && kind ? { kind: kind as Selection['kind'], id } : null);
    }}>
      <option value="">Choose a location</option>
      <optgroup label="Retail sites">{stores.flatMap(({ siteId, listings }) => [
        <option value={'site:' + siteId} key={'site:' + siteId}>Retail site {siteId}</option>,
        ...listings.map(({ seat }) => <option value={'store:' + storeKey(seat, siteId)} key={storeKey(seat, siteId)}>
          Store {siteId} · {seatName(doc, seat, names)}</option>),
      ])}</optgroup>
      <option value="hub:ONLINE">Online fulfilment hub</option>
      {completed && <optgroup label="Customers">{position.customers.map((entry) =>
        <option value={'npc:' + entry.customerId} key={entry.customerId}>Customer {entry.customerId}</option>)}</optgroup>}
    </select>
    {selected && <button type="button" className="focus-button" onClick={() => focus(selected)}>Focus on map</button>}
    {location && <div className="entity-detail">
      <p className="entity-meta">Economic site · ({location.x}, {location.y})</p>
      <h3>{open ? 'Physical store ' : 'Retail site '}{location.siteId}</h3>
      {open ? <><p className="entity-owner">{swatch(open.seat)}{seatName(doc, open.seat, names)}</p>{listingRows(open.listing, open.seat)}</>
        : <p className="inspection-hint">{stores.find((store) => store.siteId === siteId)?.listings.length ?? 0} recorded listings</p>}
    </div>}
    {selected?.kind === 'hub' && <div className="entity-detail">
      <p className="entity-meta">Economic hub · ({doc.initialState.town.onlineHub.x}, {doc.initialState.town.onlineHub.y})</p>
      <h3>Online fulfilment</h3>
      {position.seats.flatMap((s) => s.outlets.filter((o) => o.outlet.channel === 'ONLINE').map((o) =>
        <div key={s.seatId}><h4>{swatch(s.seatId)} {seatName(doc, s.seatId, names)}</h4>{listingRows(o, s.seatId)}</div>))}
    </div>}
    {customer && home && <div className="entity-detail">
      <p className="entity-meta">Neighbourhood {home.neighbourhoodId} · Home {home.homeId} ({home.x}, {home.y})</p>
      <h3>Customer {customer.customerId}</h3>
      {rows([
        ['Wallet', formatGc(customer.walletMgc)], ['Base willingness to pay', formatGc(customer.baseWtpMgc)],
        ['Channel preference', customer.channelPreference], ['Price sensitivity', customer.priceSensitivity],
        ['Convenience sensitivity', customer.convenienceSensitivity],
        ['Remaining recorded demand', position.demand[customer.customerId] ?? '—'],
      ])}
      <h4>Recorded purchases</h4>
      <ul className="purchases">{customerSales.map((sale) => {
        const p = sale.payload;
        const outlet = p.outlet;
        const site = outlet.channel === 'STORE' ? doc.initialState.town.retailSites.find((s) => s.siteId === outlet.siteId) : undefined;
        const distance = site ? Math.abs(Number(site.x) - Number(home.x)) + Math.abs(Number(site.y) - Number(home.y)) : null;
        return <li key={sale.sequence}><span>{p.qty} GOODS · {seatName(doc, p.seat, names)}
          <small>{outlet.channel}{distance !== null ? ' · ' + distance + ' tiles' : ''} · Turn {sale.turn}</small></span>
          <span>{formatGc(gross(sale, position))}</span></li>;
      })}</ul>
    </div>}
  </Panel>;
}

export function Evidence({ doc, fixture, standaloneReport }: {
  doc: RetailReplay; fixture: boolean; standaloneReport?: RetailReplay['verification'];
}) {
  const report = standaloneReport ?? doc.verification;
  const contractRefs = report.externalReferences?.filter(({ kind }) => /CHAIN|CONTRACT|RECEIPT|SETTLEMENT/i.test(kind)) ?? [];
  return <Panel title="Evidence" className="evidence" subtitle={standaloneReport ? 'Standalone verifier report matched to replay'
    : fixture ? 'FIXTURE · supplied contract fields' : 'Verification report supplied with replay'}>
    {rows(verdictDimensions.map((dimension) => [dimension, report[dimension]]))}
    <div className="entity-detail">
      <p className="inspection-hint">Replay trace is native match evidence. {
        contractRefs.length ? 'Contract/receipt references are listed below.' : 'No contract receipt or settlement record attached.'}</p>
      {contractRefs.length > 0 && <ul>{contractRefs.map((reference, index) => <li key={`${reference.kind}-${index}`}>
        {reference.kind} · {reference.availability} · {reference.contentVerification}</li>)}</ul>}
      <details className="bindings-fold">
        <summary>Manifest SHA-256 digests (4)</summary>
        <dl className="bindings">
          {[
            ['Ruleset digest', doc.matchManifest.rulesetSha256], ['Genesis state digest', doc.matchManifest.genesisStateSha256],
            ['Runtime configuration digest', doc.matchManifest.runtimeConfigurationSha256],
            ['Calibration report digest', doc.calibrationReportSha256],
          ].map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}
        </dl>
      </details>
      {report.failedChecks.length > 0 && <><h4>Reported failed checks</h4><ul>{report.failedChecks.map((e, i) => <li key={i}>{e}</li>)}</ul></>}
      {report.trustedFacts.length > 0 && <><h4>Reported trusted facts</h4><ul>{report.trustedFacts.map((e, i) => <li key={i}>{e}</li>)}</ul></>}
    </div>
  </Panel>;
}

function ledgerAccount(account: { kind: string; seat?: string; customerId?: string; pool?: string }, completed: boolean): string {
  switch (account.kind) {
    case 'AGENT': return 'Seat ' + account.seat;
    case 'NPC_WALLET': return completed ? 'Customer ' + account.customerId : 'Customer wallet';
    case 'POOL': return account.pool + ' pool';
    default: return account.kind;
  }
}

function describe(event: ReplayEvent, completed: boolean): string {
  const p = event.payload;
  switch (event.type) {
    case 'NPC_PURCHASED': return p.qty + ' GOODS · ' + p.outlet.channel + ' · ' + formatGc(p.askMgc) +
      ' each · Seat ' + p.seat + (completed ? ' · Customer ' + p.customerId : '');
    case 'INTENT_COLLECTED': return 'Seat ' + p.seat + ' · ' + p.intent.type + ' · ' + p.attemptsUsed + ' attempts used';
    case 'LEDGER_TRANSFER': return p.reason + ' · ' + formatGc(p.amountMgc) + ' · ' +
      ledgerAccount(p.from, completed) + ' → ' + ledgerAccount(p.to, completed);
    case 'RESOURCE_DESTROYED': return p.qty + ' ' + p.resource + ' · Seat ' + p.seat;
    case 'ACTION_REJECTED': return 'Seat ' + p.seat + ' · ' + p.code;
    default: return p.seat !== undefined ? 'Seat ' + p.seat : '';
  }
}

export function Ticker({ position, select }: {
  position: RetailPosition; select: (event: ReplayEvent) => void; completed?: boolean;
}) {
  const names = useStrategyNames();
  const active = position.events.at(-1);
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => { if (list.current) list.current.scrollTop = list.current.scrollHeight; }, [active?.sequence]);
  const rows = position.events.slice(-400).flatMap((event) => {
    const row = describeEvent(event, (id) => seatTitle(names, id));
    return row ? [{ event, row }] : [];
  }).slice(-16);
  return <Panel title="Event ticker" className="event-panel" subtitle={active ? 'Recorded through event #' + active.sequence : 'Genesis'}>
    <div className="event-scroll" ref={list}><ol>
      {rows.map(({ event, row }) => <li key={event.sequence}>
        <button type="button" onClick={() => select(event)} aria-current={active?.sequence === event.sequence} data-category={row.category}>
          <span className="event-sequence">T{event.turn}</span>
          <span className="event-description">{row.text}</span>
        </button>
      </li>)}
    </ol></div>
  </Panel>;
}
