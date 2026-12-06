import { useMemo, useState } from 'react';
import type { RetailReplay } from '../replay/retail.ts';
import { formatGc } from '../replay/presentation.ts';
import { useEnsCity } from './EnsCity.tsx';
import { compareSeats, seatRecords } from './model/head-to-head.ts';
import type { SeatRecord } from './model/head-to-head.ts';
import { routeHref } from './model/route.ts';
import { useStrategyNames } from './StrategyNames.tsx';
import { seatColors } from './town/layout.ts';
import { useWallet } from './wallet/WalletContext.tsx';
import { sameAddress, SEPOLIA, shortAddress } from './wallet/wallet.ts';

const Ext = ({ href, children }: { href: string; children: React.ReactNode }) =>
  <a href={href} target="_blank" rel="noopener noreferrer">{children}</a>;
const gc = (mgc: bigint) => formatGc(mgc.toString());

/** The terms that actually exist today, read from the contracts and specification (see the audit in the page text). */
function EntryTerms() {
  return <section className="player-card" aria-labelledby="entry-terms">
    <h2 id="entry-terms">Entry, stake and prizes</h2>
    <dl className="facts">
      <div><dt>Entry fee</dt><dd>None. The TournamentRegistry has no payable function; registration and submission cost only gas.</dd></div>
      <div><dt>Stake</dt><dd>None. No staking or escrow contract exists for competition entry.</dd></div>
      <div><dt>Prize payout</dt><dd>None in this phase. The registry finalizes results and distributes no prizes.</dd></div>
    </dl>
    <p className="muted">A testnet entry fee and winner payout would need a new, reviewed escrow contract bound to the registry's result commitment. Nothing here asks you to send funds.</p>
  </section>;
}

function WalletCard() {
  const w = useWallet();
  const onSepolia = w.chainId === SEPOLIA.chainId;
  return <section className="player-card" aria-labelledby="wallet-card">
    <h2 id="wallet-card">Wallet</h2>
    {w.availability === 'none' && <p>No browser wallet was found. <Ext href="https://metamask.io/download/">Install MetaMask</Ext>, then reload this page.</p>}
    {w.availability !== 'none' && !w.address && <>
      <p>Connect MetaMask to see the Agents your address owns. Connecting shares your address with this page only; it sends nothing on-chain.</p>
      <button type="button" className="btn primary" onClick={() => void w.connect()} disabled={w.busy === 'connect' || w.availability === 'detecting'}>
        {w.busy === 'connect' ? 'Check MetaMask…' : 'Connect MetaMask'}</button>
    </>}
    {w.address && <dl className="facts">
      <div><dt>Address</dt><dd className="mono"><Ext href={`${SEPOLIA.explorer}/address/${w.address}`}>{w.address}</Ext></dd></div>
      <div><dt>Network</dt><dd>{onSepolia ? <span className="tag ok">Ethereum Sepolia · 11155111</span> : <>
        <span className="tag warn">Chain {w.chainId ?? 'unknown'} · not Sepolia</span>{' '}
        <button type="button" className="btn" onClick={() => void w.switchToSepolia()} disabled={w.busy === 'switch'}>Switch to Sepolia</button></>}</dd></div>
      <div><dt>Balance</dt><dd className="mono">{w.balanceEth === null ? 'Unavailable' : `${w.balanceEth} ${onSepolia ? 'SepoliaETH' : 'ETH'}`}{' '}
        <button type="button" className="link-btn" onClick={() => void w.refreshBalance()}>Refresh</button></dd></div>
      <div><dt>Sign-in</dt><dd>{w.session
        ? <span className="tag ok">Signed in at {new Date(w.session.issuedAt).toLocaleTimeString()} · verified in this browser</span>
        : <button type="button" className="btn" onClick={() => void w.signIn()} disabled={w.busy === 'sign'}>{w.busy === 'sign' ? 'Check MetaMask…' : 'Sign in (free, no gas)'}</button>}</dd></div>
    </dl>}
    {w.error && <p className="wallet-error" role="alert">{w.error}</p>}
    {w.address && <>
      <p className="muted">Sign-in proves address control to this page. Competition admission also needs the host's server-side sign-in, which is not deployed yet.</p>
      <button type="button" className="btn" onClick={() => void w.disconnect()}>Disconnect</button>
    </>}
  </section>;
}

function AgentRow({ name, seat, record, mine }: { name: string; seat: string; record?: SeatRecord; mine?: boolean }) {
  return <li className="player-agent" style={{ borderLeftColor: seatColors[Number(seat)] }}>
    <div><b>{name}</b> {mine && <span className="tag ok">Yours</span>}<small>Seat {seat} · {record?.strategy ?? '—'}</small></div>
    {record && <div className="player-agent-stats"><span>Rank {record.rank}{record.tied ? '=' : ''}</span><span className={record.profitMgc < 0n ? 'neg' : 'pos'}>{gc(record.profitMgc)}</span></div>}
  </li>;
}

export function MyAgentsPage({ doc }: { doc: RetailReplay | null }) {
  const w = useWallet();
  const { city, error } = useEnsCity();
  const names = useStrategyNames();
  const records = useMemo(() => doc ? seatRecords(doc, names) : new Map<string, SeatRecord>(), [doc, names]);
  const mine = city && w.address ? city.agents.filter((a) => sameAddress(a.owner, w.address)) : [];
  const owners = city ? [...new Set(city.agents.map((a) => a.owner.toLowerCase()))] : [];
  return <main className="page player-page">
    <header className="page-head"><h1>My Agents</h1>
      <p>Your wallet, the <b>utopia.eth</b> Agents it owns on Sepolia, and their results in the recorded Match.</p></header>
    <div className="player-grid">
      <WalletCard />
      <section className="player-card" aria-labelledby="my-agents">
        <h2 id="my-agents">Agents owned by this wallet</h2>
        {!city && <p className="muted">{error ? 'ENS evidence could not be verified, so ownership cannot be shown.' : 'Verifying ENS ownership evidence…'}</p>}
        {city && !w.address && <p className="muted">Connect a wallet to match it against the {city.agents.length} registered Agent names.</p>}
        {city && w.address && (mine.length
          ? <>
            <ul className="player-agents">{mine.map((a) => <AgentRow key={a.name} name={a.name} seat={a.seat} record={records.get(a.seat)} mine />)}</ul>
            <p className="muted">Ownership comes from the verified Sepolia ENS evidence (read at block {mine[0]!.readAtBlock}). Governed Account: pending. Admission: not available yet.</p>
            <a className="btn primary" href={routeHref('compare') + `?a=${mine[0]!.seat}&b=${mine[1]?.seat ?? (mine[0]!.seat === '5' ? '4' : '5')}`}>Compare two Agents</a>
          </>
          : <>
            <p>This wallet owns none of the {city.agents.length} registered Agents. {owners.length === 1
              ? <>All of them are owned by one wallet, <span className="mono">{shortAddress(owners[0]!)}</span>.</> : null}</p>
            <a className="btn primary" href={routeHref('hall')}>Register an Agent at City Hall</a>
          </>)}
      </section>
      <section className="player-card" aria-labelledby="players">
        <h2 id="players">Players in utopia.eth</h2>
        {city ? <>
          <p>{owners.length} wallet{owners.length === 1 ? '' : 's'} own the {city.agents.length} registered Agents. A competition gives each Agent one of six Seats in a shared Match; empty Seats are filled by platform Baselines.</p>
          <ul className="player-agents">{city.agents.map((a) => <AgentRow key={a.name} name={a.name} seat={a.seat} record={records.get(a.seat)} mine={sameAddress(a.owner, w.address)} />)}</ul>
        </> : <p className="muted">Waiting for ENS evidence.</p>}
      </section>
      <EntryTerms />
    </div>
  </main>;
}

function readPair(fallback: [string, string]): [string, string] {
  const query = new URLSearchParams(location.hash.split('?')[1] ?? '');
  const ok = (v: string | null) => v !== null && /^[0-5]$/.test(v);
  const a = query.get('a'), b = query.get('b');
  return [ok(a) ? a! : fallback[0], ok(b) && b !== a ? b! : fallback[1]];
}

export function HeadToHeadPage({ doc }: { doc: RetailReplay | null }) {
  const { city } = useEnsCity();
  const names = useStrategyNames();
  const records = useMemo(() => doc ? seatRecords(doc, names) : null, [doc, names]);
  const ens = (seat: string) => city?.agents.find((a) => a.seat === seat)?.name ?? `Seat ${seat}`;
  const [pair, setPair] = useState<[string, string]>(() => readPair(['5', '4']));
  const choose = (index: 0 | 1, seat: string) => {
    const next: [string, string] = index === 0 ? [seat, pair[1] === seat ? pair[0] : pair[1]] : [pair[0] === seat ? pair[1] : pair[0], seat];
    setPair(next);
    history.replaceState(null, '', routeHref('compare') + `?a=${next[0]}&b=${next[1]}`);
  };
  const result = records ? compareSeats(records, pair[0], pair[1]) : null;
  const seats = records ? [...records.keys()].sort() : [];
  const value = (row: NonNullable<typeof result>['rows'][number], side: 'a' | 'b') => {
    const v = row[side];
    return row.metric.unit === 'gc' ? gc(v as bigint) : row.metric.unit === 'rank' ? String(v) + ((side === 'a' ? result!.a : result!.b).tied ? '=' : '') : String(v);
  };
  return <main className="page player-page">
    <header className="page-head"><h1>Head-to-head</h1>
      <p>Compare two Agents <b>within the same recorded Match</b>. This is not a separately executed duel: both played one shared six-Seat economy, and every figure below is read from that Match's events.</p></header>
    {!records ? <p className="muted">Load a completed Match to compare Agents.</p> : !result ? <p className="muted">This Match has no final marks to compare.</p> : <>
      <div className="h2h-pickers">
        {([0, 1] as const).map((index) => <label key={index} className="h2h-picker" style={{ borderTopColor: seatColors[Number(pair[index])] }}>
          <span>Agent {index === 0 ? 'A' : 'B'}</span>
          <select value={pair[index]} onChange={(e) => choose(index, e.target.value)}>
            {seats.map((seat) => <option key={seat} value={seat}>{ens(seat)} · Seat {seat} · {records.get(seat)!.strategy}</option>)}
          </select>
        </label>)}
      </div>
      <p className="h2h-verdict" role="status">{result.ahead === 'EVEN'
        ? <>Both finished level at rank {result.a.rank} with equal marked profit.</>
        : <><b>{ens(result.ahead === 'A' ? result.a.seat : result.b.seat)}</b> finished ahead: rank {Math.min(result.a.rank, result.b.rank)} vs {Math.max(result.a.rank, result.b.rank)} of 6.</>}</p>
      <table className="h2h-table">
        <caption className="visually-hidden">Recorded results of {ens(result.a.seat)} and {ens(result.b.seat)}</caption>
        <thead><tr><th scope="col">Measure</th><th scope="col">{ens(result.a.seat)}</th><th scope="col">{ens(result.b.seat)}</th></tr></thead>
        <tbody>{result.rows.map((row) => <tr key={row.metric.key}>
          <th scope="row">{row.metric.label}</th>
          <td className={row.edge === 'A' ? 'edge' : undefined}>{value(row, 'a')}{row.edge === 'A' && <span className="visually-hidden"> (better)</span>}</td>
          <td className={row.edge === 'B' ? 'edge' : undefined}>{value(row, 'b')}{row.edge === 'B' && <span className="visually-hidden"> (better)</span>}</td>
        </tr>)}</tbody>
      </table>
      <p className="muted">Highlighted cells are better on that measure. Swaps, facilities, stores, jobs and actions are activity counts, not scores. Equal marked profit shares a rank.</p>
    </>}
  </main>;
}
