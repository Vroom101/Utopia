---
status: accepted (specification phase; event rules and eligible network still unverified)
---

# Season seed derived from a pre-announced future EVM block hash

An organizer-held salt, revealed after the roster is frozen, lets the organizer grind salts until the hidden Scenarios suit a favoured Submission, and gives them a withholding path. Instead, the target block number is fixed in the Season commitment before the block exists, and the master seed is `Keccak256(abi.encode(MASTER_SEED_DOMAIN, seasonCommitment, targetBlockHash))`. Anyone may finalize the seed once the hash is readable.

## Decision details

- The Season commitment fixes the roster, Ruleset, schedule policy and target block. All of it is frozen before the target block's hash is knowable, so no organizer-controlled input changes after the hash is known.
- Seed finalization is permissionless. It is valid only while `targetBlock < block.number <= targetBlock + 256` and the hash is non-zero. The hash and derived seed are stored on-chain.
- The target block is at least a Ruleset-defined minimum distance after the freeze transaction (draft: 20 blocks). The distance and the 256-block window are block counts, not wall-clock guarantees.
- If the window is missed, anyone may mark the Season `CANCELLED` and the cancellation is recorded on-chain. There is no re-roll and no substitute target block. A new Season needs a new identity and commitment.
- The ranked runner waits for the declared confirmation policy before using the seed.
- Scenario seeds derive from the master seed, stage and scenario index only, so every Submission faces identical exogenous random draws (realized economic outcomes can still differ, for example shock quantities that depend on live pool reserves). Per-Match Agent RNG seeds are derived separately.

## Considered options

- Organizer commit-reveal: rejected (grinding and withholding).
- External randomness provider: deferred; adds a dependency and may only matter for a sponsor bounty.

## Consequences

This reduces organizer seed-grinding but is not unbiased randomness. Block proposers can still influence a block hash. The organizer can still refuse to run a Season, withhold results, or abandon it. Reorgs can change the hash before finality. Keeper availability is a liveness assumption, not a guarantee. Public seeds are not secret evaluation inputs: they are knowable once finalized, and Artifacts are frozen beforehand for that reason.
