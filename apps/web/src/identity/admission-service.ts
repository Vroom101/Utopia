import type { IdentityAdmissionV2 } from './admission-v2.ts';

/** Request accepted by the authoritative roster service, not by browser storage. */
export interface AuthoritativeAdmissionRequestV1 {
  schemaVersion: 'agentcapital.authoritative-admission-request.v1';
  authenticatedParticipantId: string;
  proof: IdentityAdmissionV2;
}

export type AuthoritativeAdmissionDecisionV1 =
  | {
      schemaVersion: 'agentcapital.authoritative-admission-decision.v1';
      status: 'ADMITTED';
      admissionId: string;
      competitionId: string;
      matchId: string;
      participantId: string;
      seatId: string;
      artifactCommitment: string;
      identitySnapshotSha256: string;
      rosterCommitment: string;
      ensControllerBlockHash: `0x${string}`;
    }
  | {
      schemaVersion: 'agentcapital.authoritative-admission-decision.v1';
      status: 'REJECTED';
      reason:
        | 'UNAUTHENTICATED_PARTICIPANT'
        | 'CHALLENGE_INVALID_OR_REPLAYED'
        | 'SIGNATURE_INVALID'
        | 'ENS_CONTROLLER_UNAUTHORIZED'
        | 'SNAPSHOT_INVALID'
        | 'SUBMISSION_LIMIT'
        | 'DUPLICATE_PARTICIPANT'
        | 'SEAT_CONFLICT'
        | 'ARTIFACT_COMMITMENT_CONFLICT'
        | 'COMPETITION_CLOSED';
    };

/**
 * Integration port for the existing competition admission service. The web
 * client must not implement this port with localStorage or run a Match.
 */
export interface AuthoritativeAdmissionServiceV1 {
  admit(request: AuthoritativeAdmissionRequestV1): Promise<AuthoritativeAdmissionDecisionV1>;
}
