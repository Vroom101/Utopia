import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { test } from 'node:test';
import { validateJson } from '../schema/validate.mjs';
import { transcripts } from '../../fixtures/runtime/transcripts.mjs';

const cases = [
  'normal', 'shutdown', 'exhaustion', 'intent-cap', 'forecast-phase', 'third-violation',
  'message-count-exact', 'message-count-over', 'message-bytes-exact',
  'message-bytes-over', 'turn-bytes-exact', 'turn-bytes-over', 'match-bytes-exact',
  'match-bytes-over', 'count-before-bytes', 'turn-before-match-before-malformed',
  'match-before-malformed',
  'malformed-json', 'malformed-schema', 'timeout', 'crash', 'inactive', 'bankrupt',
];

test('fixtures satisfy the Revision 3 Runtime envelope or declare the exact corruption', () => {
  for (const id of cases) {
    const { input, expected, malformedInput } = transcripts[id];
    assert.equal(input.schemaVersion, '0.8', id);
    assert.equal(input.rulesetVersion, '0.8', id);
    const snapshotFrame = {
      schemaVersion: input.schemaVersion, type: 'OBSERVATION', turn: input.turn,
      id: String(4 * Number(input.turn) + 1), observation: input.snapshot,
    };
    validateJson('runtime-message', Buffer.from(JSON.stringify(snapshotFrame)), { origin: 'HOST' });
    for (const message of expected.hostFrames) {
      validateJson('runtime-message', Buffer.from(JSON.stringify(message)), { origin: 'HOST' });
    }
    for (const [index, entry] of input.agent.entries()) {
      if (entry.failure) continue;
      const validate = () => validateJson('runtime-message', Buffer.from(entry.frame, 'utf8'));
      if (malformedInput?.index === index) {
        assert.throws(validate, { code: 'MALFORMED', detail: malformedInput.detail });
      } else {
        validate();
      }
    }
  }
});

test('Revision 3 Observation hashes the delivered payload and rejects internal wait state', () => {
  const { input, expected, observationSha256 } = transcripts.normal;
  const delivered = expected.hostFrames.find(({ type }) => type === 'OBSERVATION');
  assert.deepEqual(delivered.observation, input.snapshot);
  // All fixture keys and string values are ASCII, and arrays keep their order.
  const ordered = value => {
    if (Array.isArray(value)) return value.map(ordered);
    if (value === null || typeof value !== 'object') return value;
    return Object.fromEntries(Object.keys(value).sort().map(key => [key, ordered(value[key])]));
  };
  const payload = JSON.stringify(ordered(delivered.observation));
  assert.equal(createHash('sha256').update('AGENTCAPITAL_OBSERVATION_V1\x00').update(payload)
    .digest('hex'), observationSha256);

  const invalid = { ...delivered, observation: { ...delivered.observation, waitReceived: false } };
  assert.throws(
    () => validateJson('runtime-message', Buffer.from(JSON.stringify(invalid)), { origin: 'HOST' }),
    { code: 'MALFORMED', detail: 'SCHEMA' },
  );
});

test('raw frame lengths and schema guard precedence reproduce transcript boundaries', () => {
  for (const [id, bytes] of [
    ['message-bytes-exact', [4096]],
    ['message-bytes-over', [104, 4097, 58]],
    ['turn-bytes-exact', [104, 59]],
    ['turn-bytes-over', [104, 60]],
    ['match-bytes-exact', [104, 59]],
    ['match-bytes-over', [104, 60]],
  ]) {
    assert.deepEqual(transcripts[id].input.agent.map(({ frame }) => Buffer.byteLength(frame)), bytes, id);
  }

  for (const [id, code, detail, accepted] of [
    ['message-count-exact', null, null, [8, 786, 786]],
    ['message-count-over', 'MESSAGE_LIMIT', null, [8, 832, 832]],
    ['message-bytes-exact', null, null, [1, 4096, 4096]],
    ['message-bytes-over', 'MALFORMED', 'MESSAGE_BYTES', [1, 104, 104]],
    ['turn-bytes-exact', null, null, [6, 16384, 16384]],
    ['turn-bytes-over', 'BYTE_LIMIT', 'TURN_BYTES', [5, 16325, 16325]],
    ['match-bytes-exact', null, null, [2, 163, 1048576]],
    ['match-bytes-over', 'BYTE_LIMIT', 'MATCH_BYTES', [1, 104, 1048517]],
    ['count-before-bytes', 'MESSAGE_LIMIT', null, [8, 16383, 16383]],
    ['turn-before-match-before-malformed', 'BYTE_LIMIT', 'TURN_BYTES', [4, 16383, 1048575]],
    ['match-before-malformed', 'BYTE_LIMIT', 'MATCH_BYTES', [0, 0, 1048575]],
  ]) {
    const { input, expected } = transcripts[id];
    let priorTurnMessages = Number(input.history.agentMessages ?? 0);
    let priorTurnBytes = Number(input.history.turnBytes ?? 0);
    let priorMatchBytes = Number(input.history.matchBytes ?? 0);
    const read = input.agent.slice(0, expected.messagesRead);
    for (const [index, entry] of read.entries()) {
      const framed = Buffer.from(entry.frame + '\n', 'utf8');
      const byteLength = framed.length - 1;
      const validate = () => validateJson('runtime-message', framed, {
        priorTurnMessages, priorTurnBytes, priorMatchBytes, framingBytes: 1,
        runtimeLimits: input.config.limits.byteLimits,
      });
      if (code && index === read.length - 1) {
        assert.throws(validate, detail ? { code, detail } : { code }, id);
      } else {
        validate();
        priorTurnMessages++;
        priorTurnBytes += byteLength;
        priorMatchBytes += byteLength;
      }
    }
    assert.deepEqual([priorTurnMessages, priorTurnBytes, priorMatchBytes], accepted, id);
    assert.deepEqual(expected.acceptedCounters, {
      turnMessages: String(accepted[0]),
      turnBytes: String(accepted[1]),
      matchBytes: String(accepted[2]),
    }, id);
  }
});

function assertCorrelation({ agent, turn }, hostFrames) {
  const requestTypes = { INTENT_ACK: 'INTENT', INFO_RESPONSE: 'INFO_REQUEST' };
  const unsolicited = { INIT: 0, OBSERVATION: 1, SHUTDOWN: 2 };
  const requests = agent.flatMap(({ frame }) => {
    if (frame === undefined) return [];
    try {
      return [JSON.parse(frame)];
    } catch (error) {
      if (!(error instanceof SyntaxError)) throw error;
      return [];
    }
  });
  for (const message of hostFrames) {
    const { id, replyTo, type } = message;
    if (Object.hasOwn(unsolicited, type)) {
      assert.equal(id, String(4 * Number(message.turn) + unsolicited[type]));
      assert.equal(replyTo, undefined);
      continue;
    }
    assert.equal(id, replyTo);
    assert.equal(message.turn, turn);
    assert.equal(requests.filter(request =>
      request.id === replyTo && request.turn === turn && request.type === requestTypes[type],
    ).length, 1, `${type} ${turn}/${replyTo}`);
  }
}

test('fixture correlation and named nonfatal rejections', () => {
  for (const id of cases) {
    const { input, expected } = transcripts[id];
    assertCorrelation(input, expected.hostFrames);
  }
  for (const [id, code] of [
    ['exhaustion', 'BUDGET_EXHAUSTED'],
    ['intent-cap', 'PROTOCOL_VIOLATION'],
    ['forecast-phase', 'PROTOCOL_VIOLATION'],
    ['message-count-exact', 'BUDGET_EXHAUSTED'],
  ]) {
    const { expected, expectedRejectionCode } = transcripts[id];
    assert.equal(expectedRejectionCode, code, id);
    assert.ok(expected.hostFrames.some(message => message.result?.code === code), id);
  }
});

// SPEC-GAP: The runtime seam specifies behavior but leaves the CLI operation
// and transcript payload open. These fixtures define the proposed test shape.
for (const id of cases) {
  test(id, async () => {
    const { call } = await import('../_adapters/runtime.mjs');
    const { input, expected, expectedRejectionCode } = transcripts[id];
    const response = await call('replayTranscript', input);
    assert.equal(response.ok, true, JSON.stringify(response.error));
    assert.deepEqual(response.output, expected);
    assertCorrelation(input, response.output.hostFrames);
    if (expected.failure) {
      assert.equal(response.output.failure, expectedRejectionCode);
      assert.equal(response.output.status, 'INACTIVE');
      assert.deepEqual(response.output.pendingIntents, []);
      assert.equal(response.output.actionFeesMgc, '0');
    } else if (expectedRejectionCode) {
      assert.ok(response.output.hostFrames.some(message => message.result?.code === expectedRejectionCode));
    }
  });
}
