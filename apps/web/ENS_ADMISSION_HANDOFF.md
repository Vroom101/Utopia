# ENS admission integration handoff

## Current frontend capability

`src/identity/ens.ts` uses viem 2.35.0 for ENS resolution. It checks the RPC chain ID against the selected Mainnet/Sepolia chain, captures one resolution block and its hash, and rejects inconsistent block responses. Custom RPC URLs are for read-only discovery only; an authoritative intake must use an operator-approved provider.

`src/identity/snapshot.ts` validates the complete v1 snapshot shape and requires the four submitted association records (participant, Governed Account, artifact commitment, artifact version) to match before capture. SHA-256 is a consistency digest, not proof of signer identity.

`src/identity/admission.ts` defines the versioned `agentcapital.identity-admission.v1` sidecar and signs/verifies a canonical message binding competition ID, match ID, participant ID, Seat ID, chain, normalized ENS name, Governed Account, artifact commitment/version, ENS block and identity-snapshot digest. Its signature verification uses the selected chain's public client `verifyMessage`, supporting EOA and contract-account signature checks. Roster validation rejects duplicate participants and Seats while allowing two distinct participants to share an artifact hash.

## Required authoritative intake integration

This repository currently has no `TEAM_INTEGRATION_INTERFACE.md`, roster service, wallet signing flow, or authoritative admission endpoint. The client-side sidecar is not a roster and cannot prevent cross-browser duplicate admissions. Person A's intake service must:

1. Issue a one-time admission context/nonce for a competition and Match.
2. Verify the identity snapshot digest and all strict field associations.
3. Re-resolve the ENS records at an operator-approved RPC and validate the block evidence; do not infer name ownership from the resolved address.
4. Verify the Governed Account's signed association message on the expected chain, including EIP-1271 where the account is a contract.
5. Atomically enforce participant and Seat uniqueness and commit the admission sidecar digest to the immutable roster.
6. Export the roster identity sidecar alongside the replay without changing frozen replay or economic schemas.

The replay/profile adapter should match only the verified sidecar tuple `(competitionId, matchId, participantId, seatId, artifactCommitment, identitySnapshotSha256, governedAccount)`. The existing local directory is untrusted preview data and must never replace that tuple. No adapter is connected until the shared schema is supplied.

## Evidence not available in this checkout

No genuine AgentCapital ENS names or record writes are prepared. Sepolia writes require owner authorization and authorized credentials; this sprint performs no public writes. Live public-RPC resolution could not be completed from the build environment (DNS/network access to the viem default RPC failed), so live ENS resolution evidence remains outstanding. The team interface and contract-backed ParticleCS evidence have not been supplied; the current governance panel stays explicitly fixture-only.
