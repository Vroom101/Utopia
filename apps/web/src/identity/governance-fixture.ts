import type { GovernanceEvidenceV1 } from './governance.ts';

export const governanceFixture: GovernanceEvidenceV1 = {
  schemaVersion: 'agentcapital.governance-evidence.v1',
  evidenceClass: 'ILLUSTRATIVE_FIXTURE',
  governedAccount: null,
  accountStatus: 'UNKNOWN',
  marketOperations: [
    { operation: 'Example authorized swap', status: 'EXAMPLE', transactionReference: null, evidenceReference: null },
    { operation: 'Example rejected operation', status: 'EXAMPLE', transactionReference: null, evidenceReference: null },
  ],
  treasuryReleases: [
    { status: 'EXAMPLE', amount: null, asset: null, timelockStatus: 'EXAMPLE', transactionReference: null, evidenceReference: null },
  ],
  reviewerActions: [
    { action: 'Example reviewer decision', reviewer: null, transactionReference: null, evidenceReference: null },
  ],
};
