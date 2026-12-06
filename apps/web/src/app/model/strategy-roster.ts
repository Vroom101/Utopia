// Verified Qual2 Seat -> native policy roster. A derived artifact, NOT part of the sealed publication.
// Native strategy identity only: it is never an ENS name and never proof of authenticated admission.

export const STRATEGY_ROSTER_FORMAT = 'utopia-qual2-seat-roster/v1';
export const STRATEGY_ROSTER_SHA256 = '6124f629f4294167efa4f9c364d62000cc28d39614d7bf4b518d27b12828aa9b';
export const QUAL2_PUBLICATION_SHA256 = '8e3a0fa8204d0ea5447b00132fb2423e07cbaac6e0a1c6116c6146a3f6ee1143';

export type RosterErrorCode = 'DIGEST' | 'FORMAT' | 'PUBLICATION_BINDING' | 'BUNDLE_BINDING' | 'ATTEMPT_BINDING' | 'SEATS' | 'REPLAY_BINDING';
export class RosterError extends Error {
  readonly code: RosterErrorCode;
  constructor(code: RosterErrorCode, message: string) { super(message); this.code = code; }
}

export interface RosterSeat { seat: string; policy: string; name: string; participantId: string; artifactSha256: string }
export interface StrategyRoster { seats: RosterSeat[]; names: Map<string, string>; sha256: string; publicationSha256: string; attemptId: string }

export async function sha256Hex(bytes: Uint8Array): Promise<string> {
  const digest = await crypto.subtle.digest('SHA-256', bytes as BufferSource);
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, '0')).join('');
}

/** `buy_and_hold` -> `Buy and Hold`: formatting only; which Seat gets which policy comes from the roster. */
export function policyName(policy: string): string {
  return policy.split('_').filter(Boolean).map((w, i) => (i > 0 && w === 'and' ? w : w[0]!.toUpperCase() + w.slice(1))).join(' ');
}

interface Inputs {
  rosterBytes: Uint8Array;
  publicationBytes: Uint8Array;
  ref: { attemptId?: unknown };
  replay: { seatOwnership: Array<Record<string, any>>; events: Array<{ type: string; payload: any }> };
  expectedRosterSha256?: string;
  expectedPublicationSha256?: string;
}

export async function verifyStrategyRoster(input: Inputs): Promise<StrategyRoster> {
  const rosterSha = await sha256Hex(input.rosterBytes);
  if (rosterSha !== (input.expectedRosterSha256 ?? STRATEGY_ROSTER_SHA256)) {
    throw new RosterError('DIGEST', `Roster digest ${rosterSha} does not match the expected roster digest.`);
  }
  let roster: any;
  try { roster = JSON.parse(new TextDecoder().decode(input.rosterBytes)); } catch { throw new RosterError('FORMAT', 'Roster is not valid JSON.'); }
  if (roster?.format !== STRATEGY_ROSTER_FORMAT || !Array.isArray(roster.seats)) throw new RosterError('FORMAT', 'Unsupported roster format.');

  const pubSha = await sha256Hex(input.publicationBytes);
  const expectedPub = input.expectedPublicationSha256 ?? QUAL2_PUBLICATION_SHA256;
  if (pubSha !== expectedPub || roster.publicationManifestSha256 !== pubSha) {
    throw new RosterError('PUBLICATION_BINDING', 'Roster is not bound to the supplied Qual2 publication manifest.');
  }
  const publication = JSON.parse(new TextDecoder().decode(input.publicationBytes));
  if (roster.bundleIndexSha256 !== publication.bundleIndexSha256) {
    throw new RosterError('BUNDLE_BINDING', 'Roster bundle index digest differs from the publication manifest.');
  }
  if (typeof roster.attemptId !== 'string' || roster.attemptId !== input.ref.attemptId) {
    throw new RosterError('ATTEMPT_BINDING', 'Roster attempt does not match the contract evidence reference.');
  }

  const owners = input.replay.seatOwnership;
  if (roster.seats.length !== owners.length) throw new RosterError('SEATS', `Roster lists ${roster.seats.length} Seats; the replay has ${owners.length}.`);
  const seen = new Set<number>();
  const policies = new Set<string>();
  const marks = new Map<string, string>(
    (input.replay.events.at(-1)?.type === 'MATCH_END' ? input.replay.events.at(-1)!.payload.finalMarks : [])
      .map((m: any): [string, string] => [String(m.seat), String(m.profitMgc)]));
  const seats: RosterSeat[] = roster.seats.map((entry: any) => {
    const index = entry?.seatIndex;
    if (!Number.isInteger(index) || index < 0 || index >= owners.length) throw new RosterError('SEATS', `Invalid Seat index ${String(index)}.`);
    if (seen.has(index)) throw new RosterError('SEATS', `Duplicate Seat ${index}.`);
    seen.add(index);
    const seat = String(index);
    const id = entry.seatId ?? {};
    if ([id.seatsJsonSeat, id.matchManifestSeatId, id.operationsSeatField].some((v) => v !== seat)) {
      throw new RosterError('SEATS', `Seat ${seat} identifiers disagree.`);
    }
    if (typeof entry.policy !== 'string' || !/^[a-z][a-z0-9_]*$/.test(entry.policy)) throw new RosterError('SEATS', `Seat ${seat} has no valid policy.`);
    if (policies.has(entry.policy)) throw new RosterError('SEATS', `Policy ${entry.policy} is assigned to more than one Seat.`);
    policies.add(entry.policy);
    const owner = owners[index]!;
    if (String(owner.seatId) !== seat || String(owner.participantId) !== id.matchManifestParticipantId) {
      throw new RosterError('REPLAY_BINDING', `Seat ${seat} does not match the replay's seat ownership.`);
    }
    if (owner.artifactSha256 !== entry.nativePolicyExecutableSha256) throw new RosterError('REPLAY_BINDING', `Seat ${seat} executable digest differs from the replay.`);
    if (marks.size && marks.get(seat) !== String(entry.profitMgc)) throw new RosterError('REPLAY_BINDING', `Seat ${seat} profit differs from the replay's final marks.`);
    return { seat, policy: entry.policy, name: policyName(entry.policy), participantId: String(owner.participantId), artifactSha256: entry.nativePolicyExecutableSha256 };
  });
  return { seats, names: new Map(seats.map((s): [string, string] => [s.seat, s.name])), sha256: rosterSha, publicationSha256: pubSha, attemptId: roster.attemptId };
}
