const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const { readdirSync, readFileSync } = require('node:fs');
const { join } = require('node:path');
const { test } = require('node:test');
const { 'zero-target-online': fixture } = require('../../fixtures/engine/retail-cases.json');
const ruleset = require('../../fixtures/golden/retail/ruleset-0.9.p20.json');
const vectors = require('../../fixtures/golden/retail/event-order.json');
const genesis = require('../schema/fixtures/retail/valid/game-state--genesis.json');
const resolved = require('../schema/fixtures/retail/valid/retail-scenario-context--dev-seed-1.json');

const root = join(__dirname, '..', '..');
const encode = value => Buffer.from(JSON.stringify(value));
const emptySales = { filledQty: '0', lowestAcceptedAskMgc: null, highestAcceptedAskMgc: null };

function callStep(input) {
  const binary = process.env.AGENTCAPITAL_BIN_ENGINE;
  const processResult = spawnSync(binary || 'cargo',
    binary ? [] : ['run', '--offline', '--locked', '--quiet', '-p', 'economy-engine', '--'],
    { cwd: root, input: encode({ schemaVersion: '0.9', op: 'step', input }), encoding: 'utf8' });
  if (processResult.error) throw processResult.error;
  assert.equal(processResult.status, 0, processResult.stderr);
  return JSON.parse(processResult.stdout);
}

function zeroTargetInput() {
  const prevState = {
    ...structuredClone(genesis), phase: 'RECORD', turn: '2', regime: 'HIGH', retailDemandQty: '20',
    previousChannelSales: { STORE: emptySales, ONLINE: emptySales },
    customers: genesis.customers.map((customer, id) => {
      const assignedQty = resolved.allocations[id].assignedQty;
      return {
        ...customer,
        turnDemand: { assignedQty, remainingQty: assignedQty, wtpMgc: String(Number(customer.baseWtpMgc) + 14000) },
      };
    }),
  };
  const agentInputs = [
    { seatId: fixture.seat, message: { schemaVersion: '0.9', type: 'INTENT', id: '1', turn: fixture.turn, intent: fixture.intent } },
    ...prevState.seats.map((_, seat) => ({
      seatId: String(seat), message: { schemaVersion: '0.9', type: 'WAIT', id: '0', turn: fixture.turn },
    })),
  ];
  return {
    prevState, ruleset, scenarioContext: { ...resolved, turn: fixture.turn }, lastEventSequence: '1', agentInputs,
    agentInputPayloadBytes: agentInputs.map(({ message }) => String(encode(message).length)),
    runtimeFailureObservations: [],
  };
}

test('retail adapter returns a tagged state and the frozen online setup window', async () => {
  const { validateJsonRetail } = await import('../schema/validate.mjs');
  const input = zeroTargetInput();
  const response = callStep(input);
  assert.equal(response.ok, true, JSON.stringify(response.error));
  const { state, events, stateDigest } = response.output;
  validateJsonRetail('game-state', encode(state), { expectedVersion: '0.9' });
  for (const [index, event] of events.entries()) {
    validateJsonRetail('event', encode(event), { expectedVersion: '0.9' });
    assert.equal(event.sequence, String(BigInt(input.lastEventSequence) + 1n + BigInt(index)));
  }
  const expected = vectors.cases.find(({ name }) => name === 'first online setup at zero target').events;
  const start = events.findIndex(event => event.payload.reason === 'ACTION_FEE');
  assert.ok(start >= 0);
  assert.deepEqual(events.slice(start, start + expected.length), expected.map((event, offset) => ({
    ...event, sequence: String(BigInt(events[start].sequence) + BigInt(offset)),
  })));
  assert.equal(state.seats[0].cashMgc, fixture.cashMgc);
  assert.deepEqual(state.seats[0].outlets, fixture.outlets);
  assert.deepEqual(state.sinks, fixture.sinks);
  assert.deepEqual(state.outletReservations, []);
  assert.equal(events.at(-1).payload.stateSha256, stateDigest);
});

test('retail adapter rejects a legacy anchor inside the retail request', () => {
  const input = zeroTargetInput();
  input.ruleset = { ...input.ruleset, schemaVersion: '0.8' };
  const response = callStep(input);
  assert.equal(response.ok, false);
  assert.equal(response.error.code, 'ECONOMY_VERSION_MISMATCH');
  assert.equal(Object.hasOwn(response, 'output'), false);
});

test('the only engine RNG call is isolated in the legacy RAW shock path', () => {
  const src = join(root, 'crates', 'economy-engine', 'src');
  const files = readdirSync(src, { recursive: true }).filter(path => path.endsWith('.rs'));
  const references = files.filter(path => /\b(?:derive_rng_draw|uniform|rand)::|\b(?:derive_rng_draw|uniform)\(/u
    .test(readFileSync(join(src, path), 'utf8')));
  assert.deepEqual(references, ['shock.rs']);
  const randomizedCollections = files.filter(path => /\b(?:HashSet|HashMap|RandomState)\b/u
    .test(readFileSync(join(src, path), 'utf8')));
  assert.deepEqual(randomizedCollections, []);
  const entry = readFileSync(join(src, 'lib.rs'), 'utf8');
  assert.equal([...entry.matchAll(/\.apply_shock\(\)/gu)].length, 1);
  assert.match(entry, /if self\.retail \{[\s\S]*?self\.start_retail_demand\(\)\?;\s*\} else \{\s*self\.apply_shock\(\)\?;/u);
});
