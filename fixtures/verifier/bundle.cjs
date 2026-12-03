const { createHash } = require('node:crypto');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { gunzipSync } = require('node:zlib');
const { cases, rankedCalibrationCases = {} } = require('./variants.json');
const variants = { ...cases, ...rankedCalibrationCases };

const golden = JSON.parse(gunzipSync(readFileSync(join(__dirname, 'golden.json.gz'))));
const submissionsClosedTopic = '73671bf78c6f2ca2fb8b7e0880c76b81c899d53a47f8b355dfd1f18666522f73';
const closeStates = { 1: 'REGISTRATION_OPEN', 2: 'SUBMISSIONS_CLOSED' };

function version(fields) {
  return { schemaVersion: '0.8', ...fields };
}

function canonical(value) {
  return Buffer.from(JSON.stringify(value, (_, node) => {
    if (node === null || typeof node !== 'object' || Array.isArray(node)) return node;
    return Object.fromEntries(Object.keys(node).sort().map(key => [key, node[key]]));
  }));
}

function hash(...parts) {
  const digest = createHash('sha256');
  for (const part of parts) digest.update(part);
  return digest.digest('hex');
}

function typedHash(domain, ...parts) {
  return hash(`AGENTCAPITAL_${domain}_V1\0`, ...parts);
}

function traceBytes({ manifest, events, terminalBalances }, wrongEventHash) {
  const matchManifestSha256 = typedHash('MATCH_MANIFEST', canonical(manifest));
  const lines = [version({ type: 'TRACE_HEADER', matchManifestSha256 })];
  let previous = typedHash('EVENT_GENESIS', Buffer.from(matchManifestSha256, 'hex'));
  for (const [index, payload] of events.entries()) {
    // Renumber after drops, insertions or permutations. The semantic corruption
    // survives even though sequence and hash links are contiguous again.
    const event = { ...payload, sequence: String(index + 1) };
    previous = typedHash('EVENT', Buffer.from(previous, 'hex'), canonical(event));
    lines.push(version({ type: 'EVENT', event, eventSha256: wrongEventHash && index === events.length - 1 ? '00'.repeat(32) : previous }));
  }
  lines.push(version({ type: 'TRACE_END', status: 'COMPLETED', terminalBalances }));
  return Buffer.from(lines.map(line => canonical(line).toString('utf8')).join('\n') + '\n');
}

function evidenceManifest(bundle, externalReferences) {
  return version({ files: [...bundle.keys()].sort().map(path => ({ path, sha256: hash(bundle.get(path)) })),
    externalReferences });
}

function alterTrace(name, match, variant) {
  if (name === 'missing-turn') {
    match.events = match.events.filter(event => event.turn !== variant.turn);
    return;
  }
  const events = match.events;
  const index = events.findIndex(event => event.type === variant.event);
  if (index < 0) throw new Error(`Missing mutation target for ${name}`);
  switch (name) {
    case 'duplicate-event':
      events.splice(index, 0, structuredClone(events[index]));
      break;
    case 'reordered-event':
      // The first observation moves ahead of the sealed demand draw.
      [events[index], events[index + 1]] = [events[index + 1], events[index]];
      break;
  }
}

function evidenceCase(name) {
  const variant = variants[name];
  if (!Object.hasOwn(variants, name)) throw new Error(`Unknown evidence case ${name}`);
  const { artifacts, jsonFiles, qualification, qualificationResult, finals, replacements, externalReferences, calibrationOverlays } =
    structuredClone(golden.alternatives[variant.corpus ?? name] ?? golden.valid);
  // Ranked calibration variants replace the report and re-sealed Season files of the valid Ranked corpus.
  Object.assign(jsonFiles, calibrationOverlays?.[name]);
  const final = finals[name === 'wrong-finalist' ? 1 : 0];
  const bundle = new Map(Object.entries(artifacts).map(([path, base64]) => [path, Buffer.from(base64, 'base64')]));
  const setJson = (path, value) => bundle.set(path, canonical(value));

  const receipts = jsonFiles['chain/receipts.json'];
  const adminCaller = name.startsWith('admin-submission-close-');
  const closeCase = adminCaller ? name.slice('admin-'.length) : name;
  const closeReceipt = structuredClone(adminCaller ? golden.adminCloseReceipt : golden.closeReceipt);
  const { transactionHash, blockHash, status, logs } = closeReceipt;
  const closeLog = logs.find(log => log.address === receipts.season.registryAddress &&
    log.topics[0] === submissionsClosedTopic);
  if (status !== '1' || !closeLog) throw new Error('Missing successful SubmissionsClosed receipt log');
  const [, indexedSeasonId, indexedCaller] = closeLog.topics;
  const wordValue = hex => BigInt(`0x${hex}`).toString();
  const submissionDeadline = receipts.season.config.submissionDeadline;
  const closeOffset = {
    'submission-close-before-deadline': -1n,
    'submission-close-after-deadline': 1n,
    'submission-at-deadline': 1n,
    'submission-close-lifecycle-mismatch': 1n,
  }[closeCase] ?? 0n;
  // SPEC-GAP: The locked adapter input carries the projected chain facts only.
  // The deadline is universal; the projected wire carries the caller address.
  const submissionClose = {
    seasonId: wordValue(indexedSeasonId), callerAddress: indexedCaller.slice(-40), transactionHash,
    blockHeight: name === 'submission-close-lifecycle-mismatch' ? '11' : '10',
    blockHash, blockTimestamp: String(BigInt(submissionDeadline) + closeOffset), submissionDeadline,
    previousState: closeStates[wordValue(closeLog.data.slice(0, 64))],
    resultingState: closeStates[wordValue(closeLog.data.slice(64))],
    receiptReference: { transactionHash, logIndex: closeLog.logIndex },
  };
  if (closeCase === 'submission-close-before-deadline') {
    for (const submission of receipts.submissions) submission.timestamp = '198';
  }
  if (name === 'registration-at-deadline') receipts.registrations[0].timestamp = '100';
  if (name === 'submission-at-deadline') receipts.submissions[1].timestamp = '200';
  // Keep the chronology of subsequent blocks for the upper BLOCKHASH boundary.
  const seedBoundary = {
    'seed-at-target': ['30', '31'],
    'seed-at-window-end': ['286', '287'],
    'seed-after-window': ['287', '288'],
    'seed-confirmation-below-depth': ['31', '31'],
  }[name];
  if (seedBoundary) [receipts.seedFinalizedBlock, receipts.qualificationStartedBlock] = seedBoundary;
  if (name === 'seed-at-window-end' || name === 'seed-after-window') {
    // Keep the later heights compatible with the earlier submission timestamp.
    receipts.qualificationStartedAt = name === 'seed-at-window-end' ? '465' : '466';
  }
  // SPEC-GAP: Discover build sidecars by source Artifact directory and resolve entrypoint relative to it.
  const buildPath = artifact => `builds/${artifact}/native-build-provenance.json`;
  const firstBuild = buildPath(receipts.roster[0].artifactSha256);
  const secondBuild = jsonFiles[buildPath(receipts.roster[1].artifactSha256)];
  if (name === 'missing-provenance') delete jsonFiles[firstBuild];
  if (name === 'provenance-wrong-executable') jsonFiles[firstBuild].executableSha256 = secondBuild.executableSha256;
  if (name === 'provenance-wrong-artifact') jsonFiles[firstBuild].sourceArtifactSha256 = secondBuild.sourceArtifactSha256;
  if (name === 'failed-build-submission') {
    const { sourceArtifactSha256, entrypoint } = golden.failedBuild.provenance;
    const folder = `builds/${sourceArtifactSha256}`;
    const executablePath = `${folder}/${entrypoint}`;
    const executableIndex = externalReferences.findIndex(ref => ref.path === executablePath);
    if (executableIndex < 0 || !bundle.delete(executablePath)) throw new Error('Missing replaced executable');
    externalReferences.splice(executableIndex, 1);
    jsonFiles[firstBuild] = golden.failedBuild.provenance;
    bundle.set(`${folder}/build.log`, Buffer.from(golden.failedBuild.logBase64, 'base64'));
  }
  for (const [path, value] of Object.entries(jsonFiles)) setJson(path, value);

  const matchIndex = variant.matchIndex;
  const planned = matches => matches.map(({ manifest: { schemaVersion, seasonId, attempt, rulesetSha256,
    runtimeConfigurationSha256, genesisStateSha256, ...entry } }) => entry);
  // An omitted evidence attempt leaves the committed schedule complete.
  const qualificationPlan = planned(qualification);
  if (Object.hasOwn(replacements, name)) {
    qualification[matchIndex] = replacements[name].match;
    if (replacements[name].ranking) qualificationResult.rankings[1] = replacements[name].ranking;
  } else if (name === 'missing-match') {
    qualification.splice(matchIndex, 1);
  } else if (name === 'unaccounted-retry') {
    qualification[matchIndex].manifest.attempt = '2';
  } else if (variant.kind === 'semantic' && matchIndex !== undefined) {
    alterTrace(name, qualification[matchIndex], variant);
  }
  if (name === 'wrong-score') {
    const row = final.result.rankings[0];
    row.tierScores.Constrained = '-1';
    row.worstTier = '-1';
    row.stageScore = '-1';
  }
  if (name === 'incorrect-final-roster') {
    // Bind the false IDs throughout the Final. The frozen Baseline Set
    // still records the correct ID/Artifact pairs.
    function swapIds(rows) {
      [rows[1].baselineId, rows[2].baselineId] = [rows[2].baselineId, rows[1].baselineId];
    }
    swapIds(final.roster.entrants);
    swapIds(final.result.rankings);
    for (const match of final.matches) swapIds(match.manifest.seats);
  }

  const writeMatch = match => {
    const { stage, matchIndex, attempt } = match.manifest;
    const folder = `matches/${stage}-${matchIndex}/attempt-${attempt}`;
    setJson(`${folder}/match-manifest.json`, match.manifest);
    setJson(`${folder}/agent-inputs.json`, match.transcript);
    setJson(`${folder}/observation-sidecar.json`, match.observations);
    setJson(`${folder}/byte-counter-sidecar.json`, match.frames);
    const corruptEvent = name === 'wrong-event-hash' && stage === '0' && matchIndex === String(variant.matchIndex);
    bundle.set(`${folder}/trace.jsonl`, traceBytes(match, corruptEvent));
  };
  const season = jsonFiles['season-manifest.json'];
  const schedule = matches => version({
    seasonId: season.seasonId,
    schedulePolicySha256: season.schedulePolicySha256,
    schedulePolicyHashDomain: 'AGENTCAPITAL_SCHEDULE_POLICY_V1',
    matches,
  });

  const finalMatrix = version({ seasonId: season.seasonId, matches: planned(final.matches) });
  const qualificationResultSha256 = typedHash('STAGE_RESULT', canonical(qualificationResult));
  const finalMatrixSha256 = typedHash('SCHEDULE_MANIFEST', canonical(finalMatrix));
  const finalRosterKeccak256 = final.rosterKeccak;
  for (const match of qualification) writeMatch(match);
  setJson('stages/qualification-matrix.json', schedule(qualificationPlan));
  setJson('stages/qualification-result.json', qualificationResult);
  setJson('stages/final-roster.json', final.roster);
  setJson('stages/final-matrix.json', finalMatrix);

  const qualificationManifest = evidenceManifest(bundle, externalReferences);
  const forbiddenEvidencePath = name === 'external-evidence-path-predecessor';
  if (forbiddenEvidencePath) {
    // At QUALIFICATION_COMMITTED the stage snapshot has a separate path. Only
    // an external reference points to these bytes, so no digest cycle arises.
    const path = 'evidence-manifest.json';
    const bytes = canonical(qualificationManifest);
    externalReferences.push({ kind: 'REVIEW_EVIDENCE', algorithm: 'SHA-256', sha256: hash(bytes),
      path, availability: 'SUPPLIED', contentVerification: 'NOT_VERIFIED' });
    bundle.set(path, bytes);
  }
  const qualificationBlock = BigInt(receipts.qualificationStartedBlock) + 1n;
  const qualificationExpiry = BigInt(receipts.qualificationStartedAt) + BigInt(season.config.qualificationDuration);
  const qualificationCommitment = {
    qualificationResultSha256, finalRosterKeccak256, finalMatrixSha256,
    evidenceManifestSha256: typedHash('EVIDENCE_MANIFEST', canonical(qualificationManifest)),
    blockNumber: String(qualificationBlock),
    committedAt: String(qualificationExpiry),
    uri: 'https://evidence.invalid/qualification',
  };
  setJson('stages/qualification-evidence-manifest.json', qualificationManifest);
  if (forbiddenEvidencePath) {
    const chain = version({
      ...receipts, submissionClose, lifecycleState: 'QUALIFICATION_COMMITTED', qualificationCommitment,
      resultsCommitment: null, finalStartedBlock: null, finalStartedAt: null,
      finalizedBlock: null, finalizedAt: null, invalidityEvents: [], cancellation: null,
    });
    return { bundle, chain, closeReceipt, expectation: variant };
  }
  for (const match of final.matches) writeMatch(match);
  setJson('schedule-manifest.json', schedule([...qualificationPlan, ...finalMatrix.matches]));
  setJson('stages/final-result.json', final.result);
  const resultManifest = version({
    seasonId: season.seasonId, qualificationResultSha256, finalRosterKeccak256, finalMatrixSha256,
    finalResultSha256: typedHash('STAGE_RESULT', canonical(final.result)),
  });
  setJson('stages/result-manifest.json', resultManifest);

  const externalPath = 'publication-manifest.json';
  const externalBytes = name === 'external-path-predecessor' ? canonical(golden.externalPublication) : null;
  if (externalBytes) {
    externalReferences.push({ kind: 'REVIEW_EVIDENCE', algorithm: 'SHA-256', sha256: hash(externalBytes),
      path: externalPath, availability: 'SUPPLIED', contentVerification: 'NOT_VERIFIED' });
  }
  const finalManifest = evidenceManifest(bundle, externalReferences);
  setJson('evidence-manifest.json', finalManifest);
  if (externalBytes) bundle.set(externalPath, externalBytes);
  const resultManifestSha256 = typedHash('RESULT_MANIFEST', canonical(resultManifest));
  const unconfirmedFinalStart = name === 'confirmation-below-depth';
  const finalStartedAt = qualificationExpiry + (unconfirmedFinalStart ? 0n : 10n);
  const finalExpiry = finalStartedAt + BigInt(season.config.finalDuration);
  const challengeExpiry = finalExpiry + BigInt(season.config.challengeWindow);
  const resultsCommitment = {
    resultManifestSha256: name === 'wrong-commitment' ? '00'.repeat(32) : resultManifestSha256,
    evidenceManifestSha256: typedHash('EVIDENCE_MANIFEST', canonical(finalManifest)),
    blockNumber: String(qualificationBlock + 2n),
    committedAt: String(finalExpiry),
    uri: 'https://evidence.invalid/results',
  };
  const chain = version({
    ...receipts, submissionClose,
    lifecycleState: 'FINALIZED', qualificationCommitment, resultsCommitment,
    finalStartedBlock: String(qualificationBlock + (unconfirmedFinalStart ? 0n : 1n)),
    finalStartedAt: String(finalStartedAt), finalizedBlock: String(qualificationBlock + 7n),
    finalizedAt: String(challengeExpiry - (name === 'challenge-before-expiry' ? 1n : 0n)),
    invalidityEvents: [], cancellation: null,
  });
  if (name === 'qualification-timeout-at-expiry' || name === 'final-timeout-at-expiry') {
    const isFinal = name === 'final-timeout-at-expiry';
    for (const path of bundle.keys()) {
      if (path.startsWith(isFinal ? 'matches/1-' : 'matches/') ||
          (path.startsWith('stages/') && (!isFinal || /\/(?:final-result|result-manifest)\.json$/.test(path))) ||
          ['evidence-manifest.json', 'schedule-manifest.json'].includes(path)) bundle.delete(path);
    }
    // The alleged cancellation happens exactly at expiry. SCHEMA_CHANGELOG
    // requires strictly later for STAGE_TIMEOUT.
    const cancellationBlock = isFinal ? resultsCommitment.blockNumber : qualificationCommitment.blockNumber;
    Object.assign(chain, {
      lifecycleState: 'CANCELLED', qualificationCommitment: isFinal ? qualificationCommitment : null,
      resultsCommitment: null, finalizedBlock: null, finalizedAt: null,
      finalStartedBlock: isFinal ? chain.finalStartedBlock : null,
      finalStartedAt: isFinal ? chain.finalStartedAt : null,
      cancellation: {
        reason: 'STAGE_TIMEOUT', caller: '33'.repeat(20), evidenceSha256: '00'.repeat(32),
        previousState: isFinal ? 'FINAL' : 'QUALIFICATION',
        blockNumber: cancellationBlock, timestamp: String(isFinal ? finalExpiry : qualificationExpiry),
      },
    });
  }
  return { bundle, chain, closeReceipt, expectation: variant };
}

module.exports = { evidenceCase };
