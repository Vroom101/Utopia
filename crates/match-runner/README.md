# Local Qualification with Anvil chain evidence

The runner plays a three-Match EXHIBITION Qualification with one entrant and five Baselines, one
Match per Tier. The registry lifecycle stops at `QUALIFICATION_COMMITTED`. Official Ranked
tournament completion is outside this integration. The driver omits `startFinal`,
`commitResults` and `finalize`.

## Prepare, play and publish

1. Run `match-runner season-inputs --agent-bin <exe>` and save its standard output. It contains the
   Ruleset, Calibration Report, Baseline Set and Schedule Policy digests, plus the two local
   Submission identities. Use these values to create and populate the Exhibition Season. The
   format matches `AGENTCAPITAL_SEASON_INPUTS` in the contract test. The second Submission is a
   rejected fixture, and the review-evidence digests are local placeholders.
2. On the live registry, close submissions, freeze, finalize the seed and start Qualification.
   Project those facts into a Revision 4 chain-evidence file with lifecycle `QUALIFICATION` and
   a null `qualificationCommitment`. Run
   `match-runner run --agent-bin <exe> --chain-evidence <qualification.json> --out <draft-dir>`.
   The runner checks the Season inputs, roster, seed derivation and receipt relationships before
   playing. The resulting `run-summary.json` contains `qualificationInputs` for the publisher.
3. Call `commitQualification` on that **same registry and Season** with those four digests and URI.
   Project the inclusion receipt and commitment into a fresh chain-evidence file. Run the same
   command with that file and a fresh output directory. The runner checks all four published
   digests against its output before writing the committed bundle. Use
   `match-runner verification-request --run <committed-dir>` to send the bundle and supplied
   chain facts to the independent verifier.

The publication phase must follow gameplay because the Qualification outputs depend on the seed.
A fresh run of the contract test starts a new chain and can change the target block hash, seed and
receipts. The registry files supply the chain facts to the offline runner and verifier. The Anvil
test checks those facts against fresh reads while Anvil is live.

## Automated integration

Run `cargo test --offline --locked -p match-runner --test anvil` with a workspace-external
`CARGO_TARGET_DIR`. The test requires Node and `anvil`, `cast` and `forge` under
`~/.foundry/bin`. It runs the existing contract test and checks that its fixture commitments
are rejected by the runner. It then starts a live registry with the runner's actual inputs and
publishes the computed Qualification. The same-chain driver reuses the contract test's projection
inside a temporary Anvil snapshot to read the pre-publication facts, then restores the
`QUALIFICATION` state before computing and publishing the real commitment. Run output and
tampered copies go under the system temporary directory's `w1` folder.

## Test harness executables

The Rust tests that play real Agents (`src/observation_agreement.rs`, `tests/e2e.rs`, `tests/differential_retail.rs`,
`tests/retail_chain.rs`, `tests/anvil.rs`) obtain `native-agent` and `verifier` from `tests/common/agent_binary.rs`.
No manual prebuild step and no earlier test is required. On first use in a test process the resolver runs
`cargo build --offline --locked -p <package> [--release] --target-dir <dir>` for the profile and Target directory
of the running test, and takes the executable path from Cargo's own JSON report. Cargo replaces an executable left
by an earlier source revision. The native Agent is then run against a retail 0.9 INIT and OBSERVATION, and
resolution fails with the executable path and SHA-256 unless every reply is a 0.9 frame ending in WAIT.
`AGENTCAPITAL_BIN_NATIVE_AGENT` and `AGENTCAPITAL_BIN_VERIFIER` still override the path; an overridden native Agent
is checked the same way. The prerequisites are the locked offline dependency cache and the pinned toolchain. Use
`--nocapture` to see the `harness:` line naming each resolved executable, profile, SHA-256 and source identity.
`tests/harness_native_agent.rs` holds the regression tests for this behaviour.
