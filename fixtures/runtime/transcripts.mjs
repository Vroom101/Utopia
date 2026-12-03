import { readFileSync } from 'node:fs';

const ruleset = JSON.parse(readFileSync(new URL(
  '../../tests/schema/fixtures/valid/ruleset--candidate.json', import.meta.url,
), 'utf8'));
const { schemaVersion } = ruleset;
const envelope = (type, turn) => ({ schemaVersion, turn: String(turn), type });
const unsolicited = (type, turn, id) => ({ id, ...envelope(type, turn) });
const intent = (id, turn, action) => ({ id, ...envelope('INTENT', turn), intent: action });
const wait = (id, turn) => ({ id, ...envelope('WAIT', turn) });
const forecast = (id, turn) => ({ id, ...envelope('INFO_REQUEST', turn), tool: 'forecast' });
const rejected = code => ({ status: 'REJECTED', code });
const ack = (id, turn, outcome) => ({
  id,
  replyTo: id,
  ...envelope('INTENT_ACK', turn),
  result: outcome === 'ACCEPTED' ? { status: 'ACCEPTED' } : rejected(outcome),
});
const build = { type: 'build', role: 'Producer' };
const offer = { type: 'offer_goods', qty: '1', askMgc: '20000' };

function frame(message) {
  // Fixture serialization for these plain JSON objects.
  function order(value) {
    if (value === null || typeof value !== 'object') return value;
    return Object.fromEntries(Object.keys(value).sort().map(key => [key, order(value[key])]));
  }
  return { frame: JSON.stringify(order(message)) };
}

const limits = {
  attempts: ruleset.attemptBudgets.Constrained,
  turnCaps: ruleset.turnCaps,
  byteLimits: ruleset.runtime.byteLimits,
};

// Mock-engine reply. Applying RULESET §6's integer transition weights
// one, two, and three times to NORMAL gives these exact fractions.
const forecastResult = {
  status: 'ACCEPTED',
  signal: 'NORMAL',
  projections: [
    { LOW: '15', NORMAL: '70', HIGH: '15', denominator: '100' },
    { LOW: '2175', NORMAL: '5650', HIGH: '2175', denominator: '10000' },
    { LOW: '247875', NORMAL: '504250', HIGH: '247875', denominator: '1000000' },
  ],
};
const infoResponse = (id, turn, result = forecastResult) =>
  ({ id, replyTo: id, ...envelope('INFO_RESPONSE', turn), tool: 'forecast', result });

function observation(turn, remainingAttempts, statuses, own) {
  const emptyFacilities = { Producer: '0', Manufacturer: '0', Trader: '0' };
  return {
    cashMgc: ruleset.match.startingCashMgc,
    inventory: { RAW: '0', PART: '0', GOODS: '0' },
    activeFacilities: emptyFacilities,
    pendingFacilities: emptyFacilities,
    remainingCapacity: emptyFacilities,
    jobs: [],
    remainingAttempts,
    turnCaps: limits.turnCaps,
    pools: ruleset.genesis.pools,
    seatStatuses: statuses,
    shockNotices: [],
    previousNpcResult: turn === 1 ? null : {
      filledQty: '0', lowestAskMgc: null, highestAskMgc: null,
    },
    ...own,
  };
}

function transcript({
  turn = 1,
  remainingAttempts = limits.attempts,
  outcomeAttempts = remainingAttempts,
  status = 'ACTIVE',
  endStatus = status,
  own = {},
  history = {},
  initialize = false,
  shutdown = false,
  observationId = '5',
  malformedInput,
  expectedRejectionCode = null,
  agent,
  replies = [],
  ...outcome
}) {
  const seatStatuses = [status, 'ACTIVE', 'ACTIVE', 'ACTIVE', 'ACTIVE', 'ACTIVE'];
  const snapshot = observation(turn, remainingAttempts, seatStatuses, own);
  const config = {
    matchIndex: '0',
    seatId: '0',
    tierId: '0',
    agentSeed: 'ab'.repeat(32),
    forecastEnabled: true,
    limits,
  };
  const hostFrames = [];
  if (initialize) hostFrames.push({ ...unsolicited('INIT', 1, '4'), ...config });
  if (status === 'ACTIVE') {
    hostFrames.push({ ...unsolicited('OBSERVATION', turn, observationId), observation: snapshot });
  }
  hostFrames.push(...replies);
  if (shutdown) hostFrames.push(unsolicited('SHUTDOWN', 60, '242'));
  return {
    expectedRejectionCode,
    malformedInput,
    input: {
      schemaVersion,
      rulesetVersion: schemaVersion,
      config,
      initialize,
      shutdown,
      turn: String(turn),
      snapshot,
      history,
      mockForecastResult: forecastResult,
      agent,
    },
    expected: {
      hostFrames,
      decodedObservation: status === 'ACTIVE' ? snapshot : null,
      status: endStatus,
      termination: 'WAIT',
      failure: null,
      exceededLimit: null,
      retryMatch: false,
      messagesRead: agent.length,
      remainingAttempts: outcomeAttempts,
      violationsAdded: '0',
      forecastFeesMgc: '0',
      actionFeesMgc: '0',
      pendingIntents: [],
      discardedIntents: [],
      mandatoryChargesEligible: true,
      committedCashMgc: snapshot.cashMgc,
      activeFacilities: snapshot.activeFacilities,
      ...outcome,
    },
  };
}

const pending = (id, action) => ({ id, intent: action });
const discarded = (id, reason) => ({ id, reason });
const fatal = failure => ({
  expectedRejectionCode: failure, endStatus: 'INACTIVE', termination: 'FATAL', failure,
});

const accepted = (turnMessages, turnBytes, matchBytes) => ({
  acceptedCounters: { turnMessages, turnBytes, matchBytes },
});

// 72 envelope bytes + 2,012 two-byte characters + 1 ASCII byte = 4,097.
const oversizedFrame = frame({ id: '2', ...envelope('ERROR', 20), message: '\u00e9'.repeat(2012) + 'x' });
const limitWait = (turn, spaces) => ({ frame: frame(wait('2', turn)).frame + ' '.repeat(spaces) });

// SPEC-GAP: After exhaustion, a budget rejection counts towards total
// messages and raw bytes, with no increment to the accepted class counter.
const budgetIntents = Array.from({ length: 8 }, (_, i) => frame(intent(String(i + 1), 20, build)));
const budgetReplies = Array.from({ length: 8 }, (_, i) =>
  ack(String(i + 1), 20, 'BUDGET_EXHAUSTED'));

function byteBoundary(scope, over) {
  const turn = scope === 'turn' ? 20 : 60;
  // 104 bytes for INTENT + 58 for WAIT + 1 raw trailing space = 163.
  // Priors are the candidate caps minus 163. One more space exceeds the cap.
  // SPEC-GAP: The candidate Match cap exceeds 60 times the Turn cap.
  // The Match-limit cases inject a prior counter to exercise that gate.
  const history = scope === 'turn'
    ? { agentMessages: '4', turnBytes: '16221', matchBytes: '16221' }
    : { matchBytes: '1048413' };
  const exact = scope === 'turn' ? accepted('6', '16384', '16384') : accepted('2', '163', '1048576');
  const overflow = scope === 'turn' ? accepted('5', '16325', '16325') : accepted('1', '104', '1048517');
  return transcript({
    turn, observationId: scope === 'turn' ? '81' : '241', history,
    remainingAttempts: '1', outcomeAttempts: '0',
    agent: [frame(intent('1', turn, build)), limitWait(turn, over ? 2 : 1)],
    replies: [ack('1', turn, 'ACCEPTED')],
    ...(over ? overflow : exact),
    ...(over ? {
      ...fatal('BYTE_LIMIT'),
      exceededLimit: scope === 'turn' ? 'TURN_BYTES' : 'MATCH_BYTES',
      discardedIntents: [discarded('1', 'BYTE_LIMIT')],
    } : { pendingIntents: [pending('1', build)] }),
  });
}

export const transcripts = {
  normal: {
    // Python hashlib over the domain, a zero byte, and sorted compact JSON.
    observationSha256: '1d51f2600d3fe106992e4f9c8e5f0cd97b3debf499b530d25b0602600222d0ca',
    ...transcript({
      initialize: true,
      agent: [
        frame(forecast('1', 1)), frame(intent('2', 1, build)), frame(intent('3', 1, offer)),
        frame(wait('4', 1)),
      ],
      replies: [infoResponse('1', 1), ack('2', 1, 'ACCEPTED'), ack('3', 1, 'ACCEPTED')],
      outcomeAttempts: '47',
      forecastFeesMgc: ruleset.forecast.feeMgc,
      committedCashMgc: '9992000',
      pendingIntents: [pending('2', build), pending('3', offer)],
    }),
  },
  exhaustion: transcript({
    turn: 20,
    observationId: '81',
    remainingAttempts: '1',
    agent: [frame(forecast('1', 20)), frame(intent('2', 20, build)), frame(wait('3', 20))],
    replies: [infoResponse('1', 20), ack('2', 20, 'BUDGET_EXHAUSTED')],
    expectedRejectionCode: 'BUDGET_EXHAUSTED',
    outcomeAttempts: '0',
    forecastFeesMgc: ruleset.forecast.feeMgc,
    committedCashMgc: '9992000',
  }),
  'intent-cap': transcript({
    turn: 20,
    observationId: '81',
    remainingAttempts: '3',
    agent: [
      frame(intent('1', 20, build)), frame(intent('2', 20, build)),
      frame(intent('3', 20, build)), frame(intent('4', 20, build)), frame(wait('5', 20)),
    ],
    replies: [
      ack('1', 20, 'ACCEPTED'), ack('2', 20, 'ACCEPTED'), ack('3', 20, 'ACCEPTED'),
      ack('4', 20, 'PROTOCOL_VIOLATION'),
    ],
    expectedRejectionCode: 'PROTOCOL_VIOLATION',
    outcomeAttempts: '0',
    violationsAdded: '1',
    pendingIntents: [pending('1', build), pending('2', build), pending('3', build)],
  }),
  'forecast-phase': transcript({
    agent: [frame(intent('1', 1, build)), frame(forecast('2', 1)), frame(wait('3', 1))],
    replies: [ack('1', 1, 'ACCEPTED'), infoResponse('2', 1, rejected('PROTOCOL_VIOLATION'))],
    expectedRejectionCode: 'PROTOCOL_VIOLATION',
    outcomeAttempts: '49',
    violationsAdded: '1',
    pendingIntents: [pending('1', build)],
  }),
  'third-violation': transcript({
    turn: 20,
    observationId: '81',
    remainingAttempts: '48',
    history: { protocolViolations: '2' },
    agent: [frame(intent('1', 20, build)), frame(forecast('2', 20)), frame(wait('3', 20))],
    // SPEC-GAP: the third violation is fatal. Stop immediately, before
    // replying to the request that triggered it.
    replies: [ack('1', 20, 'ACCEPTED')],
    ...fatal('PROTOCOL_VIOLATION'),
    messagesRead: 2,
    outcomeAttempts: '47',
    violationsAdded: '1',
    discardedIntents: [discarded('1', 'PROTOCOL_VIOLATION')],
  }),
  shutdown: transcript({
    turn: 60, observationId: '241', shutdown: true,
    agent: [frame(wait('1', 60))],
  }),
  'message-count-exact': transcript({
    turn: 20, observationId: '81', remainingAttempts: '0',
    agent: [...budgetIntents.slice(0, 7), frame(wait('8', 20))],
    replies: budgetReplies.slice(0, 7),
    expectedRejectionCode: 'BUDGET_EXHAUSTED',
    ...accepted('8', '786', '786'),
  }),
  'message-count-over': transcript({
    turn: 20, observationId: '81', remainingAttempts: '0',
    agent: [...budgetIntents, frame(wait('9', 20))],
    replies: budgetReplies,
    ...fatal('MESSAGE_LIMIT'),
    ...accepted('8', '832', '832'),
    exceededLimit: 'AGENT_MESSAGES',
  }),
  'message-bytes-exact': transcript({
    turn: 20, observationId: '81',
    agent: [limitWait(20, 4038)], // 58 bytes + 4038 spaces.
    ...accepted('1', '4096', '4096'),
  }),
  'message-bytes-over': transcript({
    turn: 20, observationId: '81',
    agent: [frame(intent('1', 20, build)), oversizedFrame, frame(wait('3', 20))],
    replies: [ack('1', 20, 'ACCEPTED')],
    outcomeAttempts: '49',
    messagesRead: 2,
    ...fatal('MALFORMED'),
    ...accepted('1', '104', '104'),
    malformedInput: { index: 1, detail: 'MESSAGE_BYTES' },
    exceededLimit: 'MESSAGE_BYTES',
    discardedIntents: [discarded('1', 'MALFORMED')],
  }),
  'turn-bytes-exact': byteBoundary('turn', false),
  'turn-bytes-over': byteBoundary('turn', true),
  'match-bytes-exact': byteBoundary('match', false),
  'match-bytes-over': byteBoundary('match', true),
  'count-before-bytes': transcript({
    turn: 20, observationId: '81',
    history: { agentMessages: '8', turnBytes: '16383', matchBytes: '16383' },
    agent: [oversizedFrame],
    ...fatal('MESSAGE_LIMIT'),
    ...accepted('8', '16383', '16383'),
    malformedInput: { index: 0, detail: 'MESSAGE_BYTES' },
    exceededLimit: 'AGENT_MESSAGES',
  }),
  'turn-before-match-before-malformed': transcript({
    turn: 60, observationId: '241',
    history: { agentMessages: '4', turnBytes: '16383', matchBytes: '1048575' },
    agent: [{ frame: '{{' }],
    ...fatal('BYTE_LIMIT'),
    ...accepted('4', '16383', '1048575'),
    malformedInput: { index: 0, detail: 'JSON' },
    exceededLimit: 'TURN_BYTES',
  }),
  'match-before-malformed': transcript({
    turn: 60, observationId: '241',
    history: { matchBytes: '1048575' },
    agent: [{ frame: '{{' }],
    ...fatal('BYTE_LIMIT'),
    ...accepted('0', '0', '1048575'),
    malformedInput: { index: 0, detail: 'JSON' },
    exceededLimit: 'MATCH_BYTES',
  }),
  'malformed-json': transcript({
    agent: [{ frame: '{"id":' }, frame(wait('1', 1))],
    ...fatal('MALFORMED'),
    malformedInput: { index: 0, detail: 'JSON' },
    messagesRead: 1,
  }),
  'malformed-schema': transcript({
    agent: [frame(intent('1', 1, { ...offer, qty: 1 }))],
    ...fatal('MALFORMED'),
    malformedInput: { index: 0, detail: 'SCHEMA' },
  }),
  timeout: transcript({
    turn: 2, observationId: '9', remainingAttempts: '49',
    // A Producer and its build costs were committed in an earlier Turn.
    own: {
      cashMgc: '9499000',
      activeFacilities: { Producer: '1', Manufacturer: '0', Trader: '0' },
    },
    agent: [
      frame(forecast('1', 2)), frame(intent('2', 2, build)),
      frame(intent('3', 2, offer)), { failure: 'TIMEOUT' }, frame(wait('4', 2)),
    ],
    replies: [infoResponse('1', 2), ack('2', 2, 'ACCEPTED'), ack('3', 2, 'ACCEPTED')],
    ...fatal('TIMEOUT'),
    messagesRead: 3,
    outcomeAttempts: '46',
    forecastFeesMgc: ruleset.forecast.feeMgc,
    committedCashMgc: '9491000',
    discardedIntents: [discarded('2', 'TIMEOUT'), discarded('3', 'TIMEOUT')],
  }),
  crash: transcript({
    agent: [frame(intent('1', 1, build)), { failure: 'CRASH' }],
    replies: [ack('1', 1, 'ACCEPTED')],
    ...fatal('CRASH'),
    messagesRead: 1,
    outcomeAttempts: '49',
    discardedIntents: [discarded('1', 'CRASH')],
  }),
  inactive: transcript({
    turn: 2,
    status: 'INACTIVE',
    remainingAttempts: '49',
    own: {
      activeFacilities: { Producer: '1', Manufacturer: '0', Trader: '0' },
      cashMgc: '9499000',
    },
    agent: [frame(wait('1', 2))],
    messagesRead: 0,
    termination: 'SKIPPED',
  }),
  bankrupt: transcript({
    turn: 60,
    status: 'BANKRUPT',
    remainingAttempts: '0',
    own: { cashMgc: '0' },
    agent: [frame(wait('1', 60))],
    messagesRead: 0,
    termination: 'SKIPPED',
    mandatoryChargesEligible: false,
  }),
};
