import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { validateJson } from '../schema/validate.mjs';

async function golden(policy) {
  const url = new URL(`../../fixtures/scheduler/${policy}.json`, import.meta.url);
  return JSON.parse(await readFile(url, 'utf8'));
}

async function call(op, input) {
  // SPEC-GAP: The scheduler seam does not freeze CLI operations or payloads.
  const adapter = await import('../_adapters/scheduler.mjs');
  return adapter.call(op, input);
}

async function successful(op, input) {
  const response = await call(op, input);
  assert.equal(response.ok, true, JSON.stringify(response.error));
  return response.output;
}

const seedVector = JSON.parse(await readFile(new URL(
  '../../fixtures/golden/seeds.json', import.meta.url,
), 'utf8')).valid.find(({ name }) => name === 'exhibition-qualification');
const concreteDigest = /^(?!0{64}$)[0-9a-f]{64}$/;
const baselineOrder = ['Producer', 'Manufacturer', 'Trader', 'Adaptive', 'BuyAndHold'];
const entrantIdentity = ({ kind, participantId, slot, artifactSha256, baselineId }) =>
  [kind, participantId, slot, artifactSha256, baselineId];
const canonicalSubmissionOrder = (left, right) =>
  Number(left.participantId) - Number(right.participantId) || Number(left.slot) - Number(right.slot);

function typedDigest(domain, document) {
  const canonical = JSON.stringify(document, (_, value) => {
    if (value === null || typeof value !== 'object' || Array.isArray(value)) return value;
    return Object.fromEntries(Object.keys(value).sort().map(key => [key, value[key]]));
  });
  return createHash('sha256').update(domain).update('\x00').update(canonical).digest('hex');
}

function checkMatch(row, wire, stage, index, scenario, tier, masterSeed, seats) {
  const { seedInputs: expectedInputs, ...expectedWire } = row;
  const { seats: wireSeats, scenarioSeed, matchSeed, ...wireFields } = wire;
  assert.deepEqual(wireFields, {
    stage: String(stage), matchIndex: String(index), scenarioIndex: String(scenario),
    tierId: String(tier), priorityBaseSeat: '0',
  });
  assert.match(scenarioSeed, concreteDigest);
  assert.match(matchSeed, concreteDigest);
  for (const seat of wireSeats) {
    assert.match(seat.agentSeed, concreteDigest);
    if (seat.kind === '1') assert.match(seat.baselineSeed, concreteDigest);
  }
  assert.deepEqual(wire, expectedWire);
  assert.deepEqual(wireSeats.map(({ seatId }) => seatId), ['0', '1', '2', '3', '4', '5']);
  assert.deepEqual(wireSeats.map(entrantIdentity), seats);
  assert.deepEqual(expectedInputs.SCENARIO, [masterSeed, String(stage), String(scenario)]);
  assert.deepEqual(expectedInputs.MATCH, ['scenarioSeed', String(tier), String(index)]);
  assert.deepEqual(expectedInputs.AGENT_SEED, seats.map((_, seat) => ['matchSeed', String(seat)]));
  assert.deepEqual(expectedInputs.BASELINE_SEED, seats.flatMap(([kind, , , artifact], seat) =>
    kind === '1' ? [['scenarioSeed', String(tier), String(seat), artifact]] : []));
}

for (const policy of ['preferred', 'fallback']) {
  test(`${policy}: policy, manifest, Final roster and matrix satisfy frozen schemas`, async () => {
    const fixture = await golden(policy);
    assert.equal(fixture.schemaVersion, '0.8');
    assert.equal(fixture.rulesetVersion, '0.8');
    for (const [name, document] of [
      ['schedule-policy', fixture.input.policy],
      ['schedule-manifest', fixture.scheduleManifest],
      ['final-roster', fixture.finalRoster],
      ['final-matrix', fixture.finalMatrix],
      ['baseline-set', { schemaVersion: fixture.schemaVersion, baselines: fixture.input.baselines }],
      ['roster', {
        schemaVersion: fixture.schemaVersion,
        entries: fixture.input.submissions.toSorted(canonicalSubmissionOrder),
      }],
      ...fixture.finalCases.flatMap(({ roster, ranking }) => [
        ['final-roster', roster], ['stage-result', ranking],
      ]),
    ]) {
      validateJson(name, Buffer.from(JSON.stringify(document)));
    }
  });

  test(`${policy}: independent Match identity, Scenario, Seat and seed-input check`, async () => {
    const { input, qualification, finalists, final, finalRoster, finalMatrix, scheduleManifest, totalMatches } =
      await golden(policy);
    const fallback = policy === 'fallback';
    const evaluatedSeats = fallback ? [0, 3, 1, 4] : [0, 1, 2, 3, 4, 5];
    const qualificationCount = fallback ? 108 : 162;
    const matchesPerSubmission = fallback ? 12 : 18;
    assert.deepEqual(qualification.evaluatedSeats, evaluatedSeats.map(String));
    assert.equal(qualification.reducedSeatExposure, fallback);
    assert.equal(input.policy.qualificationScenarios, String(evaluatedSeats.length));
    assert.deepEqual(input.policy.qualificationEvaluatedSeats, evaluatedSeats.map(String));
    assert.equal(input.policy.finalScenarios, '12');
    assert.equal(qualification.matches.length, qualificationCount);
    assert.equal(final.matches.length, 36);
    assert.equal(totalMatches, fallback ? 144 : 198);
    assert.equal(scheduleManifest.matches.length, totalMatches);
    assert.equal(scheduleManifest.seasonId, input.seasonId);
    assert.equal(finalRoster.seasonId, input.seasonId);
    assert.equal(finalMatrix.seasonId, input.seasonId);
    assert.deepEqual(scheduleManifest.matches.slice(qualificationCount), finalMatrix.matches);
    assert.equal(scheduleManifest.schedulePolicyHashDomain, 'AGENTCAPITAL_SCHEDULE_POLICY_V1');
    const policyBytes = JSON.stringify(input.policy, Object.keys(input.policy).sort());
    const policyDigest = createHash('sha256')
      .update(scheduleManifest.schedulePolicyHashDomain).update('\x00').update(policyBytes).digest('hex');
    assert.equal(scheduleManifest.schedulePolicySha256, policyDigest);
    assert.equal(new Set(scheduleManifest.matches.map(({ stage, matchIndex }) =>
      [input.seasonId, stage, matchIndex].join(':'))).size, totalMatches);
    const scenarioSeeds = new Map();
    const baselineSeeds = new Map();
    const matchSeeds = new Set();
    const agentSeeds = new Set();
    for (const row of scheduleManifest.matches) {
      const scenario = [row.stage, row.scenarioIndex].join(':');
      assert.equal(row.scenarioSeed, scenarioSeeds.get(scenario) ?? row.scenarioSeed);
      scenarioSeeds.set(scenario, row.scenarioSeed);
      matchSeeds.add(row.matchSeed);
      for (const seat of row.seats) {
        agentSeeds.add(seat.agentSeed);
        if (seat.kind !== '1') continue;
        const baseline = [scenario, row.tierId, seat.seatId, seat.artifactSha256].join(':');
        assert.equal(seat.baselineSeed, baselineSeeds.get(baseline) ?? seat.baselineSeed);
        baselineSeeds.set(baseline, seat.baselineSeed);
      }
    }
    assert.equal(new Set(scenarioSeeds.values()).size, evaluatedSeats.length + 12);
    assert.equal(matchSeeds.size, totalMatches);
    assert.equal(agentSeeds.size, totalMatches * 6);
    assert.equal(new Set(baselineSeeds.values()).size, baselineSeeds.size);

    const submissions = input.submissions.toSorted(canonicalSubmissionOrder);
    const submissionSequences = new Map(submissions.map(({ artifactSha256, submissionSeq }) =>
      [artifactSha256, submissionSeq]));
    for (const row of scheduleManifest.matches) {
      for (const seat of row.seats.filter(({ kind }) => kind === '0')) {
        assert.ok(submissionSequences.has(seat.artifactSha256));
        assert.equal(seat.submissionSeq, submissionSequences.get(seat.artifactSha256));
      }
    }
    const baselines = input.baselines.map(entrantIdentity);
    assert.deepEqual(baselines.map(([kind, participantId, slot, , baselineId]) =>
      [kind, participantId, slot, baselineId]), baselineOrder.map(name => ['1', '0', '0', name]));
    assert.equal(new Set(input.baselines.map(({ artifactSha256 }) => artifactSha256)).size,
      baselineOrder.length);
    assert.ok(input.submissions.every(({ participantId }) => participantId !== '0'));
    for (const [index, row] of qualification.matches.entries()) {
      const submission = submissions[Math.floor(index / matchesPerSubmission)];
      const scenario = Math.floor((index % matchesPerSubmission) / 3);
      const evaluatedSeat = evaluatedSeats[scenario];
      const seats = Array.from({ length: 6 }, (_, seat) => {
        if (seat === evaluatedSeat) return entrantIdentity({ kind: '0', ...submission });
        return baselines[(seat - evaluatedSeat + 5) % 6];
      });
      checkMatch(row, scheduleManifest.matches[index], 0, index, scenario, index % 3, input.masterSeed, seats);
    }

    const entrants = finalRoster.entrants.map(entrantIdentity);
    assert.deepEqual(entrants.slice(0, 3), finalists.map(submission =>
      entrantIdentity({ ...submission, kind: '0' })));
    assert.deepEqual(entrants.slice(3), baselines.slice(0, 3));
    for (const [index, row] of final.matches.entries()) {
      const scenario = Math.floor(index / 3);
      const seats = Array.from({ length: 6 }, (_, seat) => entrants[(seat + 12 - scenario) % 6]);
      checkMatch(row, finalMatrix.matches[index], 1, index, scenario, index % 3, input.masterSeed, seats);
    }
  });

  test(`${policy}: seeded Season and downstream commitments bind the fixture documents`, async () => {
    const { schemaVersion, input, seasonManifest, scheduleManifest, finalMatrix, digests } =
      await golden(policy);
    assert.ok(seasonManifest, 'missing seeded Season manifest');
    validateJson('season-manifest', Buffer.from(JSON.stringify(seasonManifest)));
    assert.equal(seasonManifest.targetBlockHash, seedVector.targetBlockHash);
    assert.equal(seasonManifest.rulesetSha256, seedVector.season.rulesetSha256);
    assert.equal(seasonManifest.calibrationReportSha256, seedVector.season.calibrationReportSha256);
    assert.equal(seasonManifest.seasonId, input.seasonId);
    assert.equal(seasonManifest.masterSeed, input.masterSeed);
    assert.match(seasonManifest.seasonCommitmentKeccak256, concreteDigest);
    assert.match(seasonManifest.rosterKeccak256, concreteDigest);
    assert.equal(seasonManifest.baselineSetSha256,
      typedDigest('AGENTCAPITAL_BASELINE_SET_V1', { schemaVersion, baselines: input.baselines }));
    assert.equal(seasonManifest.schedulePolicySha256, scheduleManifest.schedulePolicySha256);
    assert.equal(digests.seasonManifestSha256, typedDigest('AGENTCAPITAL_SEASON_MANIFEST_V1', seasonManifest));
    assert.equal(digests.scheduleManifestSha256,
      typedDigest('AGENTCAPITAL_SCHEDULE_MANIFEST_V1', scheduleManifest));
    assert.equal(digests.finalMatrixSha256, typedDigest('AGENTCAPITAL_SCHEDULE_MANIFEST_V1', finalMatrix));
    assert.match(digests.finalRosterKeccak256, concreteDigest);
  });

  test(`${policy}: hand-worked finalist and competition ranks`, async () => {
    const { finalists, finalCases } = await golden(policy);
    assert.deepEqual(finalists.map(({ participantId, slot }) => [participantId, slot]),
      [['2', policy === 'fallback' ? '2' : '1'], ['10', '1'], ['20', '1']]);
    const expected = {
      'shared rank': [['2', '1'], ['10', '1'], ['20', '3']],
      'secondary keys': [['10', '1'], ['2', '2'], ['20', '3']],
      'four Participants': [['2', '1'], ['10', '1'], ['20', '3'], ['31', '4']],
    };
    for (const { name, ranking, roster } of finalCases) {
      assert.deepEqual(ranking.rankings.filter(({ kind }) => kind === '0')
        .map(({ participantId, rank }) => [participantId, rank]), expected[name]);
      const baselines = ranking.rankings.filter(({ kind }) => kind === '1');
      assert.ok(baselines.every(row => !Object.hasOwn(row, 'rank')));
      assert.deepEqual(baselines.map(entrantIdentity),
        roster.entrants.filter(({ kind }) => kind === '1').map(entrantIdentity));
    }
  });

  test(`${policy}: Qualification matrix, Scenario pairing, and Seats`, async () => {
    const fixture = await golden(policy);
    assert.deepEqual(await successful('qualificationSchedule', fixture.input), fixture.qualification);
  });

  test(`${policy}: every ranking key contributes to finalist selection`, async () => {
    const fixture = await golden(policy);
    assert.deepEqual(await successful('selectFinalists', {
      ...fixture.input, results: fixture.qualificationResults,
    }), { finalists: fixture.finalists });
  });

  for (const mutation of ['missing', 'duplicate']) {
    test(`${policy}: ${mutation} Qualification results invalidate the stage`, async () => {
      const fixture = await golden(policy);
      const { expectedRejectionCode, removeIndex, replaceIndex, copyIndex } =
        fixture.invalidQualification[mutation];
      const original = fixture.qualificationResults;
      const results = mutation === 'missing'
        ? original.toSpliced(removeIndex, 1)
        : original.with(replaceIndex, original[copyIndex]);
      const response = await call('selectFinalists', { ...fixture.input, results });
      assert.equal(response.ok, false);
      assert.equal(response.error.code, expectedRejectionCode);
    });
  }

  test(`${policy}: Final roster, rotating Seats, and full Match count`, async () => {
    const fixture = await golden(policy);
    const roster = await successful('finalRoster', {
      seasonId: fixture.input.seasonId,
      finalists: fixture.finalists.toReversed(),
      baselines: fixture.input.baselines,
    });
    assert.deepEqual(roster, fixture.finalRoster);
    const final = await successful('finalSchedule', {
      roster, finalists: fixture.finalists, policy: fixture.input.policy,
      masterSeed: fixture.input.masterSeed,
    });
    assert.deepEqual(final, fixture.final);
    const qualification = await successful('qualificationSchedule', fixture.input);
    assert.equal(qualification.matches.length + final.matches.length, fixture.totalMatches);
  });

  for (const name of ['shared rank', 'secondary keys', 'four Participants']) {
    test(`${policy}: Final ranking / ${name}`, async () => {
      const fixture = await golden(policy);
      const { roster, submissions, results, ranking } = fixture.finalCases.find(item => item.name === name);
      const actual = await successful('rankFinal', {
        roster, submissions, results, policy: fixture.input.policy,
      });
      validateJson('stage-result', Buffer.from(JSON.stringify(actual)));
      const participants = rows => rows.filter(({ kind }) => kind === '0');
      const baselines = rows => rows.filter(({ kind }) => kind === '1');
      const ranked = participants(actual.rankings);
      const expected = participants(ranking.rankings);
      assert.deepEqual(ranked.map(({ rank }) => rank), expected.map(({ rank }) => rank));
      const byParticipant = (a, b) => Number(a.participantId) - Number(b.participantId);
      assert.deepEqual(ranked.toSorted(byParticipant), expected.toSorted(byParticipant));
      assert.deepEqual(baselines(actual.rankings), baselines(ranking.rankings));
    });
  }
}

test('calibration-only Baselines are rejected by the ranked Baseline Set schema', async () => {
  const { schemaVersion, input } = await golden('preferred');
  for (const baselineId of ['IDLE', 'ADAPTIVE_F']) {
    const baselines = input.baselines.with(0, { ...input.baselines[0], baselineId });
    const bytes = Buffer.from(JSON.stringify({ schemaVersion, baselines }));
    assert.throws(() => validateJson('baseline-set', bytes), { code: 'SCHEMA' });
  }
});
