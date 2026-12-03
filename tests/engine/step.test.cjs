const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const { test } = require('node:test');
const { ruleset, cases: fixtures } = require('../../fixtures/engine/cases.json');
const { sha256Json } = require('../../fixtures/golden/domains.json');
const stateVector = sha256Json.find(({ name }) => name === 'STATE');

const cases = [
  'gc-conservation', 'amm-swap', 'production-completion', 'bankruptcy',
  'mandatory-charges', 'tool-budget', 'cyclic-priority', 'final-salvage', 'final-calibrated-idle',
  'deterministic-replay',
  'replay-successor', 'multi-seat-charges',
  ...Array.from({ length: 5 }, (_, cursor) => `failure-at-cursor-${cursor}`),
  'match-bytes-at-limit', 'match-bytes-over-limit',
  'message-count-at-limit', 'message-count-over-limit',
  'message-bytes-at-limit', 'message-bytes-over-limit',
  'turn-bytes-at-limit', 'turn-bytes-over-limit',
  'reservation-overlap', 'reservation-above-cap', 'reservation-treasury',
  'shock-drain-clamped', 'shock-inject-clamped',
  'shock-drain-at-floor', 'shock-inject-at-ceiling',
  'shock-drain-below-floor', 'shock-drain-at-amm-minimum', 'shock-inject-above-ceiling',
  'shock-drain-unclamped', 'shock-inject-unclamped',
  'job-id-allocation', 'job-id-completion', 'job-id-bankruptcy', 'job-id-after-bankruptcy',
  'job-id-at-max', 'job-id-overflow',
];

function at(value, path) {
  return path.reduce((parent, key) => Number(key) === -1 ? parent.at(-1) : parent[key], value);
}

function matches(value, fields) {
  return value !== undefined && Object.entries(fields).every(([key, expected]) => (
    expected && typeof expected === 'object' ? matches(value[key], expected) : value[key] === expected
  ));
}

function eventFields({ payload, ...envelope }) {
  return { ...envelope, ...payload,
    ...(payload?.from && { from: accountKey(payload.from), to: accountKey(payload.to) }) };
}

function accountKey(account) {
  if (account.kind === 'AGENT') return `SEAT:${account.seat}`;
  if (account.kind === 'POOL') return `${account.pool}_POOL`;
  return account.kind;
}

const encode = value => Buffer.from(JSON.stringify(value));
const frame = (message, padding = 0) => Buffer.from(JSON.stringify(message) + ' '.repeat(padding));
const stateDigest = bytes => createHash('sha256').update(stateVector.domainUtf8)
  .update(Buffer.of(0)).update(bytes).digest('hex');
const canonicalState = state => JSON.stringify(state, (_key, value) => (
  value && typeof value === 'object' && !Array.isArray(value)
    ? Object.fromEntries(Object.keys(value).sort().map(key => [key, value[key]]))
    : value
));

function totalCash({ seats, pools, sinks, npcTreasuryMgc }) {
  return [
    ...seats.map(seat => seat.cashMgc),
    ...Object.values(pools).map(pool => pool.reserveMgc),
    ...Object.values(sinks),
    npcTreasuryMgc,
  ].reduce((sum, balance) => sum + BigInt(balance), 0n);
}

function stepInput(fixture) {
  return {
    prevState: fixture.prevState,
    ruleset: fixture.rulesetOverride ?? ruleset,
    scenarioContext: fixture.scenarioContext,
    agentInputs: fixture.agentInputs,
    agentInputPayloadBytes: fixture.agentInputPayloadBytes,
    runtimeFailureObservations: fixture.runtimeFailureObservations,
    lastEventSequence: fixture.lastEventSequence,
  };
}

test('state preimage matches the published STATE golden vector', async () => {
  const { validateJson } = await import('../schema/validate.mjs');
  const bytes = Buffer.from(stateVector.canonicalHex, 'hex');
  const state = validateJson('game-state', bytes);
  assert.equal(canonicalState(state), bytes.toString('utf8'));
  assert.equal(stateDigest(bytes), stateVector.digestHex);
});

test('the full-state preimage commits to nextJobId', () => {
  const { prevState, expected } = fixtures['job-id-allocation'];
  assert.equal(prevState.nextJobId, '1');
  assert.equal(expected.state.nextJobId, '5');
  const differentCounter = { ...expected.state, nextJobId: '6' };
  assert.notEqual(stateDigest(canonicalState(differentCounter)), expected.stateDigest);
});

test('RAW boundary shocks preserve direction and record zero-quantity events and notices', () => {
  // Both selected seeds draw 5%. Each tuple is [prior, floor(prior / 20), realized, next].
  const worked = {
    'drain-clamped': ['2007', '100', '7', '2000'],
    'drain-below-floor': ['1981', '99', '0', '1981'],
    'drain-at-floor': ['2000', '100', '0', '2000'],
    'drain-at-amm-minimum': ['1000', '50', '0', '1000'],
    'inject-at-ceiling': ['16000', '800', '0', '16000'],
    'inject-above-ceiling': ['16001', '800', '0', '16001'],
  };
  for (const [name, [prior, requested, realized, next]] of Object.entries(worked)) {
    const fixture = fixtures[`shock-${name}`];
    assert.ok(fixture, `missing shock-${name} fixture`);
    const direction = name.split('-')[0];
    assert.equal(fixture.prevState.pools.RAW.reserveQty, prior);
    assert.deepEqual(fixture.expected.shock.payload, {
      direction: direction.toUpperCase(), requestedQty: requested, realizedQty: realized,
      previousReserveQty: prior, newReserveQty: next,
    }, name);
    assert.equal(fixture.expected.state.pools.RAW.reserveQty, next);
    assert.deepEqual(fixture.expected.state.shockNotices, [{ direction, realizedQty: realized }]);
  }
});

test('an Idle-like Seat finishes with zero profit under calibrated starting capital', () => {
  const fixture = fixtures['final-calibrated-idle'];
  assert.ok(fixture, 'missing final-calibrated-idle fixture');
  assert.equal(fixture.rulesetOverride.match.startingCashMgc, '12500000');
  assert.equal(fixture.prevState.seats[0].cashMgc, '12500000');
  assert.equal(fixture.expected.state.seats[0].cashMgc, '12500000');
  assert.ok(fixture.agentInputs.every(({ message }) => message.type === 'WAIT'));
  const marks = fixture.expected.values.find(({ path }) => path.at(-1) === 'finalMarks').value;
  assert.deepEqual(marks[0], {
    seat: '0', cashMgc: '12500000', salvageMgc: '0', finalMarkMgc: '12500000', profitMgc: '0',
  });
});

function validateBoundary(fixture, ruleset, validateJson) {
  const { seatId, message, padding, limit, expectedCode, detail } = fixture.runtimeBoundary;
  const options = {
    runtimeLimits: ruleset.runtime.byteLimits,
    priorTurnMessages: 0,
    priorTurnBytes: 0,
    priorMatchBytes: Number(fixture.prevState.seats[seatId].matchAgentBytes),
  };
  const prior = expectedCode ? fixture.agentInputs : fixture.agentInputs.slice(0, -1);
  for (const [index, input] of prior.entries()) {
    assert.equal(input.seatId, seatId);
    const bytes = frame(input.message, Number(fixture.inputPadding?.[index] ?? 0));
    assert.deepEqual(validateJson('runtime-message', bytes, options), input.message);
    options.priorTurnMessages++;
    options.priorTurnBytes += bytes.length;
    options.priorMatchBytes += bytes.length;
  }
  const bytes = frame(message, Number(padding));
  const [total, maximum] = {
    agentMessages: [options.priorTurnMessages + 1, ruleset.turnCaps.agentMessages],
    maxMessageBytes: [bytes.length, options.runtimeLimits.maxMessageBytes],
    maxTurnBytes: [options.priorTurnBytes + bytes.length, options.runtimeLimits.maxTurnBytes],
    maxMatchBytes: [options.priorMatchBytes + bytes.length, options.runtimeLimits.maxMatchBytes],
  }[limit];
  assert.equal(total, Number(maximum) + Number(Boolean(expectedCode)));
  if (expectedCode) {
    assert.throws(() => validateJson('runtime-message', bytes, options), { code: expectedCode, detail });
    assert.deepEqual(fixture.runtimeFailureObservations, [
      { seatId, beforeInput: String(prior.length), reason: expectedCode },
    ]);
  } else {
    assert.deepEqual(fixture.agentInputs.at(-1), { seatId, message });
    assert.equal(String(bytes.length), fixture.agentInputPayloadBytes.at(-1));
    assert.deepEqual(validateJson('runtime-message', bytes, options), message);
  }
}

for (const name of cases) {
  test(`fixture: ${name}`, async () => {
    const { validateJson } = await import('../schema/validate.mjs');
    const fixture = fixtures[name];
    assert.ok(fixture, 'missing fixture');
    const activeRuleset = fixture.rulesetOverride ?? ruleset;
    assert.equal(fixture.schemaVersion, '0.8');
    assert.equal(fixture.rulesetVersion, activeRuleset.schemaVersion);
    validateJson('ruleset', encode(activeRuleset));
    validateJson('game-state', encode(fixture.prevState));
    validateJson('agent-inputs', encode({ schemaVersion: fixture.schemaVersion, inputs: fixture.agentInputs }));
    assert.deepEqual(fixture.agentInputPayloadBytes, fixture.agentInputs.map(({ message }, index) => (
      String(frame(message, Number(fixture.inputPadding?.[index] ?? 0)).length)
    )));
    if (fixture.expected.errorCode) {
      assert.equal(fixture.expected.errorCode, 'ARITHMETIC_OVERFLOW');
      assert.equal(fixture.prevState.nextJobId, '18446744073709551615');
      return;
    }
    validateJson('game-state', encode(fixture.expected.state));
    assert.equal(canonicalState(fixture.expected.state), fixture.expected.canonicalState);
    assert.match(fixture.expected.stateDigest, /^[0-9a-f]{64}$/);
    assert.equal(stateDigest(fixture.expected.canonicalState), fixture.expected.stateDigest);
    if (fixture.runtimeBoundary) validateBoundary(fixture, activeRuleset, validateJson);
    if (fixture.expected.shock) {
      validateJson('event', encode(fixture.expected.shock));
      assert.match(fixture.scenarioContext.scenarioSeed, /^[0-9a-f]{64}$/);
      assert.equal(Object.hasOwn(fixture.scenarioContext, 'rawShock'), false);
      assert.equal(totalCash(fixture.expected.state), totalCash(fixture.prevState));
    }
    for (const [index, { type, ...payload }] of (fixture.expected.jobEvents ?? []).entries()) {
      validateJson('event', encode({
        schemaVersion: fixture.schemaVersion, turn: fixture.expected.state.turn,
        sequence: String(index + 1), type, payload,
      }));
    }
    if (fixture.expected.successor) {
      assert.deepEqual(fixture.expected.state, fixtures[fixture.expected.successor].prevState);
    }
  });

  test(`step: ${name}`, async () => {
    const { call } = await import('../_adapters/engine.mjs');
    const { validateJson } = await import('../schema/validate.mjs');
    const fixture = fixtures[name];
    assert.ok(fixture, 'missing fixture');
    const inputs = stepInput(fixture);
    const response = await call('step', inputs);
    if (fixture.expected.errorCode) {
      assert.equal(response.ok, false);
      assert.equal(response.error.code, fixture.expected.errorCode);
      assert.equal(Object.hasOwn(response, 'output'), false);
      return;
    }
    assert.equal(response.ok, true, JSON.stringify(response.error));
    const actual = response.output;
    validateJson('game-state', encode(actual.state));
    assert.deepEqual(actual.state, fixture.expected.state);
    for (const [index, event] of actual.events.entries()) {
      validateJson('event', encode(event));
      assert.equal(event.turn, fixture.expected.state.turn);
      assert.equal(event.sequence, String(BigInt(inputs.lastEventSequence) + BigInt(index) + 1n));
    }
    const events = actual.events.map(eventFields);

    if (fixture.expected.shock) {
      assert.deepEqual(actual.events.filter(event => event.type === 'SHOCK_APPLIED'), [fixture.expected.shock]);
      assert.equal(totalCash(actual.state), totalCash(inputs.prevState));
      assert.ok(!events.some(event => event.type === 'LEDGER_TRANSFER'));
    }
    if (fixture.expected.jobEvents) {
      assert.deepEqual(actual.events
        .filter(event => ['JOB_STARTED', 'JOB_COMPLETED'].includes(event.type))
        .map(({ type, payload }) => ({ type, ...payload })), fixture.expected.jobEvents);
    }
    for (const { path, value } of fixture.expected.values) {
      assert.deepEqual(at(actual, path), value, path.join('.'));
    }
    let nextEvent = 0;
    for (const fields of fixture.expected.orderedEvents) {
      const index = events.findIndex((event, i) => i >= nextEvent && matches(event, fields));
      assert.ok(index >= nextEvent, `missing ordered event ${JSON.stringify(fields)}`);
      nextEvent = index + 1;
    }
    for (const fields of fixture.expected.absentEvents ?? []) {
      assert.ok(!events.some(event => matches(event, fields)), JSON.stringify(fields));
    }
    for (const fields of fixture.expected.requiredEvents ?? []) {
      assert.ok(events.some(event => matches(event, fields)), JSON.stringify(fields));
    }
    const diagnostics = [
      ...events.filter(event => ['RUNTIME_FAILURE', 'ACTION_REJECTED'].includes(event.type))
        .map(event => event.code ?? event.reason),
      ...actual.toolAccounting.flatMap(row => row.collectionRejections.map(entry => entry.code)),
    ];
    assert.deepEqual(diagnostics.sort(), [...(fixture.expectedRejectionCodes ?? [])].sort());
    if (fixture.expected.discardedIntents) {
      assert.deepEqual(actual.events.filter(event => event.type === 'INTENT_DISCARDED')
        .map(event => event.payload), fixture.expected.discardedIntents);
    }
    if (fixture.expected.ledger) {
      const accounts = new Map(Object.entries(fixture.expected.ledger.before).map(
        ([id, balance]) => [id, BigInt(balance)],
      ));
      for (const event of events.filter(event => event.type === 'LEDGER_TRANSFER')) {
        assert.match(event.amountMgc, /^[1-9][0-9]*$/);
        const amount = BigInt(event.amountMgc);
        assert.ok(accounts.has(event.from) && accounts.has(event.to));
        accounts.set(event.from, accounts.get(event.from) - amount);
        assert.ok(accounts.get(event.from) >= 0n);
        accounts.set(event.to, accounts.get(event.to) + amount);
      }
      assert.deepEqual(Object.fromEntries([...accounts].map(([id, value]) => [id, String(value)])),
        fixture.expected.ledger.after);
      assert.equal([...accounts.values()].reduce((sum, value) => sum + value, 0n),
        BigInt(fixture.expected.ledger.supply));
    }
    assert.match(actual.stateDigest, /^[0-9a-f]{64}$/);
    const digestEvents = actual.events.filter(event => event.type === 'TURN_STATE_DIGEST');
    assert.equal(digestEvents.length, 1);
    assert.equal(digestEvents[0].payload.stateSha256, actual.stateDigest);
    assert.equal(actual.stateDigest, fixture.expected.stateDigest);
    const isFinalTurn = fixture.expected.state.turn === inputs.ruleset.match.turns;
    assert.equal(actual.events.at(isFinalTurn ? -2 : -1), digestEvents[0]);
    if (isFinalTurn) assert.equal(actual.events.at(-1).type, 'MATCH_END');
    if (fixture.expected.replay) {
      assert.deepEqual(await call('step', structuredClone(inputs)), response);
      const successor = fixtures['replay-successor'];
      assert.deepEqual(actual.state, successor.prevState);
      assert.equal(actual.events.at(-1).sequence, successor.lastEventSequence);
    }
    if (fixture.expected.successor) {
      const successor = fixtures[fixture.expected.successor];
      assert.deepEqual(actual.state, successor.prevState);
      const lastEventSequence = actual.events.at(-1).sequence;
      const continuation = await call('step', {
        ...stepInput(successor), prevState: actual.state, lastEventSequence,
      });
      if (successor.expected.errorCode) {
        assert.equal(continuation.ok, false);
        assert.equal(continuation.error.code, successor.expected.errorCode);
      } else {
        assert.equal(continuation.ok, true, JSON.stringify(continuation.error));
        assert.deepEqual(continuation.output.state, successor.expected.state);
        assert.equal(continuation.output.stateDigest, successor.expected.stateDigest);
        assert.equal(continuation.output.events[0].sequence, String(BigInt(lastEventSequence) + 1n));
      }
    }
  });
}
