# Authoritative admission service interface

`src/identity/admission-v2.ts` defines the signed client proof. `src/identity/admission-service.ts` defines the versioned request and response contract for the existing competition roster service. Neither browser storage nor `validateAdmissionRosterV2()` is authoritative.

## Required verification and atomic write

The service receives the participant identity from its authenticated session, not from a client-supplied claim. It must:

1. Match the proof's participant, competition, Match, and Seat to the authenticated session and a server-issued challenge.
2. Check the challenge expiry, bind its 32-byte nonce to the full context, and consume it exactly once in the same transaction that writes the admission.
3. Verify the snapshot digest, record comparisons, chain, block number, and block hash.
4. At the captured ENSv2 block, identify the relevant registry and resolver for the normalized name. Confirm that the signing controller was the token owner or had the required scoped permissions to update the AgentCapital identity text records. A resolved address or matching text record alone is not ownership proof.
5. Verify both the ENS controller and Governed Account signatures over the domain-separated proof. The verifier uses viem's Public Client `verifyMessage` action, which supports EOAs and ERC-1271 smart-contract accounts.
6. Enforce the maximum of three submissions per authenticated participant, one participant per Match, one participant per Seat, and the competition's Seat assignment. These checks require global, transactional storage.
7. Store the admitted artifact commitment and snapshot digest immutably, then calculate and return the roster commitment.

Concurrent submissions must be protected by database uniqueness constraints or an equivalent serializable transaction. Checking a client-side list before insertion does not prevent races or cross-device duplicates. Distinct participants may submit identical artifact hashes unless the competition's approved rules explicitly prohibit it.

## Current boundary

The repository contains the browser-side proof format and verifier adapter interfaces, but no authenticated admission endpoint, ENSv2 registry-permission reader, challenge issuer, durable nonce store, or runner integration. Therefore the service interface is prepared for handoff; it does not claim authoritative admissions, Seat assignment, the three-submission limit, or a roster commitment. The existing `agentcapital.identity-admission.v1` proof remains a local verification primitive and must not be submitted as an authoritative admission.

The interface is ready for reconciliation with Person A's `TEAM_INTEGRATION_INTERFACE.md`. That file and the U3/U4 evidence are not present in this checkout; no alternate Match runner is introduced here.
