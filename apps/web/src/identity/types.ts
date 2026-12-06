export type EnsNetwork = 'mainnet' | 'sepolia';
export type AccountChainId = 31337 | 11155111;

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
  registration?: {
    registry: `0x${string}`; resolver: `0x${string}`; owner: `0x${string}`;
    expiry: string; tokenId: string; resource: string;
  } | null;
}

export interface AgentIdentitySnapshotV1 {
  schemaVersion: 'agentcapital.identity.v1';
  capturedAt: string;
  participantId: string;
  agentName: string;
  governedAccount: string;
  /** Absent only in imported legacy previews; admission must bind this explicitly. */
  accountChainId?: AccountChainId;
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
  accountChainId?: AccountChainId;
  submittedArtifactCommitment: string;
  submittedArtifactVersion: string;
  network: EnsNetwork;
}
