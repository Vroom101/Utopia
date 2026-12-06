import { formatGc } from '../../replay/presentation.ts';
import type { RetailPosition } from '../../replay/retail-position.ts';
import type { Outlet, RetailReplay } from '../../replay/retail.ts';
import { storeKey } from '../town/layout.ts';
import type { Selection } from '../town/scene.ts';

export interface BuildingOwner { seat: string; strategy: string; ensName: string | null; seatStatus: string }
export interface BuildingInfo {
  kind: 'SITE' | 'STORE' | 'HUB' | 'CUSTOMER';
  title: string;
  economic: true;
  status: 'VACANT' | 'OCCUPIED' | 'ACTIVE' | 'PENDING' | 'SUSPENDED' | 'CLOSED' | 'ONLINE_ACTIVE' | 'NO_SELLERS' | 'RESIDENT';
  owners: BuildingOwner[];
  rows: [string, string][];
  note: string;
}
export interface InspectContext { strategies: Map<string, string>; ens: Record<string, string> }

const FACILITY_NOTE = 'Facility counts are seat-level; the replay records no facility locations, so they are not placed on the map.';

export function inspectBuilding(selection: Selection | null, doc: RetailReplay, position: RetailPosition, ctx: InspectContext): BuildingInfo | null {
  if (!selection) return null;
  const owner = (seat: string): BuildingOwner => ({
    seat, strategy: ctx.strategies.get(seat) ?? 'Unknown', ensName: ctx.ens[seat] ?? null, seatStatus: position.seats[Number(seat)]!.status,
  });
  const facilities = (seat: string): [string, string][] => Object.entries(position.seats[Number(seat)]!.activeFacilities)
    .map(([role, n]) => [`${role} facilities (active)`, n]);
  const salesOf = (seat: string, outlet: Outlet['outlet']) => position.sales.filter(({ payload: p }) => p.seat === seat
    && p.outlet.channel === outlet.channel && (outlet.channel === 'ONLINE' || (p.outlet.channel === 'STORE' && p.outlet.siteId === (outlet as { siteId: string }).siteId)));
  const listingRows = (seat: string, listing: Outlet): [string, string][] => {
    const sales = salesOf(seat, listing.outlet);
    return [
      ['Ask per GOODS', formatGc(listing.askMgc)], ['Assigned GOODS', listing.stockQty], ['Target GOODS', listing.stockTargetQty],
      ['Recorded sales', String(sales.reduce((q, s) => q + BigInt(s.payload.qty), 0n))],
      ['Warehouse GOODS', position.seats[Number(seat)]!.warehouseGoodsQty], ...facilities(seat),
    ];
  };
  const storeStatus = (seat: string, listing: Outlet): BuildingInfo['status'] => {
    if (position.seats[Number(seat)]!.status === 'BANKRUPT') return 'CLOSED';
    if (listing.outlet.channel === 'STORE' && !position.activatedStores.includes(storeKey(seat, listing.outlet.siteId))) return 'PENDING';
    return listing.stockTargetQty === '0' ? 'SUSPENDED' : 'ACTIVE';
  };

  if (selection.kind === 'site' || selection.kind === 'store') {
    const siteId = selection.kind === 'site' ? selection.id : selection.id.split('/')[1]!;
    const listings = position.seats.flatMap((s) => s.outlets
      .filter((o) => o.outlet.channel === 'STORE' && o.outlet.siteId === siteId).map((listing) => ({ seat: s.seatId, listing })));
    if (selection.kind === 'site') {
      return { kind: 'SITE', title: `Retail site ${siteId}`, economic: true, status: listings.length ? 'OCCUPIED' : 'VACANT',
        owners: listings.map(({ seat }) => owner(seat)),
        rows: [['Recorded listings', String(listings.length)], ...listings.map(({ seat, listing }): [string, string] =>
          [`Seat ${seat} store`, storeStatus(seat, listing)])],
        note: listings.length ? 'Select a store to inspect its owner.' : 'Vacant development plot: no recorded store here at this position.' };
    }
    const seat = selection.id.split('/')[0]!;
    const mine = listings.find((row) => row.seat === seat);
    if (!mine) return null;
    return { kind: 'STORE', title: `Physical store ${siteId}`, economic: true, status: storeStatus(seat, mine.listing),
      owners: [owner(seat)], rows: listingRows(seat, mine.listing), note: FACILITY_NOTE };
  }
  if (selection.kind === 'hub') {
    const sellers = position.seats.flatMap((s) => s.outlets.filter((o) => o.outlet.channel === 'ONLINE').map((listing) => ({ seat: s.seatId, listing })));
    return { kind: 'HUB', title: 'Online fulfilment hub', economic: true, status: sellers.length ? 'ONLINE_ACTIVE' : 'NO_SELLERS',
      owners: sellers.map(({ seat }) => owner(seat)),
      rows: sellers.flatMap(({ seat, listing }): [string, string][] => [[`Seat ${seat} ask`, formatGc(listing.askMgc)], [`Seat ${seat} stock`, listing.stockQty]]),
      note: 'Online orders are delivered from this hub by recorded fulfilment events.' };
  }
  const customer = position.customers.find((c) => c.customerId === selection.id);
  if (!customer) return null;
  return { kind: 'CUSTOMER', title: `Customer ${customer.customerId}`, economic: true, status: 'RESIDENT', owners: [],
    rows: [['Home', customer.homeId], ['Channel preference', customer.channelPreference]], note: 'Recorded resident; purchases follow recorded events only.' };
}
