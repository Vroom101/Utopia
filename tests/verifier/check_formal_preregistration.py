"""Independent, read-only offline-cal-2 preregistration check for Stage 2."""

from collections import Counter
from functools import lru_cache
from hashlib import sha256
from itertools import product
import json
from pathlib import Path
from struct import unpack_from
import sys


ROOT = Path(__file__).resolve().parents[3]
REPO = ROOT / 'ETHWorld'
REVIEW = ROOT / 'reports/owner_review'
LOGS = ROOT / 'logs/owner_review'
PLAN = '9d690106c34b9f1aec2d513df1e77278b098471c538d3947ea7170f06bc3097c'
ARM = '43c2456f181a0c080a58dd87de92c4a5fab4852f3f563bf4d77f37a6ecdb0558'
NATIVE = '27c67feaaa15435a0127be4f1bba1a8199c8664ad7a9dfa6849f4bdab786643b'
KEY_VECTOR = '993747e8bbd3ad2176b50d7b861e0e0cf91befe561504d5ada2306f093022bfb'
RULESET = 'be40ebe16b9adff3fba42a3f1861b07dfd0754813a476b0c83f0197fa87e1efb'
RUNTIME = 'ab1dbe812cbcb7e25dcfe244889bc832eb56a622e77642db88824e0eceb4a93f'
SLOTS = ('idle', 'buy_and_hold', 'producer', 'manufacturer', 'trader', 'adaptive')
MASK = (1 << 64) - 1
ROT = (0, 1, 62, 28, 27, 36, 44, 6, 55, 20, 3, 10, 43, 25, 39, 41, 45, 15, 21, 8, 18, 2, 61, 56, 14)
ROUND = (
    0x1, 0x8082, 0x800000000000808a, 0x8000000080008000, 0x808b, 0x80000001,
    0x8000000080008081, 0x8000000000008009, 0x8a, 0x88, 0x80008009, 0x8000000a,
    0x8000808b, 0x800000000000008b, 0x8000000000008089, 0x8000000000008003,
    0x8000000000008002, 0x8000000000000080, 0x800a, 0x800000008000000a,
    0x8000000080008081, 0x8000000000008080, 0x80000001, 0x8000000080008008,
)


def equal(label, computed, accepted):
    if computed != accepted:
        if isinstance(computed, dict) and isinstance(accepted, dict) and computed.keys() == accepted.keys():
            for key in computed:
                equal(f'{label}.{key}', computed[key], accepted[key])
        if isinstance(computed, list) and isinstance(accepted, list) and len(computed) == len(accepted):
            for i, (actual, expected) in enumerate(zip(computed, accepted)):
                equal(f'{label}[{i}]', actual, expected)
        raise ValueError(f'{label}: computed={computed!r}; accepted={accepted!r}')


def identity(label, computed, accepted):
    equal(label, computed, accepted)
    print(f'{label}\t{computed}\t{accepted}')


def raw(data):
    return sha256(data).hexdigest()


def load(data):
    def unique(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError(f'duplicate JSON key {key!r}')
            result[key] = value
        return result
    return json.loads(data.decode('utf-8'), object_pairs_hook=unique)


def canonical(value):
    # RFC 8785 subset for these documents: ASCII keys and strings, safe integers,
    # booleans and null. Reject types that would require a different serializer.
    def validate(item):
        if isinstance(item, dict):
            for key, member in item.items():
                validate(key)
                validate(member)
        elif isinstance(item, list):
            for member in item:
                validate(member)
        elif isinstance(item, str) and item.isascii():
            return
        elif item is None or isinstance(item, int) and abs(item) < (1 << 53):
            return
        else:
            raise ValueError(f'outside canonical document subset: {item!r}')
    validate(value)
    return json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(',', ':')).encode('ascii')


def domain(name):
    return f'AGENTCAPITAL_{name}_V1'.encode('ascii')


def typed(name, value):
    return raw(domain(name) + b'\0' + canonical(value))


def rotate(word, count):
    return ((word << count) | (word >> (64 - count))) & MASK


def keccak(data):
    """Keccak-f[1600], rate 136 bytes, legacy Keccak padding (FIPS 202 permutation)."""
    rate = 136
    padded = bytearray(data) + b'\x01'
    padded.extend(bytes(-len(padded) % rate))
    padded[-1] |= 0x80
    state = [0] * 25
    for cursor in range(0, len(padded), rate):
        for lane, word in enumerate(unpack_from('<17Q', padded, cursor)):
            state[lane] ^= word
        for constant in ROUND:
            parity = [state[x] ^ state[x+5] ^ state[x+10] ^ state[x+15] ^ state[x+20] for x in range(5)]
            correction = [parity[(x-1) % 5] ^ rotate(parity[(x+1) % 5], 1) for x in range(5)]
            permuted = [0] * 25
            for j in range(25):
                x, y = j % 5, j // 5
                permuted[y + 5 * ((2*x + 3*y) % 5)] = rotate(state[j] ^ correction[x], ROT[j])
            for j in range(25):
                x, row = j % 5, j - j % 5
                state[j] = permuted[j] ^ (~permuted[row+(x+1) % 5] & permuted[row+(x+2) % 5])
            state[0] ^= constant
    return b''.join(word.to_bytes(8, 'little') for word in state[:4])


@lru_cache(maxsize=8)
def seed_domain(name):
    return keccak(domain(name))


def seed(name, *args):
    return keccak(seed_domain(name) + b''.join(v.to_bytes(32, 'big') if isinstance(v, int) else v for v in args))


def priority(scenario):
    limit = (1 << 256) // 6 * 6
    for index in range(1 << 32):
        draw = int.from_bytes(seed('RNG', scenario, 19, 0, index), 'big')
        if draw < limit:
            return draw % 6
    raise ValueError('Stream 19 exhausted its draw cursor')


def safe_path(name):
    if any(segment in ('', '.', '..') for segment in name.split('/')) or any(c in name for c in '\\:\0'):
        raise ValueError(f'invalid archived path {name!r}')
    return REPO / name


def validate_policies(register):
    image = LOGS / f'native-policy-{NATIVE}.exe'
    identity('native image raw SHA-256', raw(image.read_bytes()), NATIVE)
    shared = register['sharedNativeExecutable']
    equal('registered native image', (Path(shared['retainedPath']), shared['bytes'], shared['sha256']),
          (image, image.stat().st_size, NATIVE))
    for name, path, pinned in (
        ('cargoLock', REPO / 'Cargo.lock', '6286e6fc5f8c1791983896842b010c3de71efe4bb217f161980534727b11734d'),
        ('policySourceArchive', LOGS / 'native-policy-source.acar', '638f55a80ae149c11fc1501be4afb9993ffcfb4c609c57f3e47113a8eeb27e05'),
        ('policyBuildInputs', LOGS / 'native-agent-build-inputs.json', '3f7a4ffb09cd87594d99d7a115654a0cacd610dbc73994597ca5cc590506cf2d'),
    ):
        equal(f'{name} path', Path(register[name]['path']), path)
        identity(name, raw(path.read_bytes()), pinned)
        equal(f'{name} registered digest', register[name]['sha256'], pinned)
    listing_bytes = (LOGS / 'native-agent-build-inputs.json').read_bytes()
    listing = load(listing_bytes)
    equal('canonical build listing', canonical(listing), listing_bytes)
    equal('build listing count', len(listing), register['policyBuildInputs']['rows'])
    names = [row['path'] for row in listing]
    equal('build listing ordering', names, sorted(set(names), key=str.encode))
    for row in listing:
        equal(row['path'], raw(safe_path(row['path']).read_bytes()), row['sha256'])
    archive = (LOGS / 'native-policy-source.acar').read_bytes()
    equal('source magic', archive[:5], b'ACAR1')
    count = int.from_bytes(archive[5:9], 'big')
    equal('source entry count', count, register['policySourceArchive']['entries'])
    pos, names = 9, []
    for _ in range(count):
        size, = unpack_from('>H', archive, pos)
        name = archive[pos+2:pos+2+size].decode('utf-8')
        _, size = unpack_from('>BQ', archive, pos+2+size)
        pos += 2 + len(name.encode('utf-8')) + 9
        equal(name, raw(safe_path(name).read_bytes()), raw(archive[pos:pos+size]))
        pos += size
        names.append(name)
    equal('source archive extent and order', (pos, names), (len(archive), sorted(set(names), key=str.encode)))
    lineup = {'lineupId': 'ordinary', 'slots': list(SLOTS)}
    equal('registered lineup', register['lineup'], lineup)
    equal('registered policy count', len(register['policies']), 6)
    environment = 'AGENTCAPITAL_CAL_POLICY'
    dispatch = 'NATIVE_EXECUTABLE_ENV_SELECT_V1'
    policies = {}
    for slot, (selector, entry) in enumerate(zip(SLOTS, register['policies'])):
        source = ROOT / 'logs/3B/handoff' / f'{selector}.config.json'
        config_bytes = source.read_bytes()
        config = load(config_bytes)
        equal(f'{selector} configuration path', Path(entry['configurationSource']), source)
        equal(f'{selector} configuration bytes', canonical(entry['configuration']), config_bytes)
        equal(f'{selector} configuration binding',
              [config[k] for k in ('policyId', 'calibrationRole', 'configVersion', 'dispatchMechanism', 'selectorEnvironment', 'selectorValue', 'rulesetSha256')],
              [selector, selector.upper(), 'w3-dev-2', dispatch, environment, selector, RULESET])
        equal(f'{selector} historical probe bytes', (LOGS / f'config-{selector}.log').read_bytes().splitlines()[2], config_bytes)
        identity(f'{selector} configuration', raw(config_bytes), entry['policy']['configurationSha256'])
        provenance = dict(sourceAvailability='SUPPLIED', sourceArtifactSha256=register['policySourceArchive']['sha256'],
                          cargoLockSha256=register['cargoLock']['sha256'], compilerVersion='rustc-1.100.0-0ef1bc386',
                          compilationTarget='x86_64-pc-windows-gnu', buildProfile='release',
                          buildInputsSha256=register['policyBuildInputs']['sha256'])
        policy = dict(policyId=selector, calibrationRole=selector.upper(), configVersion='w3-dev-2',
                      configurationSha256=raw(config_bytes), dispatchMechanism=dispatch, executableSha256=NATIVE,
                      provenance=provenance, schemaRevision='offline-cal-2', selectorValue=selector)
        equal(f'{selector} policy', policy, entry['policy'])
        equal(f'{selector} slot', slot, entry['rotationZeroSlot'])
        equal(f'{selector} launch', dict(path=shared['retainedPath'], args=[], selectorEnv=environment,
              selectorValue=selector, protocol='production retail 0.9', freshProcessPerSeatPerAttempt=True), entry['launch'])
        identity(f'{selector} policy', typed('OFFLINE_CAL_POLICY', policy), entry['policyIdentitySha256'])
        identity(f'{selector} policy source', typed('WAVE3_POLICY_SOURCE', dict(
            entrypoint='crates/native-agent/src/bin/native-policy.rs', selectorValue=selector,
            sourceArtifactSha256=provenance['sourceArtifactSha256'])), entry['policySourceIdentitySha256'])
        policies[selector] = policy
    return lineup, policies


def run():
    equal('Keccak-256 empty input', keccak(b'').hex(), 'c5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470')
    for filename, pinned in (
        ('FORMAL_DEV_SCHEDULE_MANIFEST.json', '3d9731a8613095dce446054c7e39d40c203948e55c71268eacabccf666696a11'),
        ('FORMAL_DEV_POLICY_IDENTITY_REGISTER.json', 'd6ee0f79c064394b53826f4badb08f4bec52bf8194d109c72c090a6a517e70d1'),
    ):
        identity(filename, raw((REVIEW / filename).read_bytes()), pinned)
    schedule = load((REVIEW / 'FORMAL_DEV_SCHEDULE_MANIFEST.json').read_bytes())
    register = load((REVIEW / 'FORMAL_DEV_POLICY_IDENTITY_REGISTER.json').read_bytes())
    lineup, policies = validate_policies(register)
    rules_path = REPO / 'fixtures/golden/retail/ruleset-0.9.p20.json'
    equal('Ruleset path', Path(schedule['primaryRulesetFile']), rules_path)
    rules_bytes = rules_path.read_bytes()
    rules = load(rules_bytes)
    identity('Ruleset raw', raw(rules_bytes), schedule['rulesetRawSha256'])
    identity('Ruleset typed', typed('RULESET', rules), RULESET)
    runtime = rules['runtime']
    equal('runtime document', runtime, schedule['runtime'])
    identity('runtime raw canonical', raw(canonical(runtime)), schedule['runtimeCanonicalRawSha256'])
    identity('runtime typed', typed('RUNTIME_CONFIGURATION', runtime), RUNTIME)
    equal('registered typed runtime', schedule['runtimeTypedSha256'], RUNTIME)
    treatment = 'CANONICAL_STREAM_19'
    plan = dict(arms=[dict(armId='ordinary', lineupId='ordinary', treatment=treatment)], epoch='777001',
                lineups=[lineup], matchSelection=None, policies=[policies[name] for name in sorted(policies)],
                purpose='FORMAL_DEVELOPMENT', rulesetSha256=RULESET, runtimeConfigurationSha256=RUNTIME,
                scenarioCount='24', schemaRevision='offline-cal-2', stage='2', suiteId='CAL_DEV_STAGE2_V1')
    equal('embedded plan', plan, schedule['plan'])
    plan_path = LOGS / 'formal-development-plan.canonical.json'
    equal('wire plan path', Path(schedule['canonicalPlanFile']), plan_path)
    equal('wire plan bytes', load(plan_path.read_bytes()), plan)
    equal('wire canonical encoding', canonical(plan), plan_path.read_bytes())
    identity('plan raw', raw(canonical(plan)), schedule['canonicalPlanRawSha256'])
    identity('plan typed', typed('OFFLINE_CAL_PLAN', plan), PLAN)
    equal('registered plan digest', schedule['planTypedSha256'], PLAN)
    identity('arm root', raw(domain('OFFLINE_CAL_ARM') + b'\0' + bytes.fromhex(PLAN) + b'\x00\x08ordinary'), ARM)
    equal('registered arm root', schedule['armRootSha256'], ARM)
    identity('epoch', plan['epoch'], '777001')
    master = seed('CAL_DEV', int(plan['epoch']))
    identity('development master', master.hex(), schedule['developmentMasterSeed'])
    equal('priority treatment', schedule['priority'], dict(treatment=treatment, stream='19', turn='0', min='0', max='5',
          turnOrder='(priorityBaseSeat + turn - 1 + position) mod 6'))
    scenarios = [(seed('SCENARIO', master, 2, index)) for index in range(24)]
    bases = [priority(scenario) for scenario in scenarios]
    equal('Scenario index order', schedule['scenarioIndicesOrdered'], list(map(str, range(24))))
    equal('Scenario bindings', [dict(scenarioIndex=str(i), scenarioSeed=s.hex(), priorityBaseSeat=str(bases[i]))
                               for i, s in enumerate(scenarios)], schedule['scenariosOrdered'])
    print('Stream 19 bases (Scenario order)\t' + ','.join(map(str, bases)))
    tiers = ('Constrained', 'Standard', 'Expanded')
    budgets = tuple(rules['attemptBudgets'][name] for name in tiers)
    equal('Tier budgets', budgets, ('50', '100', '180'))
    equal('Tier bindings', [dict(tierId=str(i), name=name, toolAttemptBudget=budgets[i]) for i, name in enumerate(tiers)], schedule['tiers'])
    equal('rotation order', schedule['rotationsOrdered'], list(map(str, range(6))))
    vector, rows, per_tier, per_policy_tier_seat = [], [], Counter(), Counter()
    equal('Match count', len(schedule['matchesOrdered']), 432)
    for scenario, tier, rotation in product(range(24), range(3), range(6)):
        index = (scenario * 3 + tier) * 6 + rotation
        actual = schedule['matchesOrdered'][index]
        match_seed = seed('MATCH', scenarios[scenario], tier, index)
        evidence_id = raw(domain('OFFLINE_CAL_MATCH_ID') + b'\0' + bytes.fromhex(ARM) + b'\x02' + index.to_bytes(4, 'big'))
        key = dict(armId='ordinary', stage='2', scenarioIndex=str(scenario), tierId=str(tier),
                   rotation=str(rotation), matchIndex=str(index))
        vector.append('|'.join(key.values()) + '\n')
        row_common = dict(key, planSha256=PLAN, armRootSha256=ARM, matchEvidenceId=evidence_id)
        seats = []
        for seat in range(6):
            slot = (seat - rotation) % 6
            name = SLOTS[slot]
            policy = policies[name]
            seat_row = dict(seatId=str(seat), lineupSlot=str(slot), policyId=name,
                            policyIdentitySha256=typed('OFFLINE_CAL_POLICY', policy), calibrationRole=policy['calibrationRole'])
            seats.append(dict(seat_row, executableSha256=NATIVE, agentSeed=seed('AGENT_SEED', match_seed, seat).hex()))
            rows.append(dict(row_common, **seat_row, acceptedAttempt=None, profitMgc=None, cashMgc=None,
                             finalMarkMgc=None, salvageMgc=None, attemptsUsed=None))
            per_policy_tier_seat[name, tier, seat] += 1
        manifest = dict(key, planSha256=PLAN, armRootSha256=ARM, suiteId=plan['suiteId'],
                        schemaRevision='offline-cal-2', priorityTreatment=treatment, priorityBaseSeat=str(bases[scenario]),
                        scenarioSeed=scenarios[scenario].hex(), matchSeed=match_seed.hex(), rulesetSha256=RULESET,
                        runtimeConfigurationSha256=RUNTIME, genesisStateSha256=actual['genesisStateSha256'], seats=seats)
        attempt = dict(manifest, attempt='1')
        expected = dict(manifest, matchEvidenceId=evidence_id, toolAttemptBudget=budgets[tier],
                        attemptOneManifestRawSha256=raw(canonical(attempt)),
                        attemptOneManifestTypedSha256=typed('OFFLINE_CAL_MATCH_MANIFEST', attempt))
        equal(f'Match {index}', expected, actual)
        per_tier[tier] += 1
    identity('ASCII key vector SHA-256', raw(''.join(vector).encode('ascii')), KEY_VECTOR)
    equal('registered key digest', schedule['matchKeyVectorRawSha256'], KEY_VECTOR)
    equal('expected Seat ledger', rows, schedule['expectedSeatResultRowsOrdered'])
    identity('unique logical Matches', len(set(vector)), 432)
    identity('unique Seat rows', len({(row['matchEvidenceId'], row['seatId']) for row in rows}), 2592)
    identity('Matches by Tier', dict(per_tier), dict.fromkeys(range(3), 144))
    equal('all policy/Tier/Seat cells', per_policy_tier_seat, dict.fromkeys(product(SLOTS, range(3), range(6)), 24))
    identity('populated policy/Tier/Seat cells', len(per_policy_tier_seat), 108)
    identity('rows per cell', sorted(set(per_policy_tier_seat.values())), [24])
    equal('declared inventory', schedule['inventory'], dict(expectedLogicalMatches=432, expectedSeatRows=2592,
          expectedPerTierMatches=144, expectedPerPolicyTierSeatRows=24, observedFormalMatches=0))
    print('PREREGISTRATION_REVALIDATED')


if __name__ == '__main__':
    try:
        run()
    except (ValueError, OSError, KeyError) as error:
        print(f'PREREGISTRATION_CHECK_FAILED: {error}', file=sys.stderr)
        sys.exit(1)
