# Handoff to Person B (stable now; independent of the F1 Match-level ack)
Stable inputs (base da6b5df, unchanged by F1): 
- Operation identity: contracts/uniswap-v4/OPERATION_IDENTITY.md + vectors (swap/shock/binding_v2) and identity-rs; ExecutionBindingV2 digest rules.
- Market seam + two required authorizations (G3): docs/integrations/uniswap/TEAM_INTEGRATION_INTERFACE.md (DeploymentAuthority.executeSwap(attemptId, bindingDigest, CustodianOp); adapter = admitted swapOperator; Account↔Seat association AND Engine authorization over the exact CustodianOp digest; shocks are separate system operations).
- Receipt/recovery requirements: docs/integrations/uniswap/U2_SETTLEMENT_JOURNAL_SPEC.md, U4_START_GATE_SPEC.md.
- Evidence profile: docs/integrations/uniswap/U3U4_SHARED_EVIDENCE_PROFILE.md.
SEPARATION: the F1 Match-level acknowledgement (orchestrator-signed authorization to START a Match) is a different mechanism from ParticleCS EngineSwapAuthorizationV1 (per-operation Engine attestation). They are not merged; Person B's attestation work does not wait on the F1 ack format.
Do not modify Person B's branch (inspected base 264450928e03…).
