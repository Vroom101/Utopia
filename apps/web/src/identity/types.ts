export type EnsNetwork = 'mainnet' | 'sepolia';

export const AGENTCAPITAL_TEXT_KEYS = {
  participant: 'agentcapital.participant',
  governedAccount: 'agentcapital.governedAccount',
  artifactCommitment: 'agentcapital.artifactCommitment',
  artifactVersion: 'agentcapital.artifactVersion',
  competitionHistory: 'agentcapital.competitionHistory',
} as const;

export interface EnsProfileRecords {
  participant: string | null;
  governedAccount: string | null;
  artifactCommitment: string | null;
  artifactVersion: string | null;
  competitionHistory: string | null;
}

export interface EnsResolution {
  network: EnsNetwork;
  chainId: 1 | 11155111;
  blockNumber: string;
  blockHash: `0x${string}`;
  rpcEndpoint: string;
  normalizedName: string;
  resolvedAddress: `0x${string}` | null;
  primaryNameForResolvedAddress: string | null;
  records: EnsProfileRecords;
  source: 'ENS_UNIVERSAL_RESOLVER_V2_VIEM';
  viemVersion: '2.35.0';
}

export interface AgentIdentitySnapshotV1 {
  schemaVersion: 'agentcapital.identity.v1';
  capturedAt: string;
  participantId: string;
  agentName: string;
  governedAccount: string;
  submittedArtifactCommitment: string;
  submittedArtifactVersion: string;
  ens: EnsResolution;
  recordComparison: {
    participantMatches: boolean | null;
    governedAccountMatches: boolean | null;
    artifactCommitmentMatches: boolean | null;
    artifactVersionMatches: boolean | null;
  };
  snapshotSha256: string;
}

export interface AgentIdentityDraft {
  participantId: string;
  agentName: string;
  governedAccount: string;
  submittedArtifactCommitment: string;
  submittedArtifactVersion: string;
  network: EnsNetwork;
}
