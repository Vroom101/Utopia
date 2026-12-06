import { createHash, randomBytes, randomUUID } from 'node:crypto';
import { DatabaseSync } from 'node:sqlite';
import { hashMessage, isAddress, isAddressEqual, parseAbi } from 'viem';
import { namehash, normalize } from 'viem/ens';
import { createAdmissionMessageV2, verifyAdmissionAuthorizationV2 } from '../src/identity/admission-v2.ts';
import { readEnsAuthority } from '../src/identity/ens-authority.ts';
import { canonicalJson, verifyIdentitySnapshot } from '../src/identity/snapshot.ts';

const accountAbi = parseAbi(['function isValidSignature(bytes32 hash, bytes signature) view returns (bytes4)']);
const rejected = (reason) => ({ status: 'REJECTED', reason });
const participantKey = (session) => session.participantId.toLowerCase();
const sha256 = (value) => createHash('sha256').update(canonicalJson(value)).digest('hex');
const sameAddress = (left, right) => isAddress(left ?? '') && isAddress(right ?? '') && isAddressEqual(left, right);
const ensChain = (session) => session.ensChainId ?? session.chainId;
const accountChain = (session) => session.accountChainId ?? session.chainId;

/** Explicit optional adapter for Accounts known to implement ERC-1271. Not a BasicAccount default. */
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
    ensChainId: ensChain(session), accountChainId: accountChain(session), seatId: session.seatId, agentId: session.agentId,
    governedAccount: session.governedAccount.toLowerCase(),
  };
}

function validSession(session) {
  return session && ['participantId', 'competitionId', 'matchId', 'agentId'].every((key) =>
    typeof session[key] === 'string' && session[key].length <= 256 &&
    session[key].length > 0 && session[key] === session[key].trim()) &&
    typeof session.seatId === 'string' && /^[0-5]$/.test(session.seatId) &&
    [1, 11155111].includes(ensChain(session)) && [31337, 11155111].includes(accountChain(session)) &&
    isAddress(session.governedAccount ?? '');
}

/** Session data must come from authentication and the scheduler on the server. */
export function openAdmissionService(filename, {
  clientForChain, approvedRegistries = {}, clock = () => Math.floor(Date.now() / 1000),
  readAuthority = readEnsAuthority, verifyAccount = async () => false,
  challengeTtlSeconds = 300, maxOutstandingChallenges = 3, challengeRateLimit = 10,
}) {
  if (typeof clientForChain !== 'function' || typeof verifyAccount !== 'function') throw new Error('Admission requires configured network and Account authorization adapters.');
  if (!Number.isInteger(challengeTtlSeconds) || challengeTtlSeconds < 1 || challengeTtlSeconds > 600 ||
      !Number.isInteger(maxOutstandingChallenges) || maxOutstandingChallenges < 1 || maxOutstandingChallenges > 10 ||
      !Number.isInteger(challengeRateLimit) || challengeRateLimit < 1 || challengeRateLimit > 100) throw new Error('Invalid admission challenge limits.');
  const db = new DatabaseSync(filename);

  // DatabaseSync.isTransaction is unavailable on supported older Node releases.
  // Track our own lifecycle and always attempt rollback without replacing the
  // original failure. Transactions never span async RPC or signature checks.
  function transaction(work) {
    let active = false;
    try {
      db.exec('BEGIN IMMEDIATE'); active = true;
      const result = work();
      db.exec(result?.status === 'REJECTED' ? 'ROLLBACK' : 'COMMIT'); active = false;
      return result;
    } catch (error) {
      if (active) { try { db.exec('ROLLBACK'); } catch { /* Preserve original error. */ } }
      throw error;
    }
  }

  try {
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
      CREATE TABLE IF NOT EXISTS challenge_issuance (
        participant TEXT NOT NULL, competition TEXT NOT NULL, issued INTEGER NOT NULL
      );
      CREATE INDEX IF NOT EXISTS challenge_issuance_by_participant ON challenge_issuance (competition, participant, issued);
    `);
    transaction(() => {
      const columns = new Set(db.prepare('PRAGMA table_info(submissions)').all().map(row => row.name));
      for (const [name, type] of [['account_chain', 'INTEGER'], ['ens_chain', 'INTEGER'], ['ens_namehash', 'TEXT']]) {
        if (!columns.has(name)) db.exec(`ALTER TABLE submissions ADD COLUMN ${name} ${type}`);
      }
      for (const row of db.prepare('SELECT id, receipt FROM submissions WHERE account_chain IS NULL OR ens_chain IS NULL OR ens_namehash IS NULL').all()) {
        const receipt = JSON.parse(row.receipt);
        const accountChainId = receipt.accountChainId ?? receipt.chainId;
        const ensChainId = receipt.ensChainId ?? receipt.chainId;
        if (!Number.isInteger(accountChainId) || !Number.isInteger(ensChainId) || typeof receipt.ensName !== 'string') throw new Error('Legacy admission cannot be safely migrated; operator review required.');
        db.prepare('UPDATE submissions SET account_chain = ?, ens_chain = ?, ens_namehash = ? WHERE id = ?')
          .run(accountChainId, ensChainId, namehash(normalize(receipt.ensName)), row.id);
      }
      // Existing duplicate legacy identities fail startup rather than silently
      // weakening uniqueness or rewriting admitted evidence.
      db.exec(`
        CREATE UNIQUE INDEX IF NOT EXISTS submissions_unique_account ON submissions (competition, match_id, account_chain, account COLLATE NOCASE);
        CREATE UNIQUE INDEX IF NOT EXISTS submissions_unique_ens ON submissions (competition, match_id, ens_chain, ens_namehash);
      `);
      const challengeColumns = new Set(db.prepare('PRAGMA table_info(challenges)').all().map(row => row.name));
      for (const name of ['participant', 'competition']) if (!challengeColumns.has(name)) db.exec(`ALTER TABLE challenges ADD COLUMN ${name} TEXT`);
      for (const row of db.prepare('SELECT nonce, binding FROM challenges WHERE participant IS NULL OR competition IS NULL').all()) {
        const context = JSON.parse(row.binding);
        db.prepare('UPDATE challenges SET participant = ?, competition = ? WHERE nonce = ?')
          .run(context.participantId.toLowerCase(), context.competitionId, row.nonce);
      }
      db.exec('CREATE INDEX IF NOT EXISTS challenges_by_participant ON challenges (competition, participant, consumed, expires)');
    });
  } catch (error) { db.close(); throw error; }

  async function issue(session, { snapshot, controller } = {}) {
    if (!validSession(session)) return rejected('AUTHENTICATION_OR_ASSIGNMENT_REQUIRED');
    if (!await verifyIdentitySnapshot(snapshot) || snapshot.participantId !== session.participantId ||
        snapshot.ens.chainId !== ensChain(session) ||
        snapshot.accountChainId !== undefined && snapshot.accountChainId !== accountChain(session) ||
        !sameAddress(snapshot.governedAccount, session.governedAccount)) {
      return rejected('IDENTITY_CONTEXT_MISMATCH');
    }
    if (!isAddress(controller ?? '')) return rejected('INVALID_CONTROLLER');
    const challenge = {
      ...binding(session), authorizedEnsController: controller,
      admissionNonce: '0x' + randomBytes(32).toString('hex'), expiresAtUnixSeconds: clock() + challengeTtlSeconds,
    };
    let message;
    try { message = createAdmissionMessageV2(snapshot, challenge); }
    catch { return rejected('INVALID_IDENTITY_RECORDS'); }
    return transaction(() => {
      const now = clock(), sessionBinding = canonicalJson(binding(session)), participant = participantKey(session);
      db.prepare('DELETE FROM challenges WHERE expires <= ?').run(now);
      db.prepare('DELETE FROM challenge_issuance WHERE issued <= ?').run(now - 60);
      if (db.prepare('SELECT COUNT(*) AS count FROM challenge_issuance WHERE competition = ? AND participant = ? AND issued > ?')
        .get(session.competitionId, participant, now - 60).count >= challengeRateLimit) return rejected('CHALLENGE_RATE_LIMIT');
      if (db.prepare('SELECT COUNT(*) AS count FROM challenges WHERE competition = ? AND participant = ? AND consumed = 0 AND expires > ?')
        .get(session.competitionId, participant, now).count >= maxOutstandingChallenges) return rejected('OUTSTANDING_CHALLENGE_LIMIT');
      if (db.prepare('SELECT COUNT(*) AS count FROM challenges').get().count >= 10000) return rejected('CHALLENGE_CAPACITY');
      db.prepare('INSERT INTO challenges (nonce, binding, message, expires, participant, competition) VALUES (?, ?, ?, ?, ?, ?)')
        .run(challenge.admissionNonce, sessionBinding, canonicalJson(message), challenge.expiresAtUnixSeconds, participant, session.competitionId);
      db.prepare('INSERT INTO challenge_issuance (participant, competition, issued) VALUES (?, ?, ?)')
        .run(participant, session.competitionId, now);
      return { status: 'CHALLENGE_ISSUED', message };
    });
  }

  function persist(session, proof, snapshot, authority) {
    return transaction(() => {
      const consumed = db.prepare('UPDATE challenges SET consumed = 1 WHERE nonce = ? AND consumed = 0 AND expires > ?')
        .run(proof.admissionNonce, clock());
      if (!consumed.changes) return rejected('CHALLENGE_EXPIRED_OR_USED');
      const participant = participantKey(session);
      const previous = db.prepare('SELECT account, account_chain FROM submissions WHERE competition = ? AND participant = ?')
        .all(session.competitionId, participant);
      if (previous.length >= 3) return rejected('SUBMISSION_LIMIT');
      if (previous.some((row) => row.account_chain !== accountChain(session) || !sameAddress(row.account, proof.governedAccount))) return rejected('ACCOUNT_ASSOCIATION_CONFLICT');
      const conflict = db.prepare('SELECT 1 FROM submissions WHERE competition = ? AND match_id = ? AND (seat = ? OR participant = ?)')
        .get(session.competitionId, session.matchId, session.seatId, participant);
      if (conflict) return rejected('SEAT_OR_PARTICIPANT_CONFLICT');
      const normalizedName = normalize(proof.agentName), identity = namehash(normalizedName);
      const duplicateAccount = db.prepare('SELECT 1 FROM submissions WHERE competition = ? AND match_id = ? AND account_chain = ? AND account = ? COLLATE NOCASE')
        .get(session.competitionId, session.matchId, accountChain(session), proof.governedAccount);
      if (duplicateAccount) return rejected('GOVERNED_ACCOUNT_CONFLICT');
      const duplicateEns = db.prepare('SELECT 1 FROM submissions WHERE competition = ? AND match_id = ? AND ens_chain = ? AND ens_namehash = ?')
        .get(session.competitionId, session.matchId, ensChain(session), identity);
      if (duplicateEns) return rejected('ENS_IDENTITY_CONFLICT');
      const receipt = {
        schemaVersion: 'utopia.admitted-submission.v1', status: 'ADMITTED',
        ...binding(session), submissionId: randomUUID(), ensName: normalizedName, namehash: identity,
        ensController: proof.authorizedEnsController, artifactCommitment: proof.artifactCommitment,
        artifactVersion: proof.artifactVersion, identitySnapshotSha256: proof.identitySnapshotSha256,
        admissionProofSha256: sha256(proof), ensAuthority: authority,
      };
      db.prepare(`INSERT INTO submissions (id, nonce, competition, match_id, participant, seat, account, receipt, snapshot, proof, account_chain, ens_chain, ens_namehash)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`)
        .run(receipt.submissionId, proof.admissionNonce, session.competitionId, session.matchId, participant,
          proof.seatId, proof.governedAccount.toLowerCase(), canonicalJson(receipt), canonicalJson(snapshot), canonicalJson(proof),
          accountChain(session), ensChain(session), identity);
      return receipt;
    });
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
    if (!await verifyIdentitySnapshot(snapshot) || snapshot.snapshotSha256 !== proof.identitySnapshotSha256) return rejected('INVALID_SNAPSHOT');
    const client = clientForChain(ensChain(session)), accountClient = clientForChain(accountChain(session));
    if (!client || !accountClient) return rejected('NETWORK_UNAVAILABLE');
    let authority;
    let reason = 'INVALID_PROOF';
    const verifyClient = {
      getChainId: async () => {
        try { return await client.getChainId(); }
        catch (error) { reason = 'NETWORK_UNAVAILABLE'; throw error; }
      },
      verifyMessage: async (input) => {
        try {
          const valid = await client.verifyMessage(input);
          if (!valid) reason = 'INVALID_CONTROLLER_SIGNATURE';
          return valid;
        } catch {
          reason = 'INVALID_CONTROLLER_SIGNATURE';
          return false;
        }
      },
    };
    const valid = await verifyAdmissionAuthorizationV2(verifyClient, proof, snapshot, { ...session, ...binding(session) }, clock(), {
      isAuthorizedController: async () => {
        try { authority = await readAuthority(client, snapshot, proof.authorizedEnsController); }
        catch { reason = 'ENS_AUTHORITY_UNAVAILABLE'; return false; }
        const approved = approvedRegistries[ensChain(session)] ?? [];
        if (authority && approved.some((address) => sameAddress(address, authority.current.registry))) return true;
        reason = 'ENS_CONTROLLER_UNAUTHORIZED'; return false;
      },
    }, { consume: async (_scope, nonce) => nonce === proof.admissionNonce }, {
      client: {
        getChainId: async () => {
          try {
            const chain = await accountClient.getChainId();
            if (chain !== accountChain(session)) reason = 'ACCOUNT_NETWORK_MISMATCH';
            return chain;
          } catch (error) { reason = 'NETWORK_UNAVAILABLE'; throw error; }
        },
      },
      verify: async (input) => {
        try {
          const valid = await verifyAccount(accountClient, { ...input, accountChainId: accountChain(session), session });
          if (!valid) reason = 'ACCOUNT_AUTHORIZATION_INVALID_OR_UNSUPPORTED';
          return valid;
        } catch { reason = 'ACCOUNT_AUTHORIZATION_INVALID_OR_UNSUPPORTED'; return false; }
      },
    });
    return valid ? persist(session, proof, snapshot, authority) : rejected(reason);
  }

  function exportRoster(competitionId, matchId) {
    const rows = db.prepare('SELECT receipt FROM submissions WHERE competition = ? AND match_id = ? ORDER BY seat')
      .all(competitionId, matchId);
    if (rows.length !== 6) throw new Error('The Match requires six admitted Seats before exporting an identity roster.');
    return { format: 'utopia-identity-roster/v1', seats: rows.map(({ receipt }) => {
      const item = JSON.parse(receipt);
      return {
        seatIndex: item.seatId, agentId: item.agentId, participantId: item.participantId, ensName: item.ensName,
        namehash: item.namehash, governedAccount: item.governedAccount, accountChainId: String(item.accountChainId ?? item.chainId),
        ensChainId: String(item.ensChainId ?? item.chainId),
        artifactSha256: '0x' + item.artifactCommitment, snapshotSha256: '0x' + item.identitySnapshotSha256,
      };
    }) };
  }
  return { issue, admit, exportRoster, close: () => db.close() };
}
