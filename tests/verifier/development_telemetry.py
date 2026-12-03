"""Extract Section 7 telemetry from already replayed, inventory-bound P20 trace bytes."""

from collections import Counter, defaultdict
from fractions import Fraction
import json


def ratio(numerator, denominator):
    if denominator == 0:
        return None
    value = Fraction(numerator, denominator)
    return {'numerator': str(value.numerator), 'denominator': str(value.denominator)}


def sales(events, transfers):
    totals = defaultdict(lambda: [0, 0])
    fulfilment = Counter()
    for event in events:
        if event['type'] != 'NPC_PURCHASED':
            continue
        payload = event['payload']
        seat = payload['seat']
        turn = event['turn']
        outlet = payload['outlet']
        channel = {'STORE': 'PHYSICAL', 'ONLINE': 'ONLINE'}[outlet['channel']]
        site = outlet.get('siteId')
        amount = transfers[payload['grossTransferSequence']]
        qty = int(payload['qty'])
        if amount['reason'] != 'NPC_PURCHASE' or amount['to'].get('seat') != seat:
            raise ValueError('TELEMETRY_PURCHASE_BINDING')
        totals[(seat, turn, channel, site)][0] += qty
        totals[(seat, turn, channel, site)][1] += int(amount['amountMgc'])
        dispatch = payload['fulfilment']
        if dispatch is not None and dispatch['feeTransferSequence'] is not None:
            fee = transfers[dispatch['feeTransferSequence']]
            if fee['reason'] != 'ONLINE_FULFILMENT' or fee['from'].get('seat') != seat:
                raise ValueError('TELEMETRY_FULFILMENT_BINDING')
            fulfilment[seat] += int(fee['amountMgc'])
    rows = [dict(seatId=seat, turn=turn, channel=channel, canonicalSiteId=site, units=str(units), paidGrossMgc=str(gross))
            for (seat, turn, channel, site), (units, gross) in sorted(
                totals.items(), key=lambda entry: (int(entry[0][0]), int(entry[0][1]), entry[0][2], int(entry[0][3] or 0)))]
    volumes = Counter()
    revenues = Counter()
    for row in rows:
        volumes[row['channel']] += int(row['units'])
        revenues[row['channel']] += int(row['paidGrossMgc'])
    sold = sum(volumes.values())
    return rows, fulfilment, [
        dict(channel=channel, units=str(volumes[channel]), paidGrossMgc=str(revenues[channel]),
             totalUnits=str(sold), share=ratio(volumes[channel], sold))
        for channel in ('PHYSICAL', 'ONLINE')
    ]


def charged_attempts(events, seats):
    collected = {}
    classified = defaultdict(Counter)
    uncharged = defaultdict(Counter)
    for event in events:
        kind, payload = event['type'], event['payload']
        seat = payload.get('seat')
        if kind in ('WAIT_RECEIVED', 'PROTOCOL_VIOLATION', 'RUNTIME_FAILURE'):
            uncharged[seat][(kind, payload.get('reason'))] += 1
        if kind not in ('INTENT_COLLECTED', 'ACTION_ACCEPTED', 'ACTION_REJECTED', 'INTENT_DISCARDED'):
            continue
        key = (event['turn'], seat, payload['intentIndex'])
        if kind == 'INTENT_COLLECTED':
            if key in collected:
                raise ValueError('TELEMETRY_DUPLICATE_INTENT')
            collected[key] = payload['intent']['type']
        else:
            action = collected.pop(key)
            classified[seat][(action, kind, payload.get('code', payload.get('reason')))] += 1
    if collected:
        raise ValueError('TELEMETRY_UNCLASSIFIED_INTENT')
    result = []
    for row in seats:
        seat = row['seatId']
        counts = classified[seat]
        accepted = sum(count for (_, kind, _), count in counts.items() if kind == 'ACTION_ACCEPTED')
        rejected = sum(count for (_, kind, _), count in counts.items() if kind == 'ACTION_REJECTED')
        discarded = sum(count for (_, kind, _), count in counts.items() if kind == 'INTENT_DISCARDED')
        if accepted + rejected + discarded != int(row['attemptsUsed']):
            raise ValueError('TELEMETRY_ATTEMPT_COUNTER_MISMATCH')
        result.append(dict(seatId=seat, accepted=str(accepted), rejected=str(rejected), discarded=str(discarded),
                           classifiedAttemptDenominator=str(accepted + rejected), rejectionRate=ratio(rejected, accepted + rejected),
                           actions=[dict(action=action, disposition=kind, reason=reason, count=str(count))
                                    for (action, kind, reason), count in sorted(counts.items())],
                           unchargedEvents=[dict(event=kind, reason=reason, count=str(count))
                                            for (kind, reason), count in sorted(uncharged[seat].items())]))
    return result


def extract(trace, seats):
    """The caller has checked the digest after independent replay. No replay is performed here."""
    records = [json.loads(line) for line in trace.splitlines() if line.strip()]
    if records[-1]['type'] != 'TRACE_END' or records[-1]['status'] != 'COMPLETED':
        raise ValueError('TELEMETRY_TRACE_END')
    events = [record['event'] for record in records if record['type'] == 'EVENT']
    if events[-1]['type'] != 'MATCH_END':
        raise ValueError('TELEMETRY_MATCH_END')
    marks = {row['seat']: row for row in events[-1]['payload']['finalMarks']}
    wallets = records[-1]['terminalBalances']['npcWallets']
    terminal = []
    for row in seats:
        seat = row['seatId']
        mark = marks[seat]
        cash, salvage = (int(mark[field]) for field in ('cashMgc', 'salvageMgc'))
        if mark['profitMgc'] != row['profitMgc'] or mark['finalMarkMgc'] != row['finalMarkMgc'] or cash + salvage != int(row['finalMarkMgc']):
            raise ValueError('TELEMETRY_TERMINAL_MARK_MISMATCH')
        terminal.append(dict(seatId=seat, cashMgc=str(cash), salvageMgc=str(salvage)))

    transfers = {event['sequence']: event['payload'] for event in events if event['type'] == 'LEDGER_TRANSFER'}
    channel_rows, fulfilment, channel_totals = sales(events, transfers)
    costs = defaultdict(Counter)
    lifecycle = defaultdict(list)
    losses = []
    assigned = Counter()
    filled = Counter()
    for event in events:
        kind, payload, turn = (event[field] for field in ('type', 'payload', 'turn'))
        seat = payload.get('seat')
        if kind in ('BANKRUPTCY', 'RUNTIME_FAILURE'):
            lifecycle[seat].append(dict(turn=turn, event=kind, reason=payload.get('reason'), seizedMgc=payload.get('seizedMgc')))
        if payload.get('reason') in ('BANKRUPTCY_SEIZURE', 'BANKRUPTCY_INVENTORY', 'BANKRUPTCY_WORK_IN_PROGRESS'):
            losses.append(dict(turn=turn, sequence=event['sequence'], event=kind, details=payload))
        if kind == 'CHARGES_APPLIED':
            costs[seat]['storeUpkeepMgc'] += int(payload['storeUpkeepMgc'])
        if kind == 'NPC_DEMAND_DRAWN':
            quantity = sum(int(row['assignedQty']) for row in payload['allocations'])
            assigned[int(turn)] += quantity
        if kind == 'NPC_PURCHASED':
            filled[int(turn)] += int(payload['qty'])
    for transfer in transfers.values():
        field = {'RETAIL_CONSTRUCTION': 'storeConstructionMgc', 'ONLINE_SETUP': 'onlineSetupMgc',
                 'ACTION_FEE': 'paidActionFeesMgc'}.get(transfer['reason'])
        if field:
            costs[transfer['from']['seat']][field] += int(transfer['amountMgc'])

    def demand(begin):
        total = sum(units for turn, units in assigned.items() if turn >= begin)
        sales = sum(units for turn, units in filled.items() if turn >= begin)
        return dict(assignedUnits=str(total), filledUnits=str(sales), fillRate=ratio(sales, total))

    status = {'RUNTIME_FAILURE': 'INACTIVE', 'BANKRUPTCY': 'BANKRUPT'}
    return dict(
        terminal=terminal, attempts=charged_attempts(events, seats),
        lifecycle=dict(seats=[dict(seatId=seat, events=lifecycle[seat],
                                   terminalStatus=status[lifecycle[seat][-1]['event']] if lifecycle[seat] else 'ACTIVE')
                              for seat in (row['seatId'] for row in seats)], lossEvidence=losses),
        retail=dict(sales=channel_rows, channelTotals=channel_totals),
        costs=[dict(seatId=seat, onlineFulfilmentMgc=str(fulfilment[seat]),
                    **{field: str(costs[seat][field]) for field in
                       ('storeConstructionMgc', 'storeUpkeepMgc', 'onlineSetupMgc', 'paidActionFeesMgc')})
               for seat in (row['seatId'] for row in seats)],
        demand=dict(allTurns=demand(1), turns46To60=demand(46), walletCount=str(len(wallets)),
                    terminalWalletSumMgc=str(sum(int(wallet['walletMgc']) for wallet in wallets))),
    )
