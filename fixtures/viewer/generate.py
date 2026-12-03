"""Build synthetic playback evidence and independently fold it into seek vectors."""

import argparse
from copy import deepcopy
from hashlib import sha256
import json
from pathlib import Path


HERE = Path(__file__).resolve().parent
CANDIDATES = HERE.parents[1] / 'tests/schema/fixtures/valid'


def read_candidate(name):
    return json.loads((CANDIDATES / name).read_text(encoding='utf-8'))


RULESET = read_candidate('ruleset--candidate.json')
VERSION = RULESET['schemaVersion']
LAST_TURN = int(RULESET['match']['turns'])
SEAT_COUNT = int(RULESET['match']['seats'])
ROLES = dict.fromkeys(RULESET['production'], '0')
RESOURCES = {'Producer': 'RAW', 'Manufacturer': 'PART', 'Trader': 'GOODS'}
BASELINES = ('Producer', 'Manufacturer', 'Trader', 'Adaptive', 'BuyAndHold')
SINKS = ('FEE', 'FACILITY', 'RECIPE', 'SEIZURE')


def digest(domain, document):
    # The fixture keys and values are ASCII and carry no JSON numbers.
    canonical = json.dumps(document, sort_keys=True, separators=(',', ':')).encode('ascii')
    return sha256(f'AGENTCAPITAL_{domain}_V1'.encode('ascii') + b'\0' + canonical).hexdigest()


def synthetic_bytes(label):
    return sha256(f'viewer-fixture:{label}'.encode('ascii')).hexdigest()


def genesis():
    starting = RULESET['match']['startingCashMgc']
    pools = RULESET['genesis']['pools']
    treasury = RULESET['genesis']['npcTreasuryMgc']
    seat = dict(status='ACTIVE', cashMgc=starting, inventory=dict.fromkeys(RESOURCES.values(), '0'),
                activeFacilities=ROLES.copy(), pendingFacilities=ROLES.copy(), jobs=[],
                attemptsUsed='0', protocolViolations='0', matchAgentBytes='0', pendingIntents=[],
                waitReceived=False, turnCounters=dict(capacityUsed=ROLES.copy(), economicIntents='0',
                                                       infoRequests='0', agentMessages='0', agentBytes='0'))
    return dict(schemaVersion=VERSION, turn='0', tierId='0', priorityBaseSeat='0', phase='GENESIS',
                nextJobId='1',
                expectedSupplyMgc=str(SEAT_COUNT * int(starting) + int(treasury) +
                                      sum(int(pool['reserveMgc']) for pool in pools.values())),
                pools=pools, npcTreasuryMgc=treasury, seats=[deepcopy(seat) for _ in range(SEAT_COUNT)],
                sinks=dict.fromkeys(SINKS, '0'), regime=None, demand=None, reservations=[],
                shockNotices=[], previousNpcResult=None)


def ownership():
    seats = [dict(kind='0', seatId='0', participantId='1', slot='0', submissionSeq='1',
                  artifactSha256=synthetic_bytes('participant-artifact'), agentSeed=synthetic_bytes('agent-0'))]
    for seat, name in enumerate(BASELINES, start=1):
        seats.append(dict(kind='1', seatId=str(seat), participantId='0', slot='0', baselineId=name,
                          artifactSha256=synthetic_bytes(f'artifact-{name}'),
                          agentSeed=synthetic_bytes(f'agent-{seat}'), baselineSeed=synthetic_bytes(f'baseline-{name}')))
    return seats


def authored_events(state):
    events, updates = [], []
    agent = dict(kind='AGENT', seat='0')
    part_pool = dict(kind='POOL', pool='PART')
    cash = int(state['seats'][0]['cashMgc'])
    attempts = 0
    reserves = state['pools']['PART']
    raw_qty = int(state['pools']['RAW']['reserveQty'])
    budget = int(RULESET['attemptBudgets']['Constrained'])
    action_fee = int(RULESET['actionFeeMgc'])

    def emit(kind, **payload):
        event = dict(schemaVersion=VERSION, turn=str(turn), sequence=str(len(events) + 1),
                     type=kind, payload=payload)
        events.append(event)
        return event['sequence']

    def update(sequence):
        updates.append(dict(sequence=sequence, seat='0', cashMgc=str(cash), attemptsUsed=str(attempts)))

    def transfer(source, destination, amount, reason):
        nonlocal cash
        sequence = emit('LEDGER_TRANSFER', **{'from': source, 'to': destination}, amountMgc=str(amount), reason=reason)
        cash += amount if destination == agent else -amount
        update(sequence)

    trader = RULESET['production']['Trader']
    job = dict(id='1', owner='0', role='Trader', quantity='5', inputsConsumed=dict(RAW='0', PART='10'),
               gcSpentMgc='75000', startTurn='2', completionTurn='4')
    # Amounts, outputs and charges are worked vectors for candidate v0.8 (see README).
    buys = {1: [(1400000, 37)], 2: [(1400000, 35)], 3: [(1400000, 34), (1400000, 32), (1400000, 31)],
            4: [(1400000, 29)], 5: [(1028799, 21)]}
    holding = {1: 14800, 2: 24800, 3: 63600, 4: 77000}
    demand = RULESET['npc']['demand']['LOW']
    ask = demand['minCapMgc']

    for turn in range(1, LAST_TURN + 1):
        intents = []
        if turn == 1:
            emit('MATCH_START', genesisStateSha256=digest('STATE', state))
            intents.append(dict(type='produce', role=job['role'], qty=job['quantity']))
            intents.append(dict(type='build', role='Trader'))
        if turn == 2:
            emit('FACILITY_ACTIVATED', seat='0', role='Trader')
            intents.append(dict(type='produce', role='Trader', qty=job['quantity']))
        if turn == 4:
            emit('JOB_COMPLETED', job=job)

        if turn in (1, 6, 7, 8, 9, 10, 11, 12):
            direction = 'INJECT' if turn == 12 else 'DRAIN'
            requested = raw_qty * int(RULESET['shock']['maxMagnitudePct']) // 100
            if direction == 'DRAIN':
                new_qty = max(int(RULESET['shock']['minDrainReserveQty']), raw_qty - requested)
            else:
                ceiling = int(RULESET['amm']['pools']['RAW']['maxReserveQty'])
                new_qty = min(ceiling, raw_qty + requested)
            emit('SHOCK_APPLIED', direction=direction, requestedQty=str(requested), realizedQty=str(abs(new_qty - raw_qty)),
                 previousReserveQty=str(raw_qty), newReserveQty=str(new_qty))
            raw_qty = new_qty

        emit('REGIME_UPDATED', regime='LOW')
        emit('DEMAND_DRAWN', qty=demand['minQty'], capMgc=demand['minCapMgc'])
        for amount, out in buys.get(turn, []):
            intents.append(dict(type='swap', pool='PART', direction='buy', amountIn=str(amount), minOut=str(out)))
        if turn == 4:
            intents.append(dict(type='offer_goods', qty='5', askMgc=ask))
        for index, intent in enumerate(intents):
            attempts += 1
            update(emit('INTENT_COLLECTED', seat='0', intentIndex=str(index), intent=intent,
                        attemptsUsed=str(attempts), attemptsRemaining=str(budget - attempts)))
        for index, intent in enumerate(intents):
            fields = dict(seat='0', intentIndex=str(index))
            transfer(agent, dict(kind='FEE'), action_fee, 'ACTION_FEE')
            if intent['type'] == 'build':
                transfer(agent, dict(kind='FACILITY'), int(trader['facilityCostMgc']), 'FACILITY_COST')
                emit('FACILITY_BUILT', **fields, role='Trader')
            elif intent['type'] == 'produce':
                if turn == 1:
                    emit('ACTION_REJECTED', **fields, code='NO_FACILITY')
                    continue
                transfer(agent, dict(kind='RECIPE'), int(job['gcSpentMgc']), 'RECIPE_FEE')
                emit('JOB_STARTED', **fields, job=job)
            elif intent['type'] == 'swap':
                amount, out = int(intent['amountIn']), int(intent['minOut'])
                new_reserves = dict(reserveQty=str(int(reserves['reserveQty']) - out),
                                    reserveMgc=str(int(reserves['reserveMgc']) + amount))
                transfer(agent, part_pool, amount, 'SWAP')
                emit('SWAP_EXECUTED', **fields, pool='PART', direction='buy', amountIn=str(amount),
                     amountOut=str(out), previousReserves=reserves, newReserves=new_reserves)
                reserves = new_reserves
            else:
                emit('OFFER_RESERVED', **fields, qty=intent['qty'], askMgc=ask)
            emit('ACTION_ACCEPTED', **fields)

        if turn == 4:
            sale = dict(seat='0', intentIndex=str(len(intents) - 1))
            transfer(dict(kind='NPC'), agent, 210000, 'GOODS_FILL')
            emit('GOODS_FILLED', **sale, qty='3', askMgc=ask, paidMgc='210000')
            emit('RESERVATION_RELEASED', **sale, qty='2')
        if turn in holding:
            upkeep = 0 if turn == 1 else int(trader['upkeepMgc'])
            transfer(agent, dict(kind='FEE'), upkeep + holding[turn], 'MANDATORY_CHARGES')
            emit('CHARGES_APPLIED', seat='0', upkeepMgc=str(upkeep), holdingMgc=str(holding[turn]))
        if turn == 5:
            assert cash == 1
            transfer(agent, dict(kind='SEIZURE'), 1, 'BANKRUPTCY_SEIZURE')
            emit('BANKRUPTCY', seat='0', seizedMgc='1')
            emit('RESOURCE_DESTROYED', seat='0', resource='PART', qty='209', reason='BANKRUPTCY_INVENTORY')
            emit('RESOURCE_DESTROYED', seat='0', resource='GOODS', qty='2', reason='BANKRUPTCY_INVENTORY')

    starting = RULESET['match']['startingCashMgc']
    marks = [dict(seat='0', cashMgc='0', salvageMgc='0', finalMarkMgc='0', profitMgc=f'-{starting}')]
    marks += [dict(seat=str(index), cashMgc=starting, salvageMgc='0', finalMarkMgc=starting, profitMgc='0')
              for index in range(1, SEAT_COUNT)]
    emit('MATCH_END', finalMarks=marks)
    return events, updates


def make_replay():
    state, seats = genesis(), ownership()
    events, updates = authored_events(state)
    runtime = read_candidate('runtime-configuration--versioned.json')
    report = read_candidate('calibration-report--not-run.json')
    ruleset_digest = digest('RULESET', RULESET)
    dev, heldout = [read_candidate(f'calibration-seed-set--{name}.json') for name in ('numeric-order', 'held-out')]
    seed_sets = [dict(calibrationSuiteId=seed_set['calibrationSuiteId'], calibrationEpoch=seed_set['calibrationEpoch'],
                      seedSetSha256=digest('CALIBRATION_SEED_SET', seed_set)) for seed_set in (dev, heldout)]
    report.update(rulesetSha256=ruleset_digest, runtimeConfiguration=runtime,
                  baselineArtifactSha256=[seat['artifactSha256'] for seat in seats[1:]],
                  calibrationBaselines=[dict(baselineId='IDLE', artifactSha256=synthetic_bytes('artifact-IDLE'))],
                  devEpoch=dev['calibrationEpoch'], heldoutEpoch=heldout['calibrationEpoch'],
                  devSeedSetSha256=seed_sets[0]['seedSetSha256'], heldoutSeedSetSha256=seed_sets[1]['seedSetSha256'],
                  seedSetSha256=seed_sets)
    manifest = dict(schemaVersion=VERSION, seasonId='1', stage='0', scenarioIndex='0', tierId=state['tierId'],
                    matchIndex='0', attempt='1', priorityBaseSeat=state['priorityBaseSeat'], seats=seats,
                    scenarioSeed=synthetic_bytes('scenario'), matchSeed=synthetic_bytes('match'),
                    rulesetSha256=ruleset_digest, runtimeConfigurationSha256=digest('RUNTIME_CONFIGURATION', runtime),
                    genesisStateSha256=digest('STATE', state))
    # SPEC-GAP: The transition status enum has no value for an unchecked trace.
    verification = dict(schemaVersion=VERSION, ruleset=report['overallResult'], mode='EXHIBITION',
                        evidence='INCOMPLETE', commitment='COMMITMENT_UNVERIFIED', transitions='VERIFICATION_FAILED',
                        execution='EXECUTION_NOT_VERIFIED', validity='NOT_INVALIDATED',
                        failedChecks=['Synthetic playback omits observations, Turn state digests and chain evidence.'],
                        trustedFacts=['Event stream and identifiers authored for the playback fixture.'])
    return dict(schemaVersion=VERSION, matchManifest=manifest, initialState=state, events=events, seatOwnership=seats,
                financialUpdates=updates, calibrationReportSha256=digest('CALIBRATION_REPORT', report),
                verification=verification), report


def playback_vectors(replay):
    genesis_state = replay['initialState']
    seat_fields = ('cashMgc', 'attemptsUsed', 'status', 'activeFacilities', 'pendingFacilities', 'inventory', 'jobs')
    state = {key: deepcopy(genesis_state[key]) for key in ('pools', 'npcTreasuryMgc', 'sinks', 'nextJobId')}
    # SPEC-GAP: Seek output has no wire schema. Keep recorded shock rows in sequence order and derive
    # the next id only from genesis and committed JOB_STARTED ids.
    state.update(sales=[], shocks=[], finalMarks=None, seats=[dict(seatId=str(index), **{key: deepcopy(seat[key]) for key in seat_fields})
                                                 for index, seat in enumerate(genesis_state['seats'])])
    for key in ('schemaVersion', 'seatOwnership', 'verification', 'calibrationReportSha256'):
        state[key] = replay[key]

    def adjust(record, field, delta):
        record[field] = str(int(record[field]) + delta)
        assert int(record[field]) >= 0

    def apply(event):
        kind, payload = event['type'], event['payload']
        job = payload.get('job', {})
        seat_id = payload.get('seat', job.get('owner'))
        seat = state['seats'][int(seat_id)] if seat_id is not None else None
        if kind == 'FACILITY_BUILT':
            adjust(seat['pendingFacilities'], payload['role'], 1)
        elif kind == 'FACILITY_ACTIVATED':
            adjust(seat['pendingFacilities'], payload['role'], -1)
            adjust(seat['activeFacilities'], payload['role'], 1)
        elif kind == 'JOB_STARTED':
            assert job['id'] == state['nextJobId']
            state['nextJobId'] = str(int(job['id']) + 1)
            seat['jobs'].append(job)
            for resource, qty in job['inputsConsumed'].items():
                adjust(seat['inventory'], resource, -int(qty))
        elif kind == 'JOB_COMPLETED':
            seat['jobs'].remove(job)
            adjust(seat['inventory'], RESOURCES[job['role']], int(job['quantity']))
        elif kind == 'SWAP_EXECUTED':
            buying = payload['direction'] == 'buy'
            qty = int(payload['amountOut'] if buying else payload['amountIn'])
            adjust(seat['inventory'], payload['pool'], qty if buying else -qty)
            state['pools'][payload['pool']] = payload['newReserves']
        elif kind == 'SHOCK_APPLIED':
            state['pools']['RAW']['reserveQty'] = payload['newReserveQty']
            state['shocks'].append(dict(sequence=event['sequence'], turn=event['turn'], **payload))
        elif kind == 'GOODS_FILLED':
            adjust(seat['inventory'], 'GOODS', -int(payload['qty']))
            state['sales'].append(dict(sequence=event['sequence'], turn=event['turn'], **payload))
        elif kind == 'LEDGER_TRANSFER':
            for endpoint, sign in (('from', -1), ('to', 1)):
                account = payload[endpoint]['kind']
                amount = sign * int(payload['amountMgc'])
                if account == 'NPC':
                    adjust(state, 'npcTreasuryMgc', amount)
                elif account in SINKS:
                    adjust(state['sinks'], account, amount)
        elif kind == 'BANKRUPTCY':
            seat.update(status='BANKRUPT', activeFacilities=ROLES.copy(), pendingFacilities=ROLES.copy(), jobs=[])
        elif kind == 'RESOURCE_DESTROYED':
            adjust(seat['inventory'], payload['resource'], -int(payload['qty']))
        elif kind == 'MATCH_END':
            state['finalMarks'] = payload['finalMarks']

    snapshots = {'0': deepcopy(dict(state, turn='0'))}
    financial = {row['sequence']: row for row in replay['financialUpdates']}
    events = replay['events']
    for index, event in enumerate(events):
        apply(event)
        row = financial.get(event['sequence'])
        if row is not None:
            state['seats'][int(row['seat'])].update(cashMgc=row['cashMgc'], attemptsUsed=row['attemptsUsed'])
        turn = event['turn']
        if turn in ('1', '2', '3', '4', '5', '10', '11', '12', str(LAST_TURN)):
            if index + 1 == len(events) or events[index + 1]['turn'] != turn:
                assert sum(int(pool['reserveMgc']) for pool in state['pools'].values()) + sum(
                    int(seat['cashMgc']) for seat in state['seats']) + sum(map(int, state['sinks'].values())) + int(
                    state['npcTreasuryMgc']) == int(genesis_state['expectedSupplyMgc'])
                snapshots[turn] = deepcopy(dict(state, turn=turn))
    return dict(schemaVersion=VERSION, rulesetVersion=VERSION, snapshots=snapshots)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true', help='Compare regenerated bytes with the checked-in fixtures.')
    args = parser.parse_args()
    replay, report = make_replay()
    built = next(event for event in replay['events'] if event['type'] == 'FACILITY_BUILT')
    activated = next(event for event in replay['events'] if event['type'] == 'FACILITY_ACTIVATED')
    event_after_activation = replay['events'][int(activated['sequence'])]
    negative_cases = dict(schemaVersion=VERSION, rulesetVersion=VERSION, cases=[
        dict(sequence=built['sequence'], payload=dict(seat='6'), expectedCode='UNKNOWN_SEAT'),
        dict(sequence=event_after_activation['sequence'], turn='1', expectedCode='NON_MONOTONIC_TURN'),
    ])
    documents = {
        'replay.json': replay,
        'calibration-report.json': report,
        'snapshots.json': playback_vectors(replay),
        'negative-cases.json': negative_cases,
    }
    for name, document in documents.items():
        path = HERE / name
        contents = (json.dumps(document, indent=2) + '\n').encode('utf-8')
        if args.check:
            if path.read_bytes() != contents:
                raise SystemExit(f'{name}: regenerated bytes differ')
            print(f'PASS {name}')
        else:
            path.write_bytes(contents)
