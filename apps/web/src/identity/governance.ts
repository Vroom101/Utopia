/** UI-facing contract for Person B's governance evidence; deliberately separate from frozen economy schemas. */
export interface GovernanceEvidenceV1 {
  schemaVersion: 'agentcapital.governance-evidence.v1';
  evidenceClass: 'ILLUSTRATIVE_FIXTURE' | 'CONTRACT_BACKED';
  governedAccount: string | null;
  accountStatus: 'UNKNOWN' | 'ACTIVE' | 'REVOKED';
  marketOperations: {
    operation: string;
    status: 'AUTHORIZED' | 'REJECTED' | 'PENDING' | 'EXAMPLE';
    transactionReference: string | null;
    evidenceReference: string | null;
  }[];
  treasuryReleases: {
    status: 'PENDING' | 'RELEASED' | 'CANCELLED' | 'EXAMPLE';
    amount: string | null;
    asset: string | null;
    timelockStatus: 'WAITING' | 'READY' | 'EXECUTED' | 'UNKNOWN' | 'EXAMPLE';
    transactionReference: string | null;
    evidenceReference: string | null;
  }[];
  reviewerActions: {
    action: string;
    reviewer: string | null;
    transactionReference: string | null;
    evidenceReference: string | null;
  }[];
}
