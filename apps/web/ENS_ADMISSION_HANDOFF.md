# ENS admission integration handoff

## Current frontend capability

`src/identity/ens.ts` uses viem 2.35.0 for ENS resolution. It checks the RPC chain ID against the selected Mainnet/Sepolia chain, captures one resolution block and its hash, and rejects inconsistent block responses. Custom RPC URLs are for read-only discovery only; an authoritative intake must use an operator-approved provider.

`src/identity/snapshot.ts` validates the complete v1 snapshot shape and requires the four submitted association records (participant, Governed Account, artifact commitment, artifact version) to match before capture. SHA-256 is a consistency digest, not proof of signer identity.

`src/identity/admission.ts` retains the `agentcapital.identity-admission.v1` local proof primitive. `src/identity/admission-v2.ts` adds a challenge-bound v2 proof with a 32-byte nonce, expiry, competition/Match/Seat context, ENS controller and Governed Account signatures, plus mandatory adapters for ENSv2 permission checks and durable replay prevention. The Public Client `verifyMessage` action supports EOA and ERC-1271 contract-account signatures. The ENS authority adapter must inspect the actual registry owner and resolver permissions at the captured block; name resolution and matching text records alone are not accepted as authority.

`src/identity/admission-service.ts` defines a versioned contract for the existing authoritative roster service. The browser-side verifier and per-Match uniqueness helper are not that service and cannot enforce global submission limits, prevent cross-device races, reserve Seats, or create an authoritative roster commitment.

## Required authoritative intake integration

This repository currently has no `TEAM_INTEGRATION_INTERFACE.md`, roster service, wallet signing flow, ENSv2 permission reader, challenge issuer, durable nonce store, or authoritative admission endpoint. Person A's intake service must:

1. Issue a one-time, expiring challenge for a specific authenticated participant, competition, Match, and server-assigned Seat.
2. Verify both signatures, the snapshot digest, all strict text-record associations, chain and block bindings, and the challenge context.
3. Use an operator-approved RPC to verify the ENSv2 registry owner or resolver permissions at the captured block; do not infer name ownership from the resolved address.
4. Atomically consume the challenge, enforce at most three submissions per participant, prevent duplicate participants and conflicting Seats, store immutable artifact and snapshot commitments, and commit the roster.
5. Export the verified roster identity sidecar alongside replay evidence without changing frozen replay or economic schemas.

The replay/profile adapter should match only the verified sidecar tuple `(competitionId, matchId, participantId, seatId, artifactCommitment, identitySnapshotSha256, governedAccount)`. The existing local directory is untrusted preview data and must never replace that tuple. No adapter is connected until the shared schema is supplied.

## Evidence not available in this checkout

No genuine AgentCapital ENS names or record writes are prepared. `scripts/ensv2/prepare-record-calls.mjs` prepares an owner-reviewed calldata plan for an already owned parent/resolver and one to six identities; it does not sign or broadcast. Sepolia writes, registration, or deployment require owner authorization and approved credentials, so this sprint performs no public transactions.

Live Sepolia resolution was completed against the read-only endpoint `https://ethereum-sepolia-rpc.publicnode.com` for `agentcapital.eth` with viem 2.35.0. Result: chain ID `11155111`; block `12277686`; block hash `0xd5ce1ad1d3eae253a5054044969e7f15486f5c90bcd70444d6d4af64d205a58a`; resolver `0x0000000000000000000000000000000000000000`; no resolved address; all five AgentCapital text records absent. The read succeeded, but `agentcapital.eth` is not configured as an AgentCapital ENS identity on Sepolia. Status: `ENS_LIVE_RESOLUTION_PASSED`; identity provisioning remains pending.

The team interface, U3/U4 replay and verification artifacts, and contract-backed ParticleCS evidence are not present in this checkout; the governance panel therefore remains fixture-only. See `ADMISSION_SERVICE_INTERFACE.md` and `FRONTEND_EVIDENCE_READINESS.md` for the precise integration boundary.
