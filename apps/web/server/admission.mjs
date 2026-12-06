import { createHash, randomBytes, randomUUID } from 'node:crypto';
import { DatabaseSync } from 'node:sqlite';
import { hashMessage, isAddress, isAddressEqual, parseAbi } from 'viem';
import { namehash } from 'viem/ens';
import { createAdmissionMessageV2, verifyAdmissionAuthorizationV2 } from '../src/identity/admission-v2.ts';
import { readEnsAuthority } from '../src/identity/ens-authority.ts';
import { canonicalJson, verifyIdentitySnapshot } from '../src/identity/snapshot.ts';

const accountAbi = parseAbi(['function isValidSignature(bytes32 hash, bytes signature) view returns (bytes4)']);
const rejected = (reason) => ({ status: 'REJECTED', reason });
const participantKey = (session) => session.participantId.toLowerCase();
const sha256 = (value) => createHash('sha256').update(canonicalJson(value)).digest('hex');
const sameAddress = (left, right) => isAddress(left ?? '') && isAddress(right ?? '') && isAddressEqual(left, right);

export async function verifyGovernedAccount(client, { address, message, signature }) {
  const code = await client.getCode({ address });
  if (!code || code === '0x') return false;
  const result = await client.readContract({
    address, abi: accountAbi, functionName: 'isValidSignature', args: [hashMessage(message), signature],
  });
  return result === '0x1626ba7e';
}

function binding(session) {
  return {
    participantId: session.participantId, competitionId: session.competitionId, matchId: session.matchId,
    chainId: session.chainId, seatId: session.seatId, agentId: session.agentId,
    governedAccount: session.governedAccount.toLowerCase(),
  };
}

function validSession(session) {
  return session && ['participantId', 'competitionId', 'matchId', 'agentId'].every((key) =>
    typeof session[key] === 'string' && session[key].length <= 256 &&
    session[key].length > 0 && session[key] === session[key].trim()) &&
    typeof session.seatId === 'string' && /^[0-5]$/.test(session.seatId) && [1, 11155111].includes(session.chainId) &&
    isAddress(session.governedAccount ?? '');
}

/** Session data must come from authentication and the scheduler on the server. */
export function openAdmissionService(filename, {
  clientForChain, approvedRegistries = {}, clock = () => Math.floor(Date.now() / 1000),
  readAuthority = readEnsAuthority, verifyAccount = verifyGovernedAccount,
}) {
  const db = new DatabaseSync(filename);
  db.exec(`
    PRAGMA busy_timeout = 5000;
    PRAGMA journal_mode = WAL;
    CREATE TABLE IF NOT EXISTS challenges (
      nonce TEXT PRIMARY KEY, binding TEXT NOT NULL, message TEXT NOT NULL,
      expires INTEGER NOT NULL, consumed INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE IF NOT EXISTS submissions (
      id TEXT PRIMARY KEY, nonce TEXT NOT NULL UNIQUE, competition TEXT NOT NULL,
      match_id TEXT NOT NULL, participant TEXT NOT NULL, seat TEXT NOT NULL,
      account TEXT NOT NULL, receipt TEXT NOT NULL, snapshot TEXT NOT NULL, proof TEXT NOT NULL,
      UNIQUE (competition, match_id, seat), UNIQUE (competition, match_id, participant)
    );
    CREATE INDEX IF NOT EXISTS submissions_by_participant ON submissions (competition, participant);
  `);

  async function issue(session, { snapshot, controller } = {}) {
    if (!validSession(session)) return rejected('AUTHENTICATION_OR_ASSIGNMENT_REQUIRED');
    if (!await verifyIdentitySnapshot(snapshot) || snapshot.participantId !== session.participantId ||
        snapshot.ens.chainId !== session.chainId || !sameAddress(snapshot.governedAccount, session.governedAccount)) {
      return rejected('IDENTITY_CONTEXT_MISMATCH');
    }
    if (!isAddress(controller ?? '')) return rejected('INVALID_CONTROLLER');
    const challenge = {
      ...binding(session), authorizedEnsController: controller,
      admissionNonce: '0x' + randomBytes(32).toString('hex'), expiresAtUnixSeconds: clock() + 300,
    };
    let message;
    try { message = createAdmissionMessageV2(snapshot, challenge); }
    catch { return rejected('INVALID_IDENTITY_RECORDS'); }
    db.prepare('DELETE FROM challenges WHERE expires <= ? AND consumed = 0').run(clock());
    db.prepare('INSERT INTO challenges (nonce, binding, message, expires) VALUES (?, ?, ?, ?)')
      .run(challenge.admissionNonce, canonicalJson(binding(session)), canonicalJson(message), challenge.expiresAtUnixSeconds);
    return { status: 'CHALLENGE_ISSUED', message };
  }

  function persist(session, proof, snapshot, authority) {
    db.exec('BEGIN IMMEDIATE');
    try {
      const consumed = db.prepare('UPDATE challenges SET consumed = 1 WHERE nonce = ? AND consumed = 0 AND expires > ?')
        .run(proof.admissionNonce, clock());
      if (!consumed.changes) return rejected('CHALLENGE_EXPIRED_OR_USED');
      const participant = participantKey(session);
      const previous = db.prepare('SELECT account FROM submissions WHERE competition = ? AND participant = ?')
        .all(session.competitionId, participant);
      if (previous.length >= 3) return rejected('SUBMISSION_LIMIT');
      if (previous.some((row) => !sameAddress(row.account, proof.governedAccount))) return rejected('ACCOUNT_ASSOCIATION_CONFLICT');
      const conflict = db.prepare('SELECT 1 FROM submissions WHERE competition = ? AND match_id = ? AND (seat = ? OR participant = ?)')
        .get(session.competitionId, session.matchId, session.seatId, participant);
      if (conflict) return rejected('SEAT_OR_PARTICIPANT_CONFLICT');

      const receipt = {
        schemaVersion: 'utopia.admitted-submission.v1', status: 'ADMITTED',
        ...binding(session), submissionId: randomUUID(), ensName: proof.agentName, namehash: namehash(proof.agentName),
        ensController: proof.authorizedEnsController, artifactCommitment: proof.artifactCommitment,
        artifactVersion: proof.artifactVersion, identitySnapshotSha256: proof.identitySnapshotSha256,
        admissionProofSha256: sha256(proof), ensAuthority: authority,
      };
      db.prepare('INSERT INTO submissions VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)')
        .run(receipt.submissionId, proof.admissionNonce, session.competitionId, session.matchId, participant,
          proof.seatId, proof.governedAccount, canonicalJson(receipt), canonicalJson(snapshot), canonicalJson(proof));
      db.exec('COMMIT');
      return receipt;
    } finally {
      if (db.isTransaction) db.exec('ROLLBACK');
    }
  }

  async function admit(session, { snapshot, proof } = {}) {
    if (!validSession(session)) return rejected('AUTHENTICATION_OR_ASSIGNMENT_REQUIRED');
    if (!proof || typeof proof.admissionNonce !== 'string') return rejected('INVALID_PROOF');
    const challenge = db.prepare('SELECT * FROM challenges WHERE nonce = ?').get(proof.admissionNonce);
    if (!challenge || challenge.consumed || challenge.expires <= clock()) return rejected('CHALLENGE_EXPIRED_OR_USED');
    const { ensControllerSignature, governedAccountSignature, ...message } = proof;
    if (challenge.binding !== canonicalJson(binding(session)) || challenge.message !== canonicalJson(message)) {
      return rejected('CHALLENGE_CONTEXT_MISMATCH');
    }
    if (!await verifyIdentitySnapshot(snapshot) || snapshot.snapshotSha256 !== proof.identitySnapshotSha256) {
      return rejected('INVALID_SNAPSHOT');
    }

    const client = clientForChain(session.chainId);
    if (!client) return rejected('NETWORK_UNAVAILABLE');
    let authority;
    let reason = 'INVALID_PROOF';
    const verifyClient = {
      getChainId: async () => {
        try { return await client.getChainId(); }
        catch (error) { reason = 'NETWORK_UNAVAILABLE'; throw error; }
      },
      verifyMessage: async (input) => {
        // If the identities share one address, enforce Account semantics for both proof fields.
        const account = sameAddress(input.address, proof.governedAccount);
        try {
          const valid = account ? await verifyAccount(client, input) : await client.verifyMessage(input);
          if (!valid) reason = account ? 'ACCOUNT_AUTHORIZATION_INVALID_OR_UNSUPPORTED' : 'INVALID_CONTROLLER_SIGNATURE';
          return valid;
        } catch {
          reason = account ? 'ACCOUNT_AUTHORIZATION_INVALID_OR_UNSUPPORTED' : 'INVALID_CONTROLLER_SIGNATURE';
          return false;
        }
      },
    };
    const valid = await verifyAdmissionAuthorizationV2(verifyClient, proof, snapshot, session, clock(), {
      isAuthorizedController: async () => {
        try { authority = await readAuthority(client, snapshot, proof.authorizedEnsController); }
        catch { reason = 'ENS_AUTHORITY_UNAVAILABLE'; return false; }
        const approved = approvedRegistries[session.chainId] ?? [];
        if (authority && approved.some((address) => sameAddress(address, authority.current.registry))) return true;
        reason = 'ENS_CONTROLLER_UNAUTHORIZED';
        return false;
      },
    }, {
      // The atomic write below checks and consumes the issued nonce again.
      consume: async (_scope, nonce) => nonce === proof.admissionNonce,
    });
    return valid ? persist(session, proof, snapshot, authority) : rejected(reason);
  }

  function exportRoster(competitionId, matchId) {
    const rows = db.prepare('SELECT receipt FROM submissions WHERE competition = ? AND match_id = ? ORDER BY seat')
      .all(competitionId, matchId);
    if (rows.length !== 6) throw new Error('The Match requires six admitted Seats before exporting an identity roster.');
    return {
      format: 'utopia-identity-roster/v1',
      seats: rows.map(({ receipt }) => {
        const item = JSON.parse(receipt);
        return {
          seatIndex: item.seatId, agentId: item.agentId, participantId: item.participantId, ensName: item.ensName,
          namehash: item.namehash, governedAccount: item.governedAccount, accountChainId: String(item.chainId),
          artifactSha256: '0x' + item.artifactCommitment, snapshotSha256: '0x' + item.identitySnapshotSha256,
        };
      }),
    };
  }

  return { issue, admit, exportRoster, close: () => db.close() };
}
