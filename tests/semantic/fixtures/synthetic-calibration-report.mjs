// Synthetic test data. This report does not represent an executed calibration.
const artifacts = ['1', '2', '3', '4', '5', '6'].map(digit => digit.repeat(64));
const tiers = ['0', '1', '2'];

export function syntheticCalibrationReport(ruleset, rulesetSha256, gateNames) {
  const report = {
    schemaVersion: '0.8',
    rulesetSha256,
    devEpoch: '0',
    heldoutEpoch: '1',
    parameterChanges: [],
    baselineArtifactSha256: artifacts.slice(1),
    runtimeConfiguration: structuredClone(ruleset.runtime),
    suites: [],
    perMatchReturns: [],
    meanReturnByTier: [],
    firstPlaceCredit: [],
    bankruptcyRate: [],
    toolUsage: [],
    seatBiasMeasurements: [],
    treasuryDepletion: [],
    invariantViolations: [],
    tuningHistory: [],
    heldoutRunCount: '1',
    gates: gateNames.map(name => ({ name, status: 'PASSED' })),
    overallResult: 'CALIBRATION_PASSED',
    calibrationBaselines: [{ baselineId: 'IDLE', artifactSha256: artifacts[0] }],
    seedSetSha256: [
      { calibrationSuiteId: '2', calibrationEpoch: '0', seedSetSha256: '7'.repeat(64) },
      { calibrationSuiteId: '3', calibrationEpoch: '1', seedSetSha256: '8'.repeat(64) },
    ],
  };

  // In every Tier, two active Baselines alternate wins across Scenarios.
  // Six rotations expose each Baseline to each Seat at every Scenario.
  for (const [stage, count, halfCredit, matchCount] of [
    ['3', 60, '10800', '360'],
    ['2', 24, '4320', '144'],
  ]) {
    const scenarioIndices = Array.from({ length: count }, (_, index) => String(index));
    report.suites.unshift({ stage, scenarioIndices, tierIds: tiers });
    for (const tierId of tiers) {
      for (const scenarioIndex of scenarioIndices) {
        const profits = Number(scenarioIndex) % 2 === 0
          ? ['0', '2000', '1000', '500', '-500', '-1000']
          : ['0', '1000', '2000', '500', '-500', '-1000'];
        for (let rotation = 0; rotation < 6; rotation++) {
          const matchIndex = String((Number(tierId) * count + Number(scenarioIndex)) * 6 + rotation);
          for (const [index, artifactSha256] of artifacts.entries()) {
            const profitMgc = profits[index];
            report.perMatchReturns.push({
              stage, tierId, artifactSha256, scenarioIndex, matchIndex,
              seat: String((index + rotation) % 6),
              profitMgc, return: { numerator: profitMgc, denominator: '100000' },
            });
          }
          report.treasuryDepletion.push({
            stage, scenarioIndex, tierId, matchIndex, terminalTreasuryMgc: '75000000', depletedOnTurn: null,
          });
        }
      }
      // Worked values: winners average 1,500 mGC and split the available credit
      // equally. Each other Baseline has a constant profit regardless of Seat.
      for (const [index, artifactSha256] of artifacts.entries()) {
        const key = { stage, tierId, artifactSha256 };
        report.meanReturnByTier.push({
          ...key, meanReturn: {
            numerator: ['0', '1500', '1500', '500', '-500', '-1000'][index], denominator: '100000',
          },
        });
        report.firstPlaceCredit.push({
          ...key, credit: index === 1 || index === 2 ? halfCredit : '0', matchCount,
        });
        report.bankruptcyRate.push({ ...key, rate: { numerator: '0', denominator: '1' } });
        report.toolUsage.push({ ...key, attempts: '0', matchCount });
        for (const seat of ['0', '1', '2', '3', '4', '5']) {
          report.seatBiasMeasurements.push({
            ...key, seat, deviationMgc: { numerator: '0', denominator: '1' },
          });
        }
      }
    }
  }
  return report;
}
