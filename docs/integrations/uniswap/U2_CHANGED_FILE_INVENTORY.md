# U2 changed-file inventory

Comparison baseline `c3d9046` (U1 closure). HEAD matches that baseline. `Modified` means a tracked difference from the baseline. `New` means an untracked, non-ignored file at inspection or this inventory itself. Older U2 files can be new in Git and independently frozen at a U2 checkpoint.

Sources were `git status --short`, `git diff --stat c3d9046`, `git ls-files --others --exclude-standard`, and a scoped `git diff --name-status c3d9046`. The tracked stat reports seven files. The listings expand untracked directories to individual files. Paths are repository-relative or relative to the prefix above a listing. Ignored caches and build outputs are outside this Git inventory. Both closure notes are included.

Git completed with a warning that the user-level `.config/git/ignore` could not be read. The untracked list reflects the ignore rules available to Git in the workspace. This is a point-in-time view during independent review.

The handoff records CP2, CP3 and CP4 as passed in their stated scopes. CP5 and the focused CP5b re-review are `PASS_WITH_FINDINGS`. CP5b N1, an intermittent recovery-case failure, remains pending disposition in the handoff. This inventory records those verdicts. EXECUTION_NOT_VERIFIED, UNCALIBRATED and RANKED_NOT_AUTHORIZED remain in effect. [Handoff](U2_HANDOFF.md), [Parity report](U2_INTEGRATION_PARITY_REPORT.md), [CP5b review](evidence/U2_CP5B_REREVIEW_REPORT.md)

## Protected and frozen paths

SHA-256 prefixes were checked against the files at inspection. `Unchanged` refers to the U1 baseline for the original contracts and vectors, and to the recorded U2 qualification hash for U2 additions.

| Path under `contracts/uniswap-v4/` | SHA-256 prefix | Status |
| --- | --- | --- |
| `src/AgentCapitalMarketHook.sol` | `849129c3` | unchanged |
| `src/AgentCapitalSwapRouter.sol` | `2b00d67a` | unchanged |
| `src/OperationIdentity.sol` | `3bbf814b` | unchanged |
| `src/tokens/ControlledGameToken.sol` | `07cdc6d9` | unchanged |
| `test/vectors/swap_vectors.json` | `a4965ba9` | unchanged |
| `test/vectors/arithmetic_vectors.json` | `54bb4c1e` | unchanged |
| `test/vectors/sequence_vectors.json` | `7729e92e` | unchanged |
| `test/vectors/shock_vectors.json` | `e0ce8916` | unchanged |
| `identity-rs/vectors.json` | `6d17429c` | unchanged |
| `test/vectors/historical/swap_vectors.v0_provisional_exact_out.json` | `71c429ac` | unchanged |
| `test/vectors/binding_vectors.json` | `239c3994` | unchanged |
| `test/vectors/binding_v2_vectors.json` | `4b10ec2c` | unchanged |
| `test/vectors/historical/binding_vectors.v1_original_pre_f1.json` | `a7d16bd1` | unchanged |
| `market-settlement/src/journal.rs` | `b0ce60b1` | unchanged |
| `market-settlement/Cargo.lock` | `f6ff982f` | unchanged |

`test/vectors/historical/README.md` also has no Git change from the baseline.

Path-scoped Git status, baseline name-status, and untracked listings were empty for `crates/`, root `Cargo.toml` and `Cargo.lock`, `schemas/`, `interfaces/`, the paths named by `docs/normative/B0_FREEZE_HASHES.txt`, and the checked fixture and policy paths. B0 artifacts, P20 Ruleset and fixtures, and native policy (`crates/native-agent/`) are unchanged. The integrity manifests through V6 and existing V7 calibration evidence are unchanged. The proposed V7 integrity-manifest bump has no file in this checkout. [B0 inventory](../../normative/B0_FREEZE_HASHES.txt), [U2 design](U2_ENGINE_INTEGRATION_DESIGN.md)

## Solidity sources

**New.** Attempt admission and lifecycle, custody, tokens, and V1/V2 identity and binding libraries. Reviewed U2 implementation. The protected U1 sources are listed separately. CP2 review and F-1 correction, then V2, custody and shock reconciliation before and during CP4a.

- **New** `contracts/uniswap-v4/src/DeploymentAuthority.sol`
- **New** `contracts/uniswap-v4/src/SettlementCustodian.sol`
- **New** `contracts/uniswap-v4/src/lib/ExecutionBindingV1.sol`
- **New** `contracts/uniswap-v4/src/lib/ExecutionBindingV2.sol`
- **New** `contracts/uniswap-v4/src/lib/MatchIdentityV1.sol`
- **New** `contracts/uniswap-v4/src/tokens/AttemptToken.sol`

## Foundry tests

**New and modified.** Attempt fixture and tests for identity, admission, custody, shocks, bypasses, vectors and gas. Reviewed test snapshot. Original vectors are protected separately. CP2 through CP4a and the recorded CP5 orchestrator regression.

- **New** `contracts/uniswap-v4/test/AttemptFixture.sol`
- **Modified** `contracts/uniswap-v4/test/MatchIdentity.sol`
- **New** `contracts/uniswap-v4/test/U2CBindingV2.t.sol`
- **New** `contracts/uniswap-v4/test/U2CBypass.t.sol`
- **New** `contracts/uniswap-v4/test/U2CCustody.t.sol`
- **New** `contracts/uniswap-v4/test/U2CDeploymentAuthorization.t.sol`
- **New** `contracts/uniswap-v4/test/U2CGas.t.sol`
- **New** `contracts/uniswap-v4/test/U2CQualification.t.sol`
- **New** `contracts/uniswap-v4/test/U2CShockOp.t.sol`
- **New** `contracts/uniswap-v4/test/U2CShockVectorsThroughAuthority.t.sol`
- **New** `contracts/uniswap-v4/test/U2CVectorsThroughAuthority.t.sol`

## Solidity and identity vectors

**New in Git.** Independent V1 and V2 binding vectors and the preserved pre-F1 V1 snapshot. Frozen at the recorded U2 hashes. Baseline U1 vectors are listed separately. CP2 binding correction and CP4a/CP5 integrity checks.

- **New** `contracts/uniswap-v4/test/vectors/binding_v2_vectors.json`
- **New** `contracts/uniswap-v4/test/vectors/binding_vectors.json`
- **New** `contracts/uniswap-v4/test/vectors/historical/binding_vectors.v1_original_pre_f1.json`

## Deployment scripts and manifests

**New.** Local input, Solidity/PowerShell deployment and generated local attempt manifests. Reviewed deployment implementation and local evidence. CP4a deploy/admit and Rust digest comparison, with CP4b live deployments. The CP5 reviewer listed an end-to-end wrapper rerun as unverified.

- **New** `contracts/uniswap-v4/script/Deploy-U2Attempt.ps1`
- **New** `contracts/uniswap-v4/script/DeployU2Attempt.s.sol`
- **New** `contracts/uniswap-v4/script/u2-attempt.local.json`
- **New** `contracts/uniswap-v4/script/u2-attempt.manifest.json`
- **New** `contracts/uniswap-v4/script/u2-attempt.manifest.qual.json`

## identity-rs

**New and modified.** Rust V1/V2 binding derivation, generators and vector regeneration coverage. Reviewed identity implementation. The original identity vectors are frozen. CP2 binding work, CP4a V2 comparison and CP5 regression.

- **New** `contracts/uniswap-v4/identity-rs/examples/gen_binding_v2_vectors.rs`
- **New** `contracts/uniswap-v4/identity-rs/examples/gen_binding_vectors.rs`
- **New** `contracts/uniswap-v4/identity-rs/src/binding.rs`
- **Modified** `contracts/uniswap-v4/identity-rs/src/lib.rs`
- **New** `contracts/uniswap-v4/identity-rs/tests/binding_v2_regen.rs`

## market-settlement sources

**New in Git.** Engine-plan orchestration, journal and recovery, shock guards, ABI and real Anvil receipt verification. Reviewed implementation. journal.rs is independently frozen at b0ce60b1, unchanged from CP3. CP3 journal and state machine, CP4a interface, CP4b live parity/recovery and CP5 provenance and EngineStart review.

- **New** `contracts/uniswap-v4/market-settlement/src/canon.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/chain.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/chain/abi.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/chain/anvil/mod.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/chain/anvil/receipt.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/chain/anvil/rpc.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/core.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/engine_start.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/fixtures.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/journal.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/lib.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/manifest.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/orchestrator.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/port.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/shocks.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/storage.rs`
- **New** `contracts/uniswap-v4/market-settlement/src/testchain.rs`

## market-settlement tests

**New in Git.** Engine parity, recovery, live qualification, RPC faults and mutation regressions. Reviewed tests and fixture support. The CP5b recovery case N1 remains open in the handoff. CP3 Rust regressions, CP4a/C4b interface and real-Anvil tests, and CP5/5b finding and mutation coverage.

- **New** `contracts/uniswap-v4/market-settlement/tests/anvil_live.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/anvil_live/c4b2.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/anvil_live/rpc_faults.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/c4a.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/common/mod.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/core_ops.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/followup.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/gate_and_funding.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/guard.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/journal.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/orchestrator.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/parity.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/qualification.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/recovery.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/review_r2.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/review_r3.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/review_r3b.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/review_r3c.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/review_r3d.rs`
- **New** `contracts/uniswap-v4/market-settlement/tests/shocks.rs`

## market-settlement crate and tooling

**New.** Standalone crate metadata, verification example, usage notes and mandatory live gate. Local tooling and lock snapshot. Cargo.lock matches its recorded U2 hash. CP3 crate, CP4a deploy digest example and CP5 F3 four-outcome live qualification.

- **New** `contracts/uniswap-v4/market-settlement/Cargo.lock`
- **New** `contracts/uniswap-v4/market-settlement/Cargo.toml`
- **New** `contracts/uniswap-v4/market-settlement/README.md`
- **New** `contracts/uniswap-v4/market-settlement/examples/verify_deployment.rs`
- **New** `contracts/uniswap-v4/market-settlement/verify-live.ps1`

## Foundry configuration and component docs

**Modified.** Foundry file-access/ignore configuration and U2 gas, identity and security documentation. Reviewed configuration and reference docs. The protected Solidity and vector hashes are listed separately. CP2 through CP5 for the applicable implementation subjects. Docs record context and results.

- **Modified** `contracts/uniswap-v4/.gitignore`
- **Modified** `contracts/uniswap-v4/GAS.md`
- **Modified** `contracts/uniswap-v4/OPERATION_IDENTITY.md`
- **Modified** `contracts/uniswap-v4/SECURITY_NOTES.md`
- **Modified** `contracts/uniswap-v4/foundry.toml`

## Integration and closure docs

**New.** U2 specifications, reports and handoff, plus U3/U4 and sponsor/demo briefs and closure notes. Documentation. The closure notes record the reviewed state. U2 reports cite their applicable checkpoints. Forward briefs and closure notes carry no implementation qualification.

- **New** `docs/integrations/uniswap/COMPETITIVE_INTEGRITY_AND_ONLINE_ARCHITECTURE_BRIEF.md`
- **New** `docs/integrations/uniswap/ENSV2_INTEGRATION_BRIEF.md`
- **New** `docs/integrations/uniswap/PARTICLECS_INTEGRATION_BRIEF.md`
- **New** `docs/integrations/uniswap/SPONSOR_INTEGRATION_FORWARD_PLAN.md`
- **New** `docs/integrations/uniswap/U2_CHANGED_FILE_INVENTORY.md`
- **New** `docs/integrations/uniswap/U2_DEPLOYMENT_AUTHORIZATION_SPEC.md`
- **New** `docs/integrations/uniswap/U2_ENGINE_INTEGRATION_DESIGN.md`
- **New** `docs/integrations/uniswap/U2_FEE_AND_FUNDING_REPORT.md`
- **New** `docs/integrations/uniswap/U2_HANDOFF.md`
- **New** `docs/integrations/uniswap/U2_INTEGRATION_PARITY_REPORT.md`
- **New** `docs/integrations/uniswap/U2_NEXT_STEPS_NOTES.md`
- **New** `docs/integrations/uniswap/U2_PRODUCTION_CUSTODY_SPEC.md`
- **New** `docs/integrations/uniswap/U2_SECURITY_REVIEW.md`
- **New** `docs/integrations/uniswap/U2_SESSION_PROGRESS_REPORT.md`
- **New** `docs/integrations/uniswap/U2_SETTLEMENT_JOURNAL_SPEC.md`
- **New** `docs/integrations/uniswap/U3_IMPLEMENTATION_BRIEF.md`
- **New** `docs/integrations/uniswap/U4_MATCH_INTEGRATION_BRIEF.md`

## Foundry broadcast evidence

**New.** Generated local-chain deployment receipts and broadcast archives under chain ID 31337. Historical evidence paths outside the frozen implementation. Supports CP4a/C4b and local CP5 runs. Individual archive checkpoint attribution is unknown.

All files below are **new** under `contracts/uniswap-v4/broadcast/DeployU2Attempt.s.sol/31337/`.

```text
run-1796463698849.json
run-1796464035469.json
run-1796464636598.json
run-1796464787947.json
run-1796464797841.json
run-1796464807746.json
run-1796464918509.json
run-1796464922328.json
run-1796464934271.json
run-1796464940027.json
run-1796464948112.json
run-1796464955709.json
run-1796465067792.json
run-1796465072706.json
run-1796465083588.json
run-1796465091155.json
run-1796465100616.json
run-1796465111615.json
run-1796465119985.json
run-1796465216305.json
run-1796465222273.json
run-1796465233829.json
run-1796465242992.json
run-1796465252477.json
run-1796465262675.json
run-1796465274067.json
run-1796465284229.json
run-1796465594330.json
run-1796465600733.json
run-1796465613145.json
run-1796465619416.json
run-1796465629258.json
run-1796465642150.json
run-1796465649868.json
run-1796465654665.json
run-1796466102568.json
run-1796466108107.json
run-1796466113701.json
run-1796466120096.json
run-1796466125968.json
run-1796466132049.json
run-1796466138452.json
run-1796466145143.json
run-1796466152172.json
run-1796466160645.json
run-1796466167578.json
run-1796466244265.json
run-1796466255462.json
run-1796466302222.json
run-1796466308146.json
run-1796466314359.json
run-1796466319886.json
run-1796466326368.json
run-1796466333117.json
run-1796466338609.json
run-1796466345874.json
run-1796466351072.json
run-1796466357573.json
run-1796466365183.json
run-1796466371116.json
run-1796466378583.json
run-1796466391193.json
run-1796466397214.json
run-1796466406759.json
run-1796466414331.json
run-1796466421529.json
run-1796466430892.json
run-1796466441550.json
run-1796466449670.json
run-1796466740965.json
run-1796466746425.json
run-1796466751550.json
run-1796466763188.json
run-1796466770625.json
run-1796466775952.json
run-1796466781824.json
run-1796466793191.json
run-1796466799645.json
run-1796466805554.json
run-1796466812222.json
run-1796466818622.json
run-1796466826345.json
run-1796466833130.json
run-1796466841653.json
run-1796466848492.json
run-1796466857698.json
run-1796466866370.json
run-1796466883133.json
run-1796466887866.json
run-1796466896675.json
run-1796478220735.json
run-1796478243027.json
run-1796478435553.json
run-1796478577293.json
run-1796478591706.json
run-1796478606787.json
run-1796478621086.json
run-1796478634402.json
run-1796478648889.json
run-1796478662400.json
run-1796478678163.json
run-1796478692712.json
run-1796478707460.json
run-1796478729243.json
run-1796478744900.json
run-1796478763406.json
run-1796478795359.json
run-1796478809673.json
run-1796478832004.json
run-1796478848631.json
run-1796478861717.json
run-1796478876476.json
run-1796478890553.json
run-1796478915206.json
run-1796478929205.json
run-1796479203618.json
run-1796479219182.json
run-1796479235453.json
run-1796479252193.json
run-1796479267288.json
run-1796479282696.json
run-1796479297756.json
run-1796479314539.json
run-1796479330476.json
run-1796479349840.json
run-1796479366215.json
run-1796479382035.json
run-1796479397864.json
run-1796479409564.json
run-1796479421706.json
run-1796479443773.json
run-1796479461565.json
run-1796479474021.json
run-1796479506265.json
run-1796479527389.json
run-1796479551817.json
run-1796479570404.json
run-1796480038827.json
run-1796480227694.json
run-1796480246733.json
run-1796480401983.json
run-1796480412103.json
run-1796480732093.json
run-1796480744532.json
run-1796480757141.json
run-1796480769339.json
run-1796480783728.json
run-1796480797807.json
run-1796480811468.json
run-1796480826037.json
run-1796480840401.json
run-1796480854085.json
run-1796480872246.json
run-1796480885843.json
run-1796480900782.json
run-1796480929948.json
run-1796480944788.json
run-1796480958803.json
run-1796480977838.json
run-1796480994156.json
run-1796481005100.json
run-1796481016599.json
run-1796481027447.json
run-1796481040313.json
run-1796481056025.json
run-1796481071932.json
run-1796481132222.json
run-1796481164501.json
run-1796481177621.json
run-1796481202007.json
run-1796481217102.json
run-1796481231721.json
run-1796481247519.json
run-1796481263136.json
run-1796481279613.json
run-1796481294873.json
run-1796481310045.json
run-1796481324634.json
run-1796481337867.json
run-1796481351702.json
run-1796481367055.json
run-1796481386151.json
run-1796481400982.json
run-1796481420394.json
run-1796481430648.json
run-1796481447681.json
run-1796481467964.json
run-1796481493388.json
run-1796481512671.json
run-1796481526629.json
run-1796482285289.json
run-1796482306955.json
run-1796482318843.json
run-1796482331536.json
run-1796482343649.json
run-1796482355746.json
run-1796482367062.json
run-1796482379389.json
run-1796482391060.json
run-1796482403457.json
run-1796482419497.json
run-1796482432821.json
run-1796482449342.json
run-1796482473764.json
run-1796482483472.json
run-1796482514441.json
run-1796482527873.json
run-1796482539320.json
run-1796482550938.json
run-1796482564518.json
run-1796482577508.json
run-1796482595914.json
run-1796482623149.json
run-1796482637289.json
run-1796482872641.json
run-1796482887305.json
run-1796482901740.json
run-1796482917097.json
run-1796482930997.json
run-1796482945382.json
run-1796482959983.json
run-1796482975162.json
run-1796482989758.json
run-1796483004856.json
run-1796483024514.json
run-1796483040524.json
run-1796483057006.json
run-1796483091363.json
run-1796483109814.json
run-1796483123729.json
run-1796483146992.json
run-1796483164596.json
run-1796483176162.json
run-1796483191099.json
run-1796483212629.json
run-1796483238487.json
run-1796483258418.json
run-1796483274314.json
run-latest.json
run-latest.recovery.lock
```

## Review and test evidence

**New.** Independent review reports, probes, raw test logs, transaction evidence, mutation results and hash records. Evidence snapshots. Preserve raw files and recorded hashes. CP2 through CP5b where identified by the report or run. Unattributed auxiliary runs carry no separate qualification claim.

The raw directories `U2_C4B_evidence/run-48192/` and `U2_C4B_evidence/run-8996/` exist. CP5 reviewer INFO I5 identifies them as unreferenced. The reviewer report mentions their names. The parity report cites other runs. [CP5 reviewer report](evidence/U2_CP5_REVIEWER_REPORT.md)

Recorded attribution for the main bundles includes `run-46968` (C4b-1), `run-53080` (C4b-2), `run-29700` (CP5 live early-shock check) and `run-43800` (CP5 owner closure live verification). Other run folders remain raw evidence unless linked to a particular check in the reports.

### `docs/integrations/uniswap/evidence/`

All listed paths are **new** relative to the directory above.

```text
U2_A1A3_green_after_fix.log.txt
U2_A1A3_mutations.log.txt
U2_A1A3_red_before_fix.log.txt
U2_CODEX_R2A_probes.rs.txt
U2_CODEX_R2A_probes_after_fix.log.txt
U2_CODEX_R2A_probes_before_fix.log.txt
U2_CODEX_R2B_probes.rs.txt
U2_CODEX_R2B_probes_before_fix.log.txt
U2_CP2_REVIEWER_B_REPORT.md
U2_CP3_CORRECTION_REVIEW_REPORT.md
U2_CP5B_REREVIEW_REPORT.md
U2_CP5_MUTATION_DISPOSITION.md
U2_CP5_REVIEWER_REPORT.md
U2_F2_red_before_fix.log.txt
U2_F2_red_characterization.t.sol.txt
U2_FAE_fix_task_and_report.txt
U2_N1N4_fix_task_and_report.txt
U2_R3_REREVIEW2_probe_rr2.rs.txt
U2_V2_red_before_fix.log.txt
U2_V2_red_characterization.t.sol.txt
U2_WORKSTREAM_A_FAE_REVIEW_REPORT.md
U2_review_r3.rs.before_A1A3.txt
```

### `docs/integrations/uniswap/evidence/U2_ABORTED_V2_DRAFT/`

All listed paths are **new** relative to the directory above.

```text
U2CBindingV2.t.sol.txt
patch1_U2CDeploymentAuthorization.txt
patch2_identity_binding_rs.txt
pre_removal.sha256.txt
task.txt
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-2004/`

All listed paths are **new** relative to the directory above.

```text
shock-order/anvil.stderr.log
shock-order/early-future-shock-mined.json
shock-order/early-shock-refused-on-resume.json
shock-order/late-earlier-shock-mined.json
shock-order/late-out-of-order-refused.json
shock-order/missing-shock-refused.json
shock-order/shock-order-broadcast.json
shock-order/shock-order-deployment.json
shock-order/shock-order-forge.log
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-20128/`

All listed paths are **new** relative to the directory above.

```text
admission-guards/anvil-process.json
admission-guards/anvil.stderr.log
admission-guards/invalid-genesis-live-authority-forge.log
admission-guards/invalid-genesis-live-authority.json
admission-guards/r3-duplicate-shocks-forge.log
admission-guards/r3-duplicate-shocks.json
admission-guards/r4-outside-authorized-range-forge.log
admission-guards/r4-outside-authorized-range.json
admission-guards/r4-outside-scenario-forge.log
admission-guards/r4-outside-scenario.json
admission-guards/uint128-genesis-overflow-forge.log
admission-guards/uint128-genesis-overflow.json
authorization/altered.json
authorization/anvil-process.json
authorization/anvil.stderr.log
authorization/authorization-broadcast.json
authorization/authorization-deployment.json
authorization/authorization-forge.log
authorization/fenced-binding.json
authorization/invalid-genesis.json
authorization/missing-binding.json
authorization/owner-fences-attempt.json
authorization/same-domain-re-admission.json
authorization/same-domain-redeployment-forge.log
authorization/same-domain-redeployment.json
authorization/unauthorized-admission.json
authorization/unauthorized-first-turn.json
authorization/wrapped-slippage-transaction.json
cash-and-fees/anvil-process.json
cash-and-fees/anvil.stderr.log
cash-and-fees/fees-broadcast.json
cash-and-fees/fees-deployment.json
cash-and-fees/fees-forge.log
cash-and-fees/insufficient-and-no-fee-cash.json
cp5-engine-start/anvil-process.json
cp5-engine-start/anvil.stderr.log
cp5-engine-start/cp5-engine-start-broadcast.json
cp5-engine-start/cp5-engine-start-deployment.json
cp5-engine-start/cp5-engine-start-forge.log
engine/anvil-process.json
engine/anvil.stderr.log
engine/drain-and-repeated-swaps-engine.json
engine/drain-and-repeated-swaps-op-1.json
engine/drain-and-repeated-swaps-op-2.json
engine/drain-and-repeated-swaps-op-3.json
engine/economic-rejections-without-tx.json
engine/engine-broadcast.json
engine/engine-deployment.json
engine/engine-forge.log
engine/injection-and-raw-part-sells-engine.json
engine/injection-and-raw-part-sells-op-1.json
engine/injection-and-raw-part-sells-op-2.json
engine/injection-and-raw-part-sells-op-3.json
engine/minimum-max-and-padded-buy-engine.json
engine/minimum-max-and-padded-buy-op-1.json
engine/minimum-max-and-padded-buy-op-2.json
engine/minimum-max-and-padded-buy-op-3.json
expiry/anvil-process.json
expiry/anvil.stderr.log
expiry/expired-infrastructure-failure.json
expiry/expired-operation-retry-engine.json
expiry/expired-operation-retry-op-1.json
expiry/expiry-broadcast.json
expiry/expiry-deployment.json
expiry/expiry-forge.log
later-first-turn/anvil-process.json
later-first-turn/anvil.stderr.log
later-first-turn/consecutive-zero-injection-engine.json
later-first-turn/consecutive-zero-injection-op-1.json
later-first-turn/duplicate-shock-reverted.json
later-first-turn/duplicate-slot-refused-before-signing.json
later-first-turn/later-broadcast.json
later-first-turn/later-deployment.json
later-first-turn/later-forge.log
later-first-turn/reserve-bound-without-transaction.json
later-first-turn/zero-injection-and-reserve-bound-engine.json
later-first-turn/zero-injection-and-reserve-bound-op-1.json
mutation-rpc-guards/anvil-process.json
mutation-rpc-guards/anvil.stderr.log
mutation-rpc-guards/rpc-guards-broadcast.json
mutation-rpc-guards/rpc-guards-deployment.json
mutation-rpc-guards/rpc-guards-forge.log
mutation-rpc-guards/rpc-refusals.json
pending-outcome/anvil-process.json
pending-outcome/anvil.stderr.log
pending-outcome/pending-broadcast.json
pending-outcome/pending-deployment.json
pending-outcome/pending-forge.log
pending-outcome/pending-outcome-unknown.json
recovery-adopt-hash/adopt-hash-broadcast.json
recovery-adopt-hash/adopt-hash-deployment.json
recovery-adopt-hash/adopt-hash-forge.log
recovery-adopt-hash/adopted-before-apply.json
recovery-adopt-hash/anvil-process.json
recovery-adopt-hash/anvil.stderr.log
recovery-boundaries/after-application-before-journal-broadcast.json
recovery-boundaries/after-application-before-journal-deployment.json
recovery-boundaries/after-application-before-journal-forge.log
recovery-boundaries/after-application-before-journal/operation-1.json
recovery-boundaries/after-application-before-journal/operation-2.json
recovery-boundaries/after-application-before-journal/recovery.json
recovery-boundaries/after-reservation-broadcast.json
recovery-boundaries/after-reservation-deployment.json
recovery-boundaries/after-reservation-forge.log
recovery-boundaries/after-reservation/operation-1.json
recovery-boundaries/after-reservation/operation-2.json
recovery-boundaries/after-reservation/recovery.json
recovery-boundaries/anvil-process.json
recovery-boundaries/anvil.stderr.log
recovery-boundaries/before-economic-application-broadcast.json
recovery-boundaries/before-economic-application-deployment.json
recovery-boundaries/before-economic-application-forge.log
recovery-boundaries/before-economic-application/operation-1.json
recovery-boundaries/before-economic-application/operation-2.json
recovery-boundaries/before-economic-application/recovery.json
recovery-boundaries/before-reservation-broadcast.json
recovery-boundaries/before-reservation-deployment.json
recovery-boundaries/before-reservation-forge.log
recovery-boundaries/before-reservation/operation-1.json
recovery-boundaries/before-reservation/operation-2.json
recovery-boundaries/before-reservation/recovery.json
recovery-boundaries/before-submission-broadcast.json
recovery-boundaries/before-submission-deployment.json
recovery-boundaries/before-submission-forge.log
recovery-boundaries/before-submission/operation-1.json
recovery-boundaries/before-submission/operation-2.json
recovery-boundaries/before-submission/recovery.json
recovery-boundaries/confirmed-before-next-operation-broadcast.json
recovery-boundaries/confirmed-before-next-operation-deployment.json
recovery-boundaries/confirmed-before-next-operation-forge.log
recovery-boundaries/confirmed-before-next-operation/operation-1.json
recovery-boundaries/confirmed-before-next-operation/operation-2.json
recovery-boundaries/confirmed-before-next-operation/recovery.json
recovery-boundaries/mined-response-unrecorded-broadcast.json
recovery-boundaries/mined-response-unrecorded-deployment.json
recovery-boundaries/mined-response-unrecorded-forge.log
recovery-boundaries/mined-response-unrecorded/operation-1.json
recovery-boundaries/mined-response-unrecorded/operation-2.json
recovery-boundaries/mined-response-unrecorded/recovery.json
recovery-boundaries/receipt-read-unconfirmed-broadcast.json
recovery-boundaries/receipt-read-unconfirmed-deployment.json
recovery-boundaries/receipt-read-unconfirmed-forge.log
recovery-boundaries/receipt-read-unconfirmed/operation-1.json
recovery-boundaries/receipt-read-unconfirmed/operation-2.json
recovery-boundaries/receipt-read-unconfirmed/recovery.json
recovery-boundaries/signed-before-journal-broadcast.json
recovery-boundaries/signed-before-journal-deployment.json
recovery-boundaries/signed-before-journal-forge.log
recovery-boundaries/signed-before-journal/operation-1.json
recovery-boundaries/signed-before-journal/operation-2.json
recovery-boundaries/signed-before-journal/recovery.json
recovery-mined-single/anvil-process.json
recovery-mined-single/anvil.stderr.log
recovery-mined-single/mined-single-broadcast.json
recovery-mined-single/mined-single-deployment.json
recovery-mined-single/mined-single-forge.log
recovery-mined-single/single-swap-recovery.json
recovery-pending/anvil-process.json
recovery-pending/anvil.stderr.log
recovery-pending/pending-recovery-broadcast.json
recovery-pending/pending-recovery-deployment.json
recovery-pending/pending-recovery-forge.log
recovery-pending/pending-recovery.json
recovery-replay/anvil-process.json
recovery-replay/anvil.stderr.log
recovery-replay/changed-payload-revert.json
recovery-replay/duplicate-slot-revert.json
recovery-replay/journal-replay-refusals.json
recovery-replay/replay-recovery-broadcast.json
recovery-replay/replay-recovery-deployment.json
recovery-replay/replay-recovery-forge.log
reserve-drift/anvil-process.json
reserve-drift/anvil.stderr.log
reserve-drift/drift-broadcast.json
reserve-drift/drift-deployment.json
reserve-drift/drift-forge.log
reserve-drift/future-drain-moves-reserves.json
reserve-drift/wrong-pre-state-refused.json
shock-order/anvil-process.json
shock-order/anvil.stderr.log
shock-order/early-future-shock-mined.json
shock-order/early-shock-refused-before-signing.json
shock-order/early-shock-refused-on-resume.json
shock-order/late-earlier-shock-mined.json
shock-order/late-out-of-order-refused.json
shock-order/missing-shock-refused.json
shock-order/shock-order-broadcast.json
shock-order/shock-order-deployment.json
shock-order/shock-order-forge.log
stateful-five-turns/anvil-process.json
stateful-five-turns/anvil.stderr.log
stateful-five-turns/stateful-broadcast.json
stateful-five-turns/stateful-deployment.json
stateful-five-turns/stateful-forge.log
stateful-five-turns/turn-01-engine.json
stateful-five-turns/turn-01-op-1.json
stateful-five-turns/turn-01-reconciliation.json
stateful-five-turns/turn-02-engine.json
stateful-five-turns/turn-02-op-1.json
stateful-five-turns/turn-02-op-2.json
stateful-five-turns/turn-02-reconciliation.json
stateful-five-turns/turn-03-engine.json
stateful-five-turns/turn-03-op-1.json
stateful-five-turns/turn-03-reconciliation.json
stateful-five-turns/turn-04-engine.json
stateful-five-turns/turn-04-op-1.json
stateful-five-turns/turn-04-op-2.json
stateful-five-turns/turn-04-op-3.json
stateful-five-turns/turn-04-reconciliation.json
stateful-five-turns/turn-05-engine.json
stateful-five-turns/turn-05-op-1.json
stateful-five-turns/turn-05-reconciliation.json
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-23192/`

All listed paths are **new** relative to the directory above.

```text
admission-guards/anvil-process.json
admission-guards/anvil.stderr.log
admission-guards/invalid-genesis-live-authority-forge.log
admission-guards/invalid-genesis-live-authority.json
admission-guards/r3-duplicate-shocks-forge.log
admission-guards/r3-duplicate-shocks.json
admission-guards/r4-outside-authorized-range-forge.log
admission-guards/r4-outside-authorized-range.json
admission-guards/r4-outside-scenario-forge.log
admission-guards/r4-outside-scenario.json
admission-guards/uint128-genesis-overflow-forge.log
admission-guards/uint128-genesis-overflow.json
authorization/altered.json
authorization/anvil-process.json
authorization/anvil.stderr.log
authorization/authorization-broadcast.json
authorization/authorization-deployment.json
authorization/authorization-forge.log
authorization/fenced-binding.json
authorization/invalid-genesis.json
authorization/missing-binding.json
authorization/owner-fences-attempt.json
authorization/same-domain-re-admission.json
authorization/same-domain-redeployment-forge.log
authorization/same-domain-redeployment.json
authorization/unauthorized-admission.json
authorization/unauthorized-first-turn.json
authorization/wrapped-slippage-transaction.json
cash-and-fees/anvil-process.json
cash-and-fees/anvil.stderr.log
cash-and-fees/fees-broadcast.json
cash-and-fees/fees-deployment.json
cash-and-fees/fees-forge.log
cash-and-fees/insufficient-and-no-fee-cash.json
cp5-engine-start/anvil-process.json
cp5-engine-start/anvil.stderr.log
cp5-engine-start/cp5-engine-start-broadcast.json
cp5-engine-start/cp5-engine-start-deployment.json
cp5-engine-start/cp5-engine-start-forge.log
engine/anvil-process.json
engine/anvil.stderr.log
engine/drain-and-repeated-swaps-engine.json
engine/drain-and-repeated-swaps-op-1.json
engine/drain-and-repeated-swaps-op-2.json
engine/drain-and-repeated-swaps-op-3.json
engine/economic-rejections-without-tx.json
engine/engine-broadcast.json
engine/engine-deployment.json
engine/engine-forge.log
engine/injection-and-raw-part-sells-engine.json
engine/injection-and-raw-part-sells-op-1.json
engine/injection-and-raw-part-sells-op-2.json
engine/injection-and-raw-part-sells-op-3.json
engine/minimum-max-and-padded-buy-engine.json
engine/minimum-max-and-padded-buy-op-1.json
engine/minimum-max-and-padded-buy-op-2.json
engine/minimum-max-and-padded-buy-op-3.json
expiry/anvil-process.json
expiry/anvil.stderr.log
expiry/expired-infrastructure-failure.json
expiry/expired-operation-retry-engine.json
expiry/expired-operation-retry-op-1.json
expiry/expiry-broadcast.json
expiry/expiry-deployment.json
expiry/expiry-forge.log
later-first-turn/anvil-process.json
later-first-turn/anvil.stderr.log
later-first-turn/consecutive-zero-injection-engine.json
later-first-turn/consecutive-zero-injection-op-1.json
later-first-turn/duplicate-shock-reverted.json
later-first-turn/duplicate-slot-refused-before-signing.json
later-first-turn/later-broadcast.json
later-first-turn/later-deployment.json
later-first-turn/later-forge.log
later-first-turn/reserve-bound-without-transaction.json
later-first-turn/zero-injection-and-reserve-bound-engine.json
later-first-turn/zero-injection-and-reserve-bound-op-1.json
mutation-rpc-guards/anvil-process.json
mutation-rpc-guards/anvil.stderr.log
mutation-rpc-guards/rpc-guards-broadcast.json
mutation-rpc-guards/rpc-guards-deployment.json
mutation-rpc-guards/rpc-guards-forge.log
mutation-rpc-guards/rpc-refusals.json
pending-outcome/anvil-process.json
pending-outcome/anvil.stderr.log
pending-outcome/pending-broadcast.json
pending-outcome/pending-deployment.json
pending-outcome/pending-forge.log
pending-outcome/pending-outcome-unknown.json
recovery-adopt-hash/adopt-hash-broadcast.json
recovery-adopt-hash/adopt-hash-deployment.json
recovery-adopt-hash/adopt-hash-forge.log
recovery-adopt-hash/adopted-before-apply.json
recovery-adopt-hash/anvil-process.json
recovery-adopt-hash/anvil.stderr.log
recovery-boundaries/after-application-before-journal-broadcast.json
recovery-boundaries/after-application-before-journal-deployment.json
recovery-boundaries/after-application-before-journal-forge.log
recovery-boundaries/after-application-before-journal/operation-1.json
recovery-boundaries/after-application-before-journal/operation-2.json
recovery-boundaries/after-application-before-journal/recovery.json
recovery-boundaries/after-reservation-broadcast.json
recovery-boundaries/after-reservation-deployment.json
recovery-boundaries/after-reservation-forge.log
recovery-boundaries/after-reservation/operation-1.json
recovery-boundaries/after-reservation/operation-2.json
recovery-boundaries/after-reservation/recovery.json
recovery-boundaries/anvil-process.json
recovery-boundaries/anvil.stderr.log
recovery-boundaries/before-economic-application-broadcast.json
recovery-boundaries/before-economic-application-deployment.json
recovery-boundaries/before-economic-application-forge.log
recovery-boundaries/before-economic-application/operation-1.json
recovery-boundaries/before-economic-application/operation-2.json
recovery-boundaries/before-economic-application/recovery.json
recovery-boundaries/before-reservation-broadcast.json
recovery-boundaries/before-reservation-deployment.json
recovery-boundaries/before-reservation-forge.log
recovery-boundaries/before-reservation/operation-1.json
recovery-boundaries/before-reservation/operation-2.json
recovery-boundaries/before-reservation/recovery.json
recovery-boundaries/before-submission-broadcast.json
recovery-boundaries/before-submission-deployment.json
recovery-boundaries/before-submission-forge.log
recovery-boundaries/before-submission/operation-1.json
recovery-boundaries/before-submission/operation-2.json
recovery-boundaries/before-submission/recovery.json
recovery-boundaries/confirmed-before-next-operation-broadcast.json
recovery-boundaries/confirmed-before-next-operation-deployment.json
recovery-boundaries/confirmed-before-next-operation-forge.log
recovery-boundaries/confirmed-before-next-operation/operation-1.json
recovery-boundaries/confirmed-before-next-operation/operation-2.json
recovery-boundaries/confirmed-before-next-operation/recovery.json
recovery-boundaries/mined-response-unrecorded-broadcast.json
recovery-boundaries/mined-response-unrecorded-deployment.json
recovery-boundaries/mined-response-unrecorded-forge.log
recovery-boundaries/mined-response-unrecorded/operation-1.json
recovery-boundaries/mined-response-unrecorded/operation-2.json
recovery-boundaries/mined-response-unrecorded/recovery.json
recovery-boundaries/receipt-read-unconfirmed-broadcast.json
recovery-boundaries/receipt-read-unconfirmed-deployment.json
recovery-boundaries/receipt-read-unconfirmed-forge.log
recovery-boundaries/receipt-read-unconfirmed/operation-1.json
recovery-boundaries/receipt-read-unconfirmed/operation-2.json
recovery-boundaries/receipt-read-unconfirmed/recovery.json
recovery-boundaries/signed-before-journal-broadcast.json
recovery-boundaries/signed-before-journal-deployment.json
recovery-boundaries/signed-before-journal-forge.log
recovery-boundaries/signed-before-journal/operation-1.json
recovery-boundaries/signed-before-journal/operation-2.json
recovery-boundaries/signed-before-journal/recovery.json
recovery-mined-single/anvil-process.json
recovery-mined-single/anvil.stderr.log
recovery-mined-single/mined-single-broadcast.json
recovery-mined-single/mined-single-deployment.json
recovery-mined-single/mined-single-forge.log
recovery-mined-single/single-swap-recovery.json
recovery-pending/anvil-process.json
recovery-pending/anvil.stderr.log
recovery-pending/pending-recovery-broadcast.json
recovery-pending/pending-recovery-deployment.json
recovery-pending/pending-recovery-forge.log
recovery-pending/pending-recovery.json
recovery-replay/anvil-process.json
recovery-replay/anvil.stderr.log
recovery-replay/changed-payload-revert.json
recovery-replay/duplicate-slot-revert.json
recovery-replay/journal-replay-refusals.json
recovery-replay/replay-recovery-broadcast.json
recovery-replay/replay-recovery-deployment.json
recovery-replay/replay-recovery-forge.log
reserve-drift/anvil-process.json
reserve-drift/anvil.stderr.log
reserve-drift/drift-broadcast.json
reserve-drift/drift-deployment.json
reserve-drift/drift-forge.log
reserve-drift/future-drain-moves-reserves.json
reserve-drift/wrong-pre-state-refused.json
shock-order/anvil-process.json
shock-order/anvil.stderr.log
shock-order/early-future-shock-mined.json
shock-order/early-shock-refused-before-signing.json
shock-order/early-shock-refused-on-resume.json
shock-order/late-earlier-shock-mined.json
shock-order/late-out-of-order-refused.json
shock-order/missing-shock-refused.json
shock-order/shock-order-broadcast.json
shock-order/shock-order-deployment.json
shock-order/shock-order-forge.log
stateful-five-turns/anvil-process.json
stateful-five-turns/anvil.stderr.log
stateful-five-turns/stateful-broadcast.json
stateful-five-turns/stateful-deployment.json
stateful-five-turns/stateful-forge.log
stateful-five-turns/turn-01-engine.json
stateful-five-turns/turn-01-op-1.json
stateful-five-turns/turn-01-reconciliation.json
stateful-five-turns/turn-02-engine.json
stateful-five-turns/turn-02-op-1.json
stateful-five-turns/turn-02-op-2.json
stateful-five-turns/turn-02-reconciliation.json
stateful-five-turns/turn-03-engine.json
stateful-five-turns/turn-03-op-1.json
stateful-five-turns/turn-03-reconciliation.json
stateful-five-turns/turn-04-engine.json
stateful-five-turns/turn-04-op-1.json
stateful-five-turns/turn-04-op-2.json
stateful-five-turns/turn-04-op-3.json
stateful-five-turns/turn-04-reconciliation.json
stateful-five-turns/turn-05-engine.json
stateful-five-turns/turn-05-op-1.json
stateful-five-turns/turn-05-reconciliation.json
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-28604/`

All listed paths are **new** relative to the directory above.

```text
admission-guards/anvil.stderr.log
admission-guards/invalid-genesis-live-authority-forge.log
admission-guards/invalid-genesis-live-authority.json
admission-guards/r3-duplicate-shocks-forge.log
admission-guards/r3-duplicate-shocks.json
admission-guards/r4-outside-authorized-range-forge.log
admission-guards/r4-outside-authorized-range.json
admission-guards/r4-outside-scenario-forge.log
admission-guards/r4-outside-scenario.json
admission-guards/uint128-genesis-overflow-forge.log
admission-guards/uint128-genesis-overflow.json
authorization/altered.json
authorization/anvil.stderr.log
authorization/authorization-broadcast.json
authorization/authorization-deployment.json
authorization/authorization-forge.log
authorization/fenced-binding.json
authorization/invalid-genesis.json
authorization/missing-binding.json
authorization/owner-fences-attempt.json
authorization/same-domain-re-admission.json
authorization/same-domain-redeployment-forge.log
authorization/same-domain-redeployment.json
authorization/unauthorized-admission.json
authorization/unauthorized-first-turn.json
authorization/wrapped-slippage-transaction.json
cash-and-fees/anvil.stderr.log
cash-and-fees/fees-broadcast.json
cash-and-fees/fees-deployment.json
cash-and-fees/fees-forge.log
cash-and-fees/insufficient-and-no-fee-cash.json
cp5-engine-start/anvil.stderr.log
cp5-engine-start/cp5-engine-start-broadcast.json
cp5-engine-start/cp5-engine-start-deployment.json
cp5-engine-start/cp5-engine-start-forge.log
engine/anvil.stderr.log
engine/drain-and-repeated-swaps-engine.json
engine/drain-and-repeated-swaps-op-1.json
engine/drain-and-repeated-swaps-op-2.json
engine/drain-and-repeated-swaps-op-3.json
engine/economic-rejections-without-tx.json
engine/engine-broadcast.json
engine/engine-deployment.json
engine/engine-forge.log
engine/injection-and-raw-part-sells-engine.json
engine/injection-and-raw-part-sells-op-1.json
engine/injection-and-raw-part-sells-op-2.json
engine/injection-and-raw-part-sells-op-3.json
engine/minimum-max-and-padded-buy-engine.json
engine/minimum-max-and-padded-buy-op-1.json
engine/minimum-max-and-padded-buy-op-2.json
engine/minimum-max-and-padded-buy-op-3.json
expiry/anvil.stderr.log
expiry/expired-infrastructure-failure.json
expiry/expired-operation-retry-engine.json
expiry/expired-operation-retry-op-1.json
expiry/expiry-broadcast.json
expiry/expiry-deployment.json
expiry/expiry-forge.log
later-first-turn/anvil.stderr.log
later-first-turn/consecutive-zero-injection-engine.json
later-first-turn/consecutive-zero-injection-op-1.json
later-first-turn/duplicate-shock-reverted.json
later-first-turn/duplicate-slot-refused-before-signing.json
later-first-turn/later-broadcast.json
later-first-turn/later-deployment.json
later-first-turn/later-forge.log
later-first-turn/reserve-bound-without-transaction.json
later-first-turn/zero-injection-and-reserve-bound-engine.json
later-first-turn/zero-injection-and-reserve-bound-op-1.json
pending-outcome/anvil.stderr.log
pending-outcome/pending-broadcast.json
pending-outcome/pending-deployment.json
pending-outcome/pending-forge.log
pending-outcome/pending-outcome-unknown.json
recovery-boundaries/after-application-before-journal-broadcast.json
recovery-boundaries/after-application-before-journal-deployment.json
recovery-boundaries/after-application-before-journal-forge.log
recovery-boundaries/after-application-before-journal/operation-1.json
recovery-boundaries/after-application-before-journal/operation-2.json
recovery-boundaries/after-application-before-journal/recovery.json
recovery-boundaries/after-reservation-broadcast.json
recovery-boundaries/after-reservation-deployment.json
recovery-boundaries/after-reservation-forge.log
recovery-boundaries/after-reservation/operation-1.json
recovery-boundaries/after-reservation/operation-2.json
recovery-boundaries/after-reservation/recovery.json
recovery-boundaries/anvil.stderr.log
recovery-boundaries/before-economic-application-broadcast.json
recovery-boundaries/before-economic-application-deployment.json
recovery-boundaries/before-economic-application-forge.log
recovery-boundaries/before-economic-application/operation-1.json
recovery-boundaries/before-economic-application/operation-2.json
recovery-boundaries/before-economic-application/recovery.json
recovery-boundaries/before-reservation-broadcast.json
recovery-boundaries/before-reservation-deployment.json
recovery-boundaries/before-reservation-forge.log
recovery-boundaries/before-reservation/operation-1.json
recovery-boundaries/before-reservation/operation-2.json
recovery-boundaries/before-reservation/recovery.json
recovery-boundaries/before-submission-broadcast.json
recovery-boundaries/before-submission-deployment.json
recovery-boundaries/before-submission-forge.log
recovery-boundaries/before-submission/operation-1.json
recovery-boundaries/before-submission/operation-2.json
recovery-boundaries/before-submission/recovery.json
recovery-boundaries/confirmed-before-next-operation-broadcast.json
recovery-boundaries/confirmed-before-next-operation-deployment.json
recovery-boundaries/confirmed-before-next-operation-forge.log
recovery-boundaries/confirmed-before-next-operation/operation-1.json
recovery-boundaries/confirmed-before-next-operation/operation-2.json
recovery-boundaries/confirmed-before-next-operation/recovery.json
recovery-boundaries/mined-response-unrecorded-broadcast.json
recovery-boundaries/mined-response-unrecorded-deployment.json
recovery-boundaries/mined-response-unrecorded-forge.log
recovery-boundaries/mined-response-unrecorded/operation-1.json
recovery-boundaries/mined-response-unrecorded/operation-2.json
recovery-boundaries/mined-response-unrecorded/recovery.json
recovery-boundaries/receipt-read-unconfirmed-broadcast.json
recovery-boundaries/receipt-read-unconfirmed-deployment.json
recovery-boundaries/receipt-read-unconfirmed-forge.log
recovery-boundaries/receipt-read-unconfirmed/operation-1.json
recovery-boundaries/receipt-read-unconfirmed/operation-2.json
recovery-boundaries/receipt-read-unconfirmed/recovery.json
recovery-boundaries/signed-before-journal-broadcast.json
recovery-boundaries/signed-before-journal-deployment.json
recovery-boundaries/signed-before-journal-forge.log
recovery-boundaries/signed-before-journal/operation-1.json
recovery-boundaries/signed-before-journal/operation-2.json
recovery-boundaries/signed-before-journal/recovery.json
recovery-mined-single/anvil.stderr.log
recovery-mined-single/mined-single-broadcast.json
recovery-mined-single/mined-single-deployment.json
recovery-mined-single/mined-single-forge.log
recovery-mined-single/single-swap-recovery.json
recovery-pending/anvil.stderr.log
recovery-pending/pending-recovery-broadcast.json
recovery-pending/pending-recovery-deployment.json
recovery-pending/pending-recovery-forge.log
recovery-pending/pending-recovery.json
recovery-replay/anvil.stderr.log
recovery-replay/changed-payload-revert.json
recovery-replay/duplicate-slot-revert.json
recovery-replay/journal-replay-refusals.json
recovery-replay/replay-recovery-broadcast.json
recovery-replay/replay-recovery-deployment.json
recovery-replay/replay-recovery-forge.log
reserve-drift/anvil.stderr.log
reserve-drift/drift-broadcast.json
reserve-drift/drift-deployment.json
reserve-drift/drift-forge.log
reserve-drift/future-drain-moves-reserves.json
reserve-drift/wrong-pre-state-refused.json
shock-order/anvil.stderr.log
shock-order/early-future-shock-mined.json
shock-order/early-shock-refused-before-signing.json
shock-order/early-shock-refused-on-resume.json
shock-order/late-earlier-shock-mined.json
shock-order/late-out-of-order-refused.json
shock-order/missing-shock-refused.json
shock-order/shock-order-broadcast.json
shock-order/shock-order-deployment.json
shock-order/shock-order-forge.log
stateful-five-turns/anvil.stderr.log
stateful-five-turns/stateful-broadcast.json
stateful-five-turns/stateful-deployment.json
stateful-five-turns/stateful-forge.log
stateful-five-turns/turn-01-engine.json
stateful-five-turns/turn-01-op-1.json
stateful-five-turns/turn-01-reconciliation.json
stateful-five-turns/turn-02-engine.json
stateful-five-turns/turn-02-op-1.json
stateful-five-turns/turn-02-op-2.json
stateful-five-turns/turn-02-reconciliation.json
stateful-five-turns/turn-03-engine.json
stateful-five-turns/turn-03-op-1.json
stateful-five-turns/turn-03-reconciliation.json
stateful-five-turns/turn-04-engine.json
stateful-five-turns/turn-04-op-1.json
stateful-five-turns/turn-04-op-2.json
stateful-five-turns/turn-04-op-3.json
stateful-five-turns/turn-04-reconciliation.json
stateful-five-turns/turn-05-engine.json
stateful-five-turns/turn-05-op-1.json
stateful-five-turns/turn-05-reconciliation.json
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-29700/`

All listed paths are **new** relative to the directory above.

```text
shock-order/anvil.stderr.log
shock-order/early-future-shock-mined.json
shock-order/early-shock-refused-before-signing.json
shock-order/early-shock-refused-on-resume.json
shock-order/late-earlier-shock-mined.json
shock-order/late-out-of-order-refused.json
shock-order/missing-shock-refused.json
shock-order/shock-order-broadcast.json
shock-order/shock-order-deployment.json
shock-order/shock-order-forge.log
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-32144/`

All listed paths are **new** relative to the directory above.

```text
admission-guards/anvil.stderr.log
admission-guards/invalid-genesis-live-authority-forge.log
admission-guards/invalid-genesis-live-authority.json
admission-guards/r3-duplicate-shocks-forge.log
admission-guards/r3-duplicate-shocks.json
admission-guards/r4-outside-authorized-range-forge.log
admission-guards/r4-outside-authorized-range.json
admission-guards/r4-outside-scenario-forge.log
admission-guards/r4-outside-scenario.json
admission-guards/uint128-genesis-overflow-forge.log
admission-guards/uint128-genesis-overflow.json
authorization/altered.json
authorization/anvil.stderr.log
authorization/authorization-broadcast.json
authorization/authorization-deployment.json
authorization/authorization-forge.log
authorization/fenced-binding.json
authorization/invalid-genesis.json
authorization/missing-binding.json
authorization/owner-fences-attempt.json
authorization/same-domain-re-admission.json
authorization/same-domain-redeployment-forge.log
authorization/same-domain-redeployment.json
authorization/unauthorized-admission.json
authorization/unauthorized-first-turn.json
authorization/wrapped-slippage-transaction.json
cash-and-fees/anvil.stderr.log
cash-and-fees/fees-broadcast.json
cash-and-fees/fees-deployment.json
cash-and-fees/fees-forge.log
cash-and-fees/insufficient-and-no-fee-cash.json
cp5-engine-start/anvil.stderr.log
cp5-engine-start/cp5-engine-start-broadcast.json
cp5-engine-start/cp5-engine-start-deployment.json
cp5-engine-start/cp5-engine-start-forge.log
engine/anvil.stderr.log
engine/drain-and-repeated-swaps-engine.json
engine/drain-and-repeated-swaps-op-1.json
engine/drain-and-repeated-swaps-op-2.json
engine/drain-and-repeated-swaps-op-3.json
engine/economic-rejections-without-tx.json
engine/engine-broadcast.json
engine/engine-deployment.json
engine/engine-forge.log
engine/injection-and-raw-part-sells-engine.json
engine/injection-and-raw-part-sells-op-1.json
engine/injection-and-raw-part-sells-op-2.json
engine/injection-and-raw-part-sells-op-3.json
engine/minimum-max-and-padded-buy-engine.json
engine/minimum-max-and-padded-buy-op-1.json
engine/minimum-max-and-padded-buy-op-2.json
engine/minimum-max-and-padded-buy-op-3.json
expiry/anvil.stderr.log
expiry/expired-infrastructure-failure.json
expiry/expired-operation-retry-engine.json
expiry/expired-operation-retry-op-1.json
expiry/expiry-broadcast.json
expiry/expiry-deployment.json
expiry/expiry-forge.log
later-first-turn/anvil.stderr.log
later-first-turn/consecutive-zero-injection-engine.json
later-first-turn/consecutive-zero-injection-op-1.json
later-first-turn/duplicate-shock-reverted.json
later-first-turn/duplicate-slot-refused-before-signing.json
later-first-turn/later-broadcast.json
later-first-turn/later-deployment.json
later-first-turn/later-forge.log
later-first-turn/reserve-bound-without-transaction.json
later-first-turn/zero-injection-and-reserve-bound-engine.json
later-first-turn/zero-injection-and-reserve-bound-op-1.json
pending-outcome/anvil.stderr.log
pending-outcome/pending-broadcast.json
pending-outcome/pending-deployment.json
pending-outcome/pending-forge.log
pending-outcome/pending-outcome-unknown.json
recovery-boundaries/after-application-before-journal-broadcast.json
recovery-boundaries/after-application-before-journal-deployment.json
recovery-boundaries/after-application-before-journal-forge.log
recovery-boundaries/after-application-before-journal/operation-1.json
recovery-boundaries/after-application-before-journal/operation-2.json
recovery-boundaries/after-application-before-journal/recovery.json
recovery-boundaries/after-reservation-broadcast.json
recovery-boundaries/after-reservation-deployment.json
recovery-boundaries/after-reservation-forge.log
recovery-boundaries/after-reservation/operation-1.json
recovery-boundaries/after-reservation/operation-2.json
recovery-boundaries/after-reservation/recovery.json
recovery-boundaries/anvil.stderr.log
recovery-boundaries/before-economic-application-broadcast.json
recovery-boundaries/before-economic-application-deployment.json
recovery-boundaries/before-economic-application-forge.log
recovery-boundaries/before-economic-application/operation-1.json
recovery-boundaries/before-economic-application/operation-2.json
recovery-boundaries/before-economic-application/recovery.json
recovery-boundaries/before-reservation-broadcast.json
recovery-boundaries/before-reservation-deployment.json
recovery-boundaries/before-reservation-forge.log
recovery-boundaries/before-reservation/operation-1.json
recovery-boundaries/before-reservation/operation-2.json
recovery-boundaries/before-reservation/recovery.json
recovery-boundaries/before-submission-broadcast.json
recovery-boundaries/before-submission-deployment.json
recovery-boundaries/before-submission-forge.log
recovery-boundaries/before-submission/operation-1.json
recovery-boundaries/before-submission/operation-2.json
recovery-boundaries/before-submission/recovery.json
recovery-boundaries/confirmed-before-next-operation-broadcast.json
recovery-boundaries/confirmed-before-next-operation-deployment.json
recovery-boundaries/confirmed-before-next-operation-forge.log
recovery-boundaries/confirmed-before-next-operation/operation-1.json
recovery-boundaries/confirmed-before-next-operation/operation-2.json
recovery-boundaries/confirmed-before-next-operation/recovery.json
recovery-boundaries/mined-response-unrecorded-broadcast.json
recovery-boundaries/mined-response-unrecorded-deployment.json
recovery-boundaries/mined-response-unrecorded-forge.log
recovery-boundaries/mined-response-unrecorded/operation-1.json
recovery-boundaries/mined-response-unrecorded/operation-2.json
recovery-boundaries/mined-response-unrecorded/recovery.json
recovery-boundaries/receipt-read-unconfirmed-broadcast.json
recovery-boundaries/receipt-read-unconfirmed-deployment.json
recovery-boundaries/receipt-read-unconfirmed-forge.log
recovery-boundaries/receipt-read-unconfirmed/operation-1.json
recovery-boundaries/receipt-read-unconfirmed/operation-2.json
recovery-boundaries/receipt-read-unconfirmed/recovery.json
recovery-boundaries/signed-before-journal-broadcast.json
recovery-boundaries/signed-before-journal-deployment.json
recovery-boundaries/signed-before-journal-forge.log
recovery-boundaries/signed-before-journal/operation-1.json
recovery-boundaries/signed-before-journal/operation-2.json
recovery-boundaries/signed-before-journal/recovery.json
recovery-mined-single/anvil.stderr.log
recovery-mined-single/mined-single-broadcast.json
recovery-mined-single/mined-single-deployment.json
recovery-mined-single/mined-single-forge.log
recovery-mined-single/single-swap-recovery.json
recovery-pending/anvil.stderr.log
recovery-pending/pending-recovery-broadcast.json
recovery-pending/pending-recovery-deployment.json
recovery-pending/pending-recovery-forge.log
recovery-pending/pending-recovery.json
recovery-replay/anvil.stderr.log
recovery-replay/changed-payload-revert.json
recovery-replay/duplicate-slot-revert.json
recovery-replay/journal-replay-refusals.json
recovery-replay/replay-recovery-broadcast.json
recovery-replay/replay-recovery-deployment.json
recovery-replay/replay-recovery-forge.log
reserve-drift/anvil.stderr.log
reserve-drift/drift-broadcast.json
reserve-drift/drift-deployment.json
reserve-drift/drift-forge.log
reserve-drift/future-drain-moves-reserves.json
reserve-drift/wrong-pre-state-refused.json
shock-order/anvil.stderr.log
shock-order/early-future-shock-mined.json
shock-order/early-shock-refused-before-signing.json
shock-order/early-shock-refused-on-resume.json
shock-order/late-earlier-shock-mined.json
shock-order/late-out-of-order-refused.json
shock-order/missing-shock-refused.json
shock-order/shock-order-broadcast.json
shock-order/shock-order-deployment.json
shock-order/shock-order-forge.log
stateful-five-turns/anvil.stderr.log
stateful-five-turns/stateful-broadcast.json
stateful-five-turns/stateful-deployment.json
stateful-five-turns/stateful-forge.log
stateful-five-turns/turn-01-engine.json
stateful-five-turns/turn-01-op-1.json
stateful-five-turns/turn-01-reconciliation.json
stateful-five-turns/turn-02-engine.json
stateful-five-turns/turn-02-op-1.json
stateful-five-turns/turn-02-op-2.json
stateful-five-turns/turn-02-reconciliation.json
stateful-five-turns/turn-03-engine.json
stateful-five-turns/turn-03-op-1.json
stateful-five-turns/turn-03-reconciliation.json
stateful-five-turns/turn-04-engine.json
stateful-five-turns/turn-04-op-1.json
stateful-five-turns/turn-04-op-2.json
stateful-five-turns/turn-04-op-3.json
stateful-five-turns/turn-04-reconciliation.json
stateful-five-turns/turn-05-engine.json
stateful-five-turns/turn-05-op-1.json
stateful-five-turns/turn-05-reconciliation.json
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-34928/`

All listed paths are **new** relative to the directory above.

```text
recovery-adopt-hash/adopt-hash-broadcast.json
recovery-adopt-hash/adopt-hash-deployment.json
recovery-adopt-hash/adopt-hash-forge.log
recovery-adopt-hash/anvil.stderr.log
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-35064/`

All listed paths are **new** relative to the directory above.

```text
recovery-adopt-hash/adopt-hash-broadcast.json
recovery-adopt-hash/adopt-hash-deployment.json
recovery-adopt-hash/adopt-hash-forge.log
recovery-adopt-hash/adopted-before-apply.json
recovery-adopt-hash/anvil-process.json
recovery-adopt-hash/anvil.stderr.log
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-41660/`

All listed paths are **new** relative to the directory above.

```text
mutation-rpc-guards/anvil-process.json
mutation-rpc-guards/anvil.stderr.log
mutation-rpc-guards/rpc-guards-broadcast.json
mutation-rpc-guards/rpc-guards-deployment.json
mutation-rpc-guards/rpc-guards-forge.log
mutation-rpc-guards/rpc-refusals.json
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-4300/`

All listed paths are **new** relative to the directory above.

```text
admission-guards/anvil-process.json
admission-guards/anvil.stderr.log
admission-guards/invalid-genesis-live-authority-forge.log
admission-guards/invalid-genesis-live-authority.json
admission-guards/r3-duplicate-shocks-forge.log
admission-guards/r3-duplicate-shocks.json
admission-guards/r4-outside-authorized-range-forge.log
admission-guards/r4-outside-authorized-range.json
admission-guards/r4-outside-scenario-forge.log
admission-guards/r4-outside-scenario.json
admission-guards/uint128-genesis-overflow-forge.log
admission-guards/uint128-genesis-overflow.json
authorization/altered.json
authorization/anvil-process.json
authorization/anvil.stderr.log
authorization/authorization-broadcast.json
authorization/authorization-deployment.json
authorization/authorization-forge.log
authorization/fenced-binding.json
authorization/invalid-genesis.json
authorization/missing-binding.json
authorization/owner-fences-attempt.json
authorization/same-domain-re-admission.json
authorization/same-domain-redeployment-forge.log
authorization/same-domain-redeployment.json
authorization/unauthorized-admission.json
authorization/unauthorized-first-turn.json
authorization/wrapped-slippage-transaction.json
cash-and-fees/anvil-process.json
cash-and-fees/anvil.stderr.log
cash-and-fees/fees-broadcast.json
cash-and-fees/fees-deployment.json
cash-and-fees/fees-forge.log
cash-and-fees/insufficient-and-no-fee-cash.json
cp5-engine-start/anvil-process.json
cp5-engine-start/anvil.stderr.log
cp5-engine-start/cp5-engine-start-broadcast.json
cp5-engine-start/cp5-engine-start-deployment.json
cp5-engine-start/cp5-engine-start-forge.log
engine/anvil-process.json
engine/anvil.stderr.log
engine/drain-and-repeated-swaps-engine.json
engine/drain-and-repeated-swaps-op-1.json
engine/drain-and-repeated-swaps-op-2.json
engine/drain-and-repeated-swaps-op-3.json
engine/economic-rejections-without-tx.json
engine/engine-broadcast.json
engine/engine-deployment.json
engine/engine-forge.log
engine/injection-and-raw-part-sells-engine.json
engine/injection-and-raw-part-sells-op-1.json
engine/injection-and-raw-part-sells-op-2.json
engine/injection-and-raw-part-sells-op-3.json
engine/minimum-max-and-padded-buy-engine.json
engine/minimum-max-and-padded-buy-op-1.json
engine/minimum-max-and-padded-buy-op-2.json
engine/minimum-max-and-padded-buy-op-3.json
expiry/anvil-process.json
expiry/anvil.stderr.log
expiry/expired-infrastructure-failure.json
expiry/expired-operation-retry-engine.json
expiry/expired-operation-retry-op-1.json
expiry/expiry-broadcast.json
expiry/expiry-deployment.json
expiry/expiry-forge.log
later-first-turn/anvil-process.json
later-first-turn/anvil.stderr.log
later-first-turn/consecutive-zero-injection-engine.json
later-first-turn/consecutive-zero-injection-op-1.json
later-first-turn/duplicate-shock-reverted.json
later-first-turn/duplicate-slot-refused-before-signing.json
later-first-turn/later-broadcast.json
later-first-turn/later-deployment.json
later-first-turn/later-forge.log
later-first-turn/reserve-bound-without-transaction.json
later-first-turn/zero-injection-and-reserve-bound-engine.json
later-first-turn/zero-injection-and-reserve-bound-op-1.json
mutation-rpc-guards/anvil-process.json
mutation-rpc-guards/anvil.stderr.log
mutation-rpc-guards/rpc-guards-broadcast.json
mutation-rpc-guards/rpc-guards-deployment.json
mutation-rpc-guards/rpc-guards-forge.log
mutation-rpc-guards/rpc-refusals.json
pending-outcome/anvil-process.json
pending-outcome/anvil.stderr.log
pending-outcome/pending-broadcast.json
pending-outcome/pending-deployment.json
pending-outcome/pending-forge.log
pending-outcome/pending-outcome-unknown.json
recovery-adopt-hash/adopt-hash-broadcast.json
recovery-adopt-hash/adopt-hash-deployment.json
recovery-adopt-hash/adopt-hash-forge.log
recovery-adopt-hash/adopted-before-apply.json
recovery-adopt-hash/anvil-process.json
recovery-adopt-hash/anvil.stderr.log
recovery-boundaries/after-application-before-journal-broadcast.json
recovery-boundaries/after-application-before-journal-deployment.json
recovery-boundaries/after-application-before-journal-forge.log
recovery-boundaries/after-application-before-journal/operation-1.json
recovery-boundaries/after-application-before-journal/operation-2.json
recovery-boundaries/after-application-before-journal/recovery.json
recovery-boundaries/after-reservation-broadcast.json
recovery-boundaries/after-reservation-deployment.json
recovery-boundaries/after-reservation-forge.log
recovery-boundaries/after-reservation/operation-1.json
recovery-boundaries/after-reservation/operation-2.json
recovery-boundaries/after-reservation/recovery.json
recovery-boundaries/anvil-process.json
recovery-boundaries/anvil.stderr.log
recovery-boundaries/before-economic-application-broadcast.json
recovery-boundaries/before-economic-application-deployment.json
recovery-boundaries/before-economic-application-forge.log
recovery-boundaries/before-economic-application/operation-1.json
recovery-boundaries/before-economic-application/operation-2.json
recovery-boundaries/before-economic-application/recovery.json
recovery-boundaries/before-reservation-broadcast.json
recovery-boundaries/before-reservation-deployment.json
recovery-boundaries/before-reservation-forge.log
recovery-boundaries/before-reservation/operation-1.json
recovery-boundaries/before-reservation/operation-2.json
recovery-boundaries/before-reservation/recovery.json
recovery-boundaries/before-submission-broadcast.json
recovery-boundaries/before-submission-deployment.json
recovery-boundaries/before-submission-forge.log
recovery-boundaries/before-submission/operation-1.json
recovery-boundaries/before-submission/operation-2.json
recovery-boundaries/before-submission/recovery.json
recovery-boundaries/confirmed-before-next-operation-broadcast.json
recovery-boundaries/confirmed-before-next-operation-deployment.json
recovery-boundaries/confirmed-before-next-operation-forge.log
recovery-boundaries/confirmed-before-next-operation/operation-1.json
recovery-boundaries/confirmed-before-next-operation/operation-2.json
recovery-boundaries/confirmed-before-next-operation/recovery.json
recovery-boundaries/mined-response-unrecorded-broadcast.json
recovery-boundaries/mined-response-unrecorded-deployment.json
recovery-boundaries/mined-response-unrecorded-forge.log
recovery-boundaries/mined-response-unrecorded/operation-1.json
recovery-boundaries/mined-response-unrecorded/operation-2.json
recovery-boundaries/mined-response-unrecorded/recovery.json
recovery-boundaries/receipt-read-unconfirmed-broadcast.json
recovery-boundaries/receipt-read-unconfirmed-deployment.json
recovery-boundaries/receipt-read-unconfirmed-forge.log
recovery-boundaries/receipt-read-unconfirmed/operation-1.json
recovery-boundaries/receipt-read-unconfirmed/operation-2.json
recovery-boundaries/receipt-read-unconfirmed/recovery.json
recovery-boundaries/signed-before-journal-broadcast.json
recovery-boundaries/signed-before-journal-deployment.json
recovery-boundaries/signed-before-journal-forge.log
recovery-boundaries/signed-before-journal/operation-1.json
recovery-boundaries/signed-before-journal/operation-2.json
recovery-boundaries/signed-before-journal/recovery.json
recovery-mined-single/anvil-process.json
recovery-mined-single/anvil.stderr.log
recovery-mined-single/mined-single-broadcast.json
recovery-mined-single/mined-single-deployment.json
recovery-mined-single/mined-single-forge.log
recovery-mined-single/single-swap-recovery.json
recovery-pending/anvil-process.json
recovery-pending/anvil.stderr.log
recovery-pending/pending-recovery-broadcast.json
recovery-pending/pending-recovery-deployment.json
recovery-pending/pending-recovery-forge.log
recovery-pending/pending-recovery.json
recovery-replay/anvil-process.json
recovery-replay/anvil.stderr.log
recovery-replay/changed-payload-revert.json
recovery-replay/duplicate-slot-revert.json
recovery-replay/journal-replay-refusals.json
recovery-replay/replay-recovery-broadcast.json
recovery-replay/replay-recovery-deployment.json
recovery-replay/replay-recovery-forge.log
reserve-drift/anvil-process.json
reserve-drift/anvil.stderr.log
reserve-drift/drift-broadcast.json
reserve-drift/drift-deployment.json
reserve-drift/drift-forge.log
reserve-drift/future-drain-moves-reserves.json
reserve-drift/wrong-pre-state-refused.json
shock-order/anvil-process.json
shock-order/anvil.stderr.log
shock-order/early-future-shock-mined.json
shock-order/early-shock-refused-before-signing.json
shock-order/early-shock-refused-on-resume.json
shock-order/late-earlier-shock-mined.json
shock-order/late-out-of-order-refused.json
shock-order/missing-shock-refused.json
shock-order/shock-order-broadcast.json
shock-order/shock-order-deployment.json
shock-order/shock-order-forge.log
stateful-five-turns/anvil-process.json
stateful-five-turns/anvil.stderr.log
stateful-five-turns/stateful-broadcast.json
stateful-five-turns/stateful-deployment.json
stateful-five-turns/stateful-forge.log
stateful-five-turns/turn-01-engine.json
stateful-five-turns/turn-01-op-1.json
stateful-five-turns/turn-01-reconciliation.json
stateful-five-turns/turn-02-engine.json
stateful-five-turns/turn-02-op-1.json
stateful-five-turns/turn-02-op-2.json
stateful-five-turns/turn-02-reconciliation.json
stateful-five-turns/turn-03-engine.json
stateful-five-turns/turn-03-op-1.json
stateful-five-turns/turn-03-reconciliation.json
stateful-five-turns/turn-04-engine.json
stateful-five-turns/turn-04-op-1.json
stateful-five-turns/turn-04-op-2.json
stateful-five-turns/turn-04-op-3.json
stateful-five-turns/turn-04-reconciliation.json
stateful-five-turns/turn-05-engine.json
stateful-five-turns/turn-05-op-1.json
stateful-five-turns/turn-05-reconciliation.json
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-43800/`

All listed paths are **new** relative to the directory above.

```text
admission-guards/anvil-process.json
admission-guards/anvil.stderr.log
admission-guards/invalid-genesis-live-authority-forge.log
admission-guards/invalid-genesis-live-authority.json
admission-guards/r3-duplicate-shocks-forge.log
admission-guards/r3-duplicate-shocks.json
admission-guards/r4-outside-authorized-range-forge.log
admission-guards/r4-outside-authorized-range.json
admission-guards/r4-outside-scenario-forge.log
admission-guards/r4-outside-scenario.json
admission-guards/uint128-genesis-overflow-forge.log
admission-guards/uint128-genesis-overflow.json
authorization/altered.json
authorization/anvil-process.json
authorization/anvil.stderr.log
authorization/authorization-broadcast.json
authorization/authorization-deployment.json
authorization/authorization-forge.log
authorization/fenced-binding.json
authorization/invalid-genesis.json
authorization/missing-binding.json
authorization/owner-fences-attempt.json
authorization/same-domain-re-admission.json
authorization/same-domain-redeployment-forge.log
authorization/same-domain-redeployment.json
authorization/unauthorized-admission.json
authorization/unauthorized-first-turn.json
authorization/wrapped-slippage-transaction.json
cash-and-fees/anvil-process.json
cash-and-fees/anvil.stderr.log
cash-and-fees/fees-broadcast.json
cash-and-fees/fees-deployment.json
cash-and-fees/fees-forge.log
cash-and-fees/insufficient-and-no-fee-cash.json
cp5-engine-start/anvil-process.json
cp5-engine-start/anvil.stderr.log
cp5-engine-start/cp5-engine-start-broadcast.json
cp5-engine-start/cp5-engine-start-deployment.json
cp5-engine-start/cp5-engine-start-forge.log
engine/anvil-process.json
engine/anvil.stderr.log
engine/drain-and-repeated-swaps-engine.json
engine/drain-and-repeated-swaps-op-1.json
engine/drain-and-repeated-swaps-op-2.json
engine/drain-and-repeated-swaps-op-3.json
engine/economic-rejections-without-tx.json
engine/engine-broadcast.json
engine/engine-deployment.json
engine/engine-forge.log
engine/injection-and-raw-part-sells-engine.json
engine/injection-and-raw-part-sells-op-1.json
engine/injection-and-raw-part-sells-op-2.json
engine/injection-and-raw-part-sells-op-3.json
engine/minimum-max-and-padded-buy-engine.json
engine/minimum-max-and-padded-buy-op-1.json
engine/minimum-max-and-padded-buy-op-2.json
engine/minimum-max-and-padded-buy-op-3.json
expiry/anvil-process.json
expiry/anvil.stderr.log
expiry/expired-infrastructure-failure.json
expiry/expired-operation-retry-engine.json
expiry/expired-operation-retry-op-1.json
expiry/expiry-broadcast.json
expiry/expiry-deployment.json
expiry/expiry-forge.log
later-first-turn/anvil-process.json
later-first-turn/anvil.stderr.log
later-first-turn/consecutive-zero-injection-engine.json
later-first-turn/consecutive-zero-injection-op-1.json
later-first-turn/duplicate-shock-reverted.json
later-first-turn/duplicate-slot-refused-before-signing.json
later-first-turn/later-broadcast.json
later-first-turn/later-deployment.json
later-first-turn/later-forge.log
later-first-turn/reserve-bound-without-transaction.json
later-first-turn/zero-injection-and-reserve-bound-engine.json
later-first-turn/zero-injection-and-reserve-bound-op-1.json
mutation-rpc-guards/anvil-process.json
mutation-rpc-guards/anvil.stderr.log
mutation-rpc-guards/rpc-guards-broadcast.json
mutation-rpc-guards/rpc-guards-deployment.json
mutation-rpc-guards/rpc-guards-forge.log
mutation-rpc-guards/rpc-refusals.json
pending-outcome/anvil-process.json
pending-outcome/anvil.stderr.log
pending-outcome/pending-broadcast.json
pending-outcome/pending-deployment.json
pending-outcome/pending-forge.log
pending-outcome/pending-outcome-unknown.json
recovery-adopt-hash/adopt-hash-broadcast.json
recovery-adopt-hash/adopt-hash-deployment.json
recovery-adopt-hash/adopt-hash-forge.log
recovery-adopt-hash/adopted-before-apply.json
recovery-adopt-hash/anvil-process.json
recovery-adopt-hash/anvil.stderr.log
recovery-boundaries/after-application-before-journal-broadcast.json
recovery-boundaries/after-application-before-journal-deployment.json
recovery-boundaries/after-application-before-journal-forge.log
recovery-boundaries/after-application-before-journal/operation-1.json
recovery-boundaries/after-application-before-journal/operation-2.json
recovery-boundaries/after-application-before-journal/recovery.json
recovery-boundaries/after-reservation-broadcast.json
recovery-boundaries/after-reservation-deployment.json
recovery-boundaries/after-reservation-forge.log
recovery-boundaries/after-reservation/operation-1.json
recovery-boundaries/after-reservation/operation-2.json
recovery-boundaries/after-reservation/recovery.json
recovery-boundaries/anvil-process.json
recovery-boundaries/anvil.stderr.log
recovery-boundaries/before-economic-application-broadcast.json
recovery-boundaries/before-economic-application-deployment.json
recovery-boundaries/before-economic-application-forge.log
recovery-boundaries/before-economic-application/operation-1.json
recovery-boundaries/before-economic-application/operation-2.json
recovery-boundaries/before-economic-application/recovery.json
recovery-boundaries/before-reservation-broadcast.json
recovery-boundaries/before-reservation-deployment.json
recovery-boundaries/before-reservation-forge.log
recovery-boundaries/before-reservation/operation-1.json
recovery-boundaries/before-reservation/operation-2.json
recovery-boundaries/before-reservation/recovery.json
recovery-boundaries/before-submission-broadcast.json
recovery-boundaries/before-submission-deployment.json
recovery-boundaries/before-submission-forge.log
recovery-boundaries/before-submission/operation-1.json
recovery-boundaries/before-submission/operation-2.json
recovery-boundaries/before-submission/recovery.json
recovery-boundaries/confirmed-before-next-operation-broadcast.json
recovery-boundaries/confirmed-before-next-operation-deployment.json
recovery-boundaries/confirmed-before-next-operation-forge.log
recovery-boundaries/confirmed-before-next-operation/operation-1.json
recovery-boundaries/confirmed-before-next-operation/operation-2.json
recovery-boundaries/confirmed-before-next-operation/recovery.json
recovery-boundaries/mined-response-unrecorded-broadcast.json
recovery-boundaries/mined-response-unrecorded-deployment.json
recovery-boundaries/mined-response-unrecorded-forge.log
recovery-boundaries/mined-response-unrecorded/operation-1.json
recovery-boundaries/mined-response-unrecorded/operation-2.json
recovery-boundaries/mined-response-unrecorded/recovery.json
recovery-boundaries/receipt-read-unconfirmed-broadcast.json
recovery-boundaries/receipt-read-unconfirmed-deployment.json
recovery-boundaries/receipt-read-unconfirmed-forge.log
recovery-boundaries/receipt-read-unconfirmed/operation-1.json
recovery-boundaries/receipt-read-unconfirmed/operation-2.json
recovery-boundaries/receipt-read-unconfirmed/recovery.json
recovery-boundaries/signed-before-journal-broadcast.json
recovery-boundaries/signed-before-journal-deployment.json
recovery-boundaries/signed-before-journal-forge.log
recovery-boundaries/signed-before-journal/operation-1.json
recovery-boundaries/signed-before-journal/operation-2.json
recovery-boundaries/signed-before-journal/recovery.json
recovery-mined-single/anvil-process.json
recovery-mined-single/anvil.stderr.log
recovery-mined-single/mined-single-broadcast.json
recovery-mined-single/mined-single-deployment.json
recovery-mined-single/mined-single-forge.log
recovery-mined-single/single-swap-recovery.json
recovery-pending/anvil-process.json
recovery-pending/anvil.stderr.log
recovery-pending/pending-recovery-broadcast.json
recovery-pending/pending-recovery-deployment.json
recovery-pending/pending-recovery-forge.log
recovery-pending/pending-recovery.json
recovery-replay/anvil-process.json
recovery-replay/anvil.stderr.log
recovery-replay/changed-payload-revert.json
recovery-replay/duplicate-slot-revert.json
recovery-replay/journal-replay-refusals.json
recovery-replay/replay-recovery-broadcast.json
recovery-replay/replay-recovery-deployment.json
recovery-replay/replay-recovery-forge.log
reserve-drift/anvil-process.json
reserve-drift/anvil.stderr.log
reserve-drift/drift-broadcast.json
reserve-drift/drift-deployment.json
reserve-drift/drift-forge.log
reserve-drift/future-drain-moves-reserves.json
reserve-drift/wrong-pre-state-refused.json
shock-order/anvil-process.json
shock-order/anvil.stderr.log
shock-order/early-future-shock-mined.json
shock-order/early-shock-refused-before-signing.json
shock-order/early-shock-refused-on-resume.json
shock-order/late-earlier-shock-mined.json
shock-order/late-out-of-order-refused.json
shock-order/missing-shock-refused.json
shock-order/shock-order-broadcast.json
shock-order/shock-order-deployment.json
shock-order/shock-order-forge.log
stateful-five-turns/anvil-process.json
stateful-five-turns/anvil.stderr.log
stateful-five-turns/stateful-broadcast.json
stateful-five-turns/stateful-deployment.json
stateful-five-turns/stateful-forge.log
stateful-five-turns/turn-01-engine.json
stateful-five-turns/turn-01-op-1.json
stateful-five-turns/turn-01-reconciliation.json
stateful-five-turns/turn-02-engine.json
stateful-five-turns/turn-02-op-1.json
stateful-five-turns/turn-02-op-2.json
stateful-five-turns/turn-02-reconciliation.json
stateful-five-turns/turn-03-engine.json
stateful-five-turns/turn-03-op-1.json
stateful-five-turns/turn-03-reconciliation.json
stateful-five-turns/turn-04-engine.json
stateful-five-turns/turn-04-op-1.json
stateful-five-turns/turn-04-op-2.json
stateful-five-turns/turn-04-op-3.json
stateful-five-turns/turn-04-reconciliation.json
stateful-five-turns/turn-05-engine.json
stateful-five-turns/turn-05-op-1.json
stateful-five-turns/turn-05-reconciliation.json
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-46968/`

All listed paths are **new** relative to the directory above.

```text
admission-guards/anvil.stderr.log
admission-guards/invalid-genesis-live-authority-forge.log
admission-guards/invalid-genesis-live-authority.json
admission-guards/r3-duplicate-shocks-forge.log
admission-guards/r3-duplicate-shocks.json
admission-guards/r4-outside-authorized-range-forge.log
admission-guards/r4-outside-authorized-range.json
admission-guards/r4-outside-scenario-forge.log
admission-guards/r4-outside-scenario.json
admission-guards/uint128-genesis-overflow-forge.log
admission-guards/uint128-genesis-overflow.json
authorization/altered.json
authorization/anvil.stderr.log
authorization/authorization-broadcast.json
authorization/authorization-deployment.json
authorization/authorization-forge.log
authorization/fenced-binding.json
authorization/invalid-genesis.json
authorization/missing-binding.json
authorization/owner-fences-attempt.json
authorization/same-domain-re-admission.json
authorization/same-domain-redeployment-forge.log
authorization/same-domain-redeployment.json
authorization/unauthorized-admission.json
authorization/unauthorized-first-turn.json
authorization/wrapped-slippage-transaction.json
cargo-doc.log
cargo-identity-rs.log
cargo-market-settlement.log
cash-and-fees/anvil.stderr.log
cash-and-fees/fees-broadcast.json
cash-and-fees/fees-deployment.json
cash-and-fees/fees-forge.log
cash-and-fees/insufficient-and-no-fee-cash.json
engine/anvil.stderr.log
engine/drain-and-repeated-swaps-engine.json
engine/drain-and-repeated-swaps-op-1.json
engine/drain-and-repeated-swaps-op-2.json
engine/drain-and-repeated-swaps-op-3.json
engine/economic-rejections-without-tx.json
engine/engine-broadcast.json
engine/engine-deployment.json
engine/engine-forge.log
engine/injection-and-raw-part-sells-engine.json
engine/injection-and-raw-part-sells-op-1.json
engine/injection-and-raw-part-sells-op-2.json
engine/injection-and-raw-part-sells-op-3.json
engine/minimum-max-and-padded-buy-engine.json
engine/minimum-max-and-padded-buy-op-1.json
engine/minimum-max-and-padded-buy-op-2.json
engine/minimum-max-and-padded-buy-op-3.json
expiry/anvil.stderr.log
expiry/expired-infrastructure-failure.json
expiry/expired-operation-retry-engine.json
expiry/expired-operation-retry-op-1.json
expiry/expiry-broadcast.json
expiry/expiry-deployment.json
expiry/expiry-forge.log
later-first-turn/anvil.stderr.log
later-first-turn/consecutive-zero-injection-engine.json
later-first-turn/consecutive-zero-injection-op-1.json
later-first-turn/duplicate-shock-reverted.json
later-first-turn/duplicate-slot-refused-before-signing.json
later-first-turn/later-broadcast.json
later-first-turn/later-deployment.json
later-first-turn/later-forge.log
later-first-turn/reserve-bound-without-transaction.json
later-first-turn/zero-injection-and-reserve-bound-engine.json
later-first-turn/zero-injection-and-reserve-bound-op-1.json
pending-outcome/anvil.stderr.log
pending-outcome/pending-broadcast.json
pending-outcome/pending-deployment.json
pending-outcome/pending-forge.log
pending-outcome/pending-outcome-unknown.json
reserve-drift/anvil.stderr.log
reserve-drift/drift-broadcast.json
reserve-drift/drift-deployment.json
reserve-drift/drift-forge.log
reserve-drift/future-drain-moves-reserves.json
reserve-drift/wrong-pre-state-refused.json
shock-order/anvil.stderr.log
shock-order/early-future-shock-mined.json
shock-order/early-shock-refused-on-resume.json
shock-order/late-earlier-shock-mined.json
shock-order/late-out-of-order-refused.json
shock-order/missing-shock-refused.json
shock-order/shock-order-broadcast.json
shock-order/shock-order-deployment.json
shock-order/shock-order-forge.log
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-47012/`

All listed paths are **new** relative to the directory above.

```text
reserve-drift/anvil-process.json
reserve-drift/anvil.stderr.log
reserve-drift/drift-broadcast.json
reserve-drift/drift-deployment.json
reserve-drift/drift-forge.log
reserve-drift/future-drain-moves-reserves.json
reserve-drift/wrong-pre-state-refused.json
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-48192/`

All listed paths are **new** relative to the directory above.

```text
admission-guards/anvil.stderr.log
admission-guards/invalid-genesis-live-authority-forge.log
admission-guards/invalid-genesis-live-authority.json
admission-guards/r3-duplicate-shocks-forge.log
admission-guards/r3-duplicate-shocks.json
admission-guards/r4-outside-authorized-range-forge.log
admission-guards/r4-outside-authorized-range.json
admission-guards/r4-outside-scenario-forge.log
admission-guards/r4-outside-scenario.json
admission-guards/uint128-genesis-overflow-forge.log
admission-guards/uint128-genesis-overflow.json
authorization/altered.json
authorization/anvil.stderr.log
authorization/authorization-broadcast.json
authorization/authorization-deployment.json
authorization/authorization-forge.log
authorization/fenced-binding.json
authorization/invalid-genesis.json
authorization/missing-binding.json
authorization/owner-fences-attempt.json
authorization/same-domain-re-admission.json
authorization/same-domain-redeployment-forge.log
authorization/same-domain-redeployment.json
authorization/unauthorized-admission.json
authorization/unauthorized-first-turn.json
authorization/wrapped-slippage-transaction.json
cash-and-fees/anvil.stderr.log
cash-and-fees/fees-broadcast.json
cash-and-fees/fees-deployment.json
cash-and-fees/fees-forge.log
cash-and-fees/insufficient-and-no-fee-cash.json
engine/anvil.stderr.log
engine/drain-and-repeated-swaps-engine.json
engine/drain-and-repeated-swaps-op-1.json
engine/drain-and-repeated-swaps-op-2.json
engine/drain-and-repeated-swaps-op-3.json
engine/economic-rejections-without-tx.json
engine/engine-broadcast.json
engine/engine-deployment.json
engine/engine-forge.log
engine/injection-and-raw-part-sells-engine.json
engine/injection-and-raw-part-sells-op-1.json
engine/injection-and-raw-part-sells-op-2.json
engine/injection-and-raw-part-sells-op-3.json
engine/minimum-max-and-padded-buy-engine.json
engine/minimum-max-and-padded-buy-op-1.json
engine/minimum-max-and-padded-buy-op-2.json
engine/minimum-max-and-padded-buy-op-3.json
expiry/anvil.stderr.log
expiry/expired-infrastructure-failure.json
expiry/expired-operation-retry-engine.json
expiry/expired-operation-retry-op-1.json
expiry/expiry-broadcast.json
expiry/expiry-deployment.json
expiry/expiry-forge.log
later-first-turn/anvil.stderr.log
later-first-turn/consecutive-zero-injection-engine.json
later-first-turn/consecutive-zero-injection-op-1.json
later-first-turn/duplicate-shock-reverted.json
later-first-turn/duplicate-slot-refused-before-signing.json
later-first-turn/later-broadcast.json
later-first-turn/later-deployment.json
later-first-turn/later-forge.log
later-first-turn/reserve-bound-without-transaction.json
later-first-turn/zero-injection-and-reserve-bound-engine.json
later-first-turn/zero-injection-and-reserve-bound-op-1.json
pending-outcome/anvil.stderr.log
pending-outcome/pending-broadcast.json
pending-outcome/pending-deployment.json
pending-outcome/pending-forge.log
pending-outcome/pending-outcome-unknown.json
recovery-boundaries/after-application-before-journal-broadcast.json
recovery-boundaries/after-application-before-journal-deployment.json
recovery-boundaries/after-application-before-journal-forge.log
recovery-boundaries/after-application-before-journal/operation-1.json
recovery-boundaries/after-application-before-journal/operation-2.json
recovery-boundaries/after-application-before-journal/recovery.json
recovery-boundaries/after-reservation-broadcast.json
recovery-boundaries/after-reservation-deployment.json
recovery-boundaries/after-reservation-forge.log
recovery-boundaries/after-reservation/operation-1.json
recovery-boundaries/after-reservation/operation-2.json
recovery-boundaries/after-reservation/recovery.json
recovery-boundaries/anvil.stderr.log
recovery-boundaries/before-economic-application-broadcast.json
recovery-boundaries/before-economic-application-deployment.json
recovery-boundaries/before-economic-application-forge.log
recovery-boundaries/before-economic-application/operation-1.json
recovery-boundaries/before-economic-application/operation-2.json
recovery-boundaries/before-economic-application/recovery.json
recovery-boundaries/before-reservation-broadcast.json
recovery-boundaries/before-reservation-deployment.json
recovery-boundaries/before-reservation-forge.log
recovery-boundaries/before-reservation/operation-1.json
recovery-boundaries/before-reservation/operation-2.json
recovery-boundaries/before-reservation/recovery.json
recovery-boundaries/before-submission-broadcast.json
recovery-boundaries/before-submission-deployment.json
recovery-boundaries/before-submission-forge.log
recovery-boundaries/before-submission/operation-1.json
recovery-boundaries/before-submission/operation-2.json
recovery-boundaries/before-submission/recovery.json
recovery-boundaries/confirmed-before-next-operation-broadcast.json
recovery-boundaries/confirmed-before-next-operation-deployment.json
recovery-boundaries/confirmed-before-next-operation-forge.log
recovery-boundaries/confirmed-before-next-operation/operation-1.json
recovery-boundaries/confirmed-before-next-operation/operation-2.json
recovery-boundaries/confirmed-before-next-operation/recovery.json
recovery-boundaries/mined-response-unrecorded-broadcast.json
recovery-boundaries/mined-response-unrecorded-deployment.json
recovery-boundaries/mined-response-unrecorded-forge.log
recovery-boundaries/mined-response-unrecorded/operation-1.json
recovery-boundaries/mined-response-unrecorded/operation-2.json
recovery-boundaries/mined-response-unrecorded/recovery.json
recovery-boundaries/receipt-read-unconfirmed-broadcast.json
recovery-boundaries/receipt-read-unconfirmed-deployment.json
recovery-boundaries/receipt-read-unconfirmed-forge.log
recovery-boundaries/receipt-read-unconfirmed/operation-1.json
recovery-boundaries/receipt-read-unconfirmed/operation-2.json
recovery-boundaries/receipt-read-unconfirmed/recovery.json
recovery-boundaries/signed-before-journal-broadcast.json
recovery-boundaries/signed-before-journal-deployment.json
recovery-boundaries/signed-before-journal-forge.log
recovery-boundaries/signed-before-journal/operation-1.json
recovery-boundaries/signed-before-journal/operation-2.json
recovery-boundaries/signed-before-journal/recovery.json
recovery-mined-single/anvil.stderr.log
recovery-mined-single/mined-single-broadcast.json
recovery-mined-single/mined-single-deployment.json
recovery-mined-single/mined-single-forge.log
recovery-mined-single/single-swap-recovery.json
recovery-pending/anvil.stderr.log
recovery-pending/pending-recovery-broadcast.json
recovery-pending/pending-recovery-deployment.json
recovery-pending/pending-recovery-forge.log
recovery-pending/pending-recovery.json
recovery-replay/anvil.stderr.log
recovery-replay/changed-payload-revert.json
recovery-replay/duplicate-slot-revert.json
recovery-replay/journal-replay-refusals.json
recovery-replay/replay-recovery-broadcast.json
recovery-replay/replay-recovery-deployment.json
recovery-replay/replay-recovery-forge.log
reserve-drift/anvil.stderr.log
reserve-drift/drift-broadcast.json
reserve-drift/drift-deployment.json
reserve-drift/drift-forge.log
reserve-drift/future-drain-moves-reserves.json
reserve-drift/wrong-pre-state-refused.json
shock-order/anvil.stderr.log
shock-order/early-future-shock-mined.json
shock-order/early-shock-refused-on-resume.json
shock-order/late-earlier-shock-mined.json
shock-order/late-out-of-order-refused.json
shock-order/missing-shock-refused.json
shock-order/shock-order-broadcast.json
shock-order/shock-order-deployment.json
shock-order/shock-order-forge.log
stateful-five-turns/anvil.stderr.log
stateful-five-turns/stateful-broadcast.json
stateful-five-turns/stateful-deployment.json
stateful-five-turns/stateful-forge.log
stateful-five-turns/turn-01-engine.json
stateful-five-turns/turn-01-op-1.json
stateful-five-turns/turn-01-reconciliation.json
stateful-five-turns/turn-02-engine.json
stateful-five-turns/turn-02-op-1.json
stateful-five-turns/turn-02-op-2.json
stateful-five-turns/turn-02-reconciliation.json
stateful-five-turns/turn-03-engine.json
stateful-five-turns/turn-03-op-1.json
stateful-five-turns/turn-03-reconciliation.json
stateful-five-turns/turn-04-engine.json
stateful-five-turns/turn-04-op-1.json
stateful-five-turns/turn-04-op-2.json
stateful-five-turns/turn-04-op-3.json
stateful-five-turns/turn-04-reconciliation.json
stateful-five-turns/turn-05-engine.json
stateful-five-turns/turn-05-op-1.json
stateful-five-turns/turn-05-reconciliation.json
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-49628/`

All listed paths are **new** relative to the directory above.

```text
cp5-engine-start/anvil.stderr.log
cp5-engine-start/cp5-engine-start-broadcast.json
cp5-engine-start/cp5-engine-start-deployment.json
cp5-engine-start/cp5-engine-start-forge.log
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-5152/`

All listed paths are **new** relative to the directory above.

```text
shock-order/anvil-process.json
shock-order/anvil.stderr.log
shock-order/early-future-shock-mined.json
shock-order/early-shock-refused-before-signing.json
shock-order/early-shock-refused-on-resume.json
shock-order/late-earlier-shock-mined.json
shock-order/late-out-of-order-refused.json
shock-order/missing-shock-refused.json
shock-order/shock-order-broadcast.json
shock-order/shock-order-deployment.json
shock-order/shock-order-forge.log
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-53080/`

All listed paths are **new** relative to the directory above.

```text
admission-guards/anvil.stderr.log
admission-guards/invalid-genesis-live-authority-forge.log
admission-guards/invalid-genesis-live-authority.json
admission-guards/r3-duplicate-shocks-forge.log
admission-guards/r3-duplicate-shocks.json
admission-guards/r4-outside-authorized-range-forge.log
admission-guards/r4-outside-authorized-range.json
admission-guards/r4-outside-scenario-forge.log
admission-guards/r4-outside-scenario.json
admission-guards/uint128-genesis-overflow-forge.log
admission-guards/uint128-genesis-overflow.json
authorization/altered.json
authorization/anvil.stderr.log
authorization/authorization-broadcast.json
authorization/authorization-deployment.json
authorization/authorization-forge.log
authorization/fenced-binding.json
authorization/invalid-genesis.json
authorization/missing-binding.json
authorization/owner-fences-attempt.json
authorization/same-domain-re-admission.json
authorization/same-domain-redeployment-forge.log
authorization/same-domain-redeployment.json
authorization/unauthorized-admission.json
authorization/unauthorized-first-turn.json
authorization/wrapped-slippage-transaction.json
cargo-identity-rs.log
cargo-market-settlement.log
cash-and-fees/anvil.stderr.log
cash-and-fees/fees-broadcast.json
cash-and-fees/fees-deployment.json
cash-and-fees/fees-forge.log
cash-and-fees/insufficient-and-no-fee-cash.json
engine/anvil.stderr.log
engine/drain-and-repeated-swaps-engine.json
engine/drain-and-repeated-swaps-op-1.json
engine/drain-and-repeated-swaps-op-2.json
engine/drain-and-repeated-swaps-op-3.json
engine/economic-rejections-without-tx.json
engine/engine-broadcast.json
engine/engine-deployment.json
engine/engine-forge.log
engine/injection-and-raw-part-sells-engine.json
engine/injection-and-raw-part-sells-op-1.json
engine/injection-and-raw-part-sells-op-2.json
engine/injection-and-raw-part-sells-op-3.json
engine/minimum-max-and-padded-buy-engine.json
engine/minimum-max-and-padded-buy-op-1.json
engine/minimum-max-and-padded-buy-op-2.json
engine/minimum-max-and-padded-buy-op-3.json
expiry/anvil.stderr.log
expiry/expired-infrastructure-failure.json
expiry/expired-operation-retry-engine.json
expiry/expired-operation-retry-op-1.json
expiry/expiry-broadcast.json
expiry/expiry-deployment.json
expiry/expiry-forge.log
later-first-turn/anvil.stderr.log
later-first-turn/consecutive-zero-injection-engine.json
later-first-turn/consecutive-zero-injection-op-1.json
later-first-turn/duplicate-shock-reverted.json
later-first-turn/duplicate-slot-refused-before-signing.json
later-first-turn/later-broadcast.json
later-first-turn/later-deployment.json
later-first-turn/later-forge.log
later-first-turn/reserve-bound-without-transaction.json
later-first-turn/zero-injection-and-reserve-bound-engine.json
later-first-turn/zero-injection-and-reserve-bound-op-1.json
pending-outcome/anvil.stderr.log
pending-outcome/pending-broadcast.json
pending-outcome/pending-deployment.json
pending-outcome/pending-forge.log
pending-outcome/pending-outcome-unknown.json
protected-hashes.json
recovery-boundaries/after-application-before-journal-broadcast.json
recovery-boundaries/after-application-before-journal-deployment.json
recovery-boundaries/after-application-before-journal-forge.log
recovery-boundaries/after-application-before-journal/operation-1.json
recovery-boundaries/after-application-before-journal/operation-2.json
recovery-boundaries/after-application-before-journal/recovery.json
recovery-boundaries/after-reservation-broadcast.json
recovery-boundaries/after-reservation-deployment.json
recovery-boundaries/after-reservation-forge.log
recovery-boundaries/after-reservation/operation-1.json
recovery-boundaries/after-reservation/operation-2.json
recovery-boundaries/after-reservation/recovery.json
recovery-boundaries/anvil.stderr.log
recovery-boundaries/before-economic-application-broadcast.json
recovery-boundaries/before-economic-application-deployment.json
recovery-boundaries/before-economic-application-forge.log
recovery-boundaries/before-economic-application/operation-1.json
recovery-boundaries/before-economic-application/operation-2.json
recovery-boundaries/before-economic-application/recovery.json
recovery-boundaries/before-reservation-broadcast.json
recovery-boundaries/before-reservation-deployment.json
recovery-boundaries/before-reservation-forge.log
recovery-boundaries/before-reservation/operation-1.json
recovery-boundaries/before-reservation/operation-2.json
recovery-boundaries/before-reservation/recovery.json
recovery-boundaries/before-submission-broadcast.json
recovery-boundaries/before-submission-deployment.json
recovery-boundaries/before-submission-forge.log
recovery-boundaries/before-submission/operation-1.json
recovery-boundaries/before-submission/operation-2.json
recovery-boundaries/before-submission/recovery.json
recovery-boundaries/confirmed-before-next-operation-broadcast.json
recovery-boundaries/confirmed-before-next-operation-deployment.json
recovery-boundaries/confirmed-before-next-operation-forge.log
recovery-boundaries/confirmed-before-next-operation/operation-1.json
recovery-boundaries/confirmed-before-next-operation/operation-2.json
recovery-boundaries/confirmed-before-next-operation/recovery.json
recovery-boundaries/mined-response-unrecorded-broadcast.json
recovery-boundaries/mined-response-unrecorded-deployment.json
recovery-boundaries/mined-response-unrecorded-forge.log
recovery-boundaries/mined-response-unrecorded/operation-1.json
recovery-boundaries/mined-response-unrecorded/operation-2.json
recovery-boundaries/mined-response-unrecorded/recovery.json
recovery-boundaries/receipt-read-unconfirmed-broadcast.json
recovery-boundaries/receipt-read-unconfirmed-deployment.json
recovery-boundaries/receipt-read-unconfirmed-forge.log
recovery-boundaries/receipt-read-unconfirmed/operation-1.json
recovery-boundaries/receipt-read-unconfirmed/operation-2.json
recovery-boundaries/receipt-read-unconfirmed/recovery.json
recovery-boundaries/signed-before-journal-broadcast.json
recovery-boundaries/signed-before-journal-deployment.json
recovery-boundaries/signed-before-journal-forge.log
recovery-boundaries/signed-before-journal/operation-1.json
recovery-boundaries/signed-before-journal/operation-2.json
recovery-boundaries/signed-before-journal/recovery.json
recovery-mined-single/anvil.stderr.log
recovery-mined-single/mined-single-broadcast.json
recovery-mined-single/mined-single-deployment.json
recovery-mined-single/mined-single-forge.log
recovery-mined-single/single-swap-recovery.json
recovery-pending/anvil.stderr.log
recovery-pending/pending-recovery-broadcast.json
recovery-pending/pending-recovery-deployment.json
recovery-pending/pending-recovery-forge.log
recovery-pending/pending-recovery.json
recovery-replay/anvil.stderr.log
recovery-replay/changed-payload-revert.json
recovery-replay/duplicate-slot-revert.json
recovery-replay/journal-replay-refusals.json
recovery-replay/replay-recovery-broadcast.json
recovery-replay/replay-recovery-deployment.json
recovery-replay/replay-recovery-forge.log
reserve-drift/anvil.stderr.log
reserve-drift/drift-broadcast.json
reserve-drift/drift-deployment.json
reserve-drift/drift-forge.log
reserve-drift/future-drain-moves-reserves.json
reserve-drift/wrong-pre-state-refused.json
shock-order/anvil.stderr.log
shock-order/early-future-shock-mined.json
shock-order/early-shock-refused-on-resume.json
shock-order/late-earlier-shock-mined.json
shock-order/late-out-of-order-refused.json
shock-order/missing-shock-refused.json
shock-order/shock-order-broadcast.json
shock-order/shock-order-deployment.json
shock-order/shock-order-forge.log
stateful-five-turns/anvil.stderr.log
stateful-five-turns/stateful-broadcast.json
stateful-five-turns/stateful-deployment.json
stateful-five-turns/stateful-forge.log
stateful-five-turns/turn-01-engine.json
stateful-five-turns/turn-01-op-1.json
stateful-five-turns/turn-01-reconciliation.json
stateful-five-turns/turn-02-engine.json
stateful-five-turns/turn-02-op-1.json
stateful-five-turns/turn-02-op-2.json
stateful-five-turns/turn-02-reconciliation.json
stateful-five-turns/turn-03-engine.json
stateful-five-turns/turn-03-op-1.json
stateful-five-turns/turn-03-reconciliation.json
stateful-five-turns/turn-04-engine.json
stateful-five-turns/turn-04-op-1.json
stateful-five-turns/turn-04-op-2.json
stateful-five-turns/turn-04-op-3.json
stateful-five-turns/turn-04-reconciliation.json
stateful-five-turns/turn-05-engine.json
stateful-five-turns/turn-05-op-1.json
stateful-five-turns/turn-05-reconciliation.json
```

### `docs/integrations/uniswap/evidence/U2_C4B_evidence/run-8996/`

All listed paths are **new** relative to the directory above.

```text
admission-guards/anvil.stderr.log
admission-guards/invalid-genesis-live-authority-forge.log
admission-guards/invalid-genesis-live-authority.json
admission-guards/r3-duplicate-shocks-forge.log
admission-guards/r3-duplicate-shocks.json
admission-guards/r4-outside-authorized-range-forge.log
admission-guards/r4-outside-authorized-range.json
admission-guards/r4-outside-scenario-forge.log
admission-guards/r4-outside-scenario.json
admission-guards/uint128-genesis-overflow-forge.log
admission-guards/uint128-genesis-overflow.json
authorization/altered.json
authorization/anvil.stderr.log
authorization/authorization-broadcast.json
authorization/authorization-deployment.json
authorization/authorization-forge.log
authorization/fenced-binding.json
authorization/invalid-genesis.json
authorization/missing-binding.json
authorization/owner-fences-attempt.json
authorization/same-domain-re-admission.json
authorization/same-domain-redeployment-forge.log
authorization/same-domain-redeployment.json
authorization/unauthorized-admission.json
authorization/unauthorized-first-turn.json
authorization/wrapped-slippage-transaction.json
cash-and-fees/anvil.stderr.log
cash-and-fees/fees-broadcast.json
cash-and-fees/fees-deployment.json
cash-and-fees/fees-forge.log
cash-and-fees/insufficient-and-no-fee-cash.json
engine/anvil.stderr.log
engine/drain-and-repeated-swaps-engine.json
engine/drain-and-repeated-swaps-op-1.json
engine/drain-and-repeated-swaps-op-2.json
engine/drain-and-repeated-swaps-op-3.json
engine/economic-rejections-without-tx.json
engine/engine-broadcast.json
engine/engine-deployment.json
engine/engine-forge.log
engine/injection-and-raw-part-sells-engine.json
engine/injection-and-raw-part-sells-op-1.json
engine/injection-and-raw-part-sells-op-2.json
engine/injection-and-raw-part-sells-op-3.json
engine/minimum-max-and-padded-buy-engine.json
engine/minimum-max-and-padded-buy-op-1.json
engine/minimum-max-and-padded-buy-op-2.json
engine/minimum-max-and-padded-buy-op-3.json
expiry/anvil.stderr.log
expiry/expired-infrastructure-failure.json
expiry/expired-operation-retry-engine.json
expiry/expired-operation-retry-op-1.json
expiry/expiry-broadcast.json
expiry/expiry-deployment.json
expiry/expiry-forge.log
later-first-turn/anvil.stderr.log
later-first-turn/consecutive-zero-injection-engine.json
later-first-turn/consecutive-zero-injection-op-1.json
later-first-turn/duplicate-shock-reverted.json
later-first-turn/duplicate-slot-refused-before-signing.json
later-first-turn/later-broadcast.json
later-first-turn/later-deployment.json
later-first-turn/later-forge.log
later-first-turn/reserve-bound-without-transaction.json
later-first-turn/zero-injection-and-reserve-bound-engine.json
later-first-turn/zero-injection-and-reserve-bound-op-1.json
pending-outcome/anvil.stderr.log
pending-outcome/pending-broadcast.json
pending-outcome/pending-deployment.json
pending-outcome/pending-forge.log
pending-outcome/pending-outcome-unknown.json
reserve-drift/anvil.stderr.log
reserve-drift/drift-broadcast.json
reserve-drift/drift-deployment.json
reserve-drift/drift-forge.log
reserve-drift/future-drain-moves-reserves.json
reserve-drift/wrong-pre-state-refused.json
shock-order/anvil.stderr.log
shock-order/early-future-shock-mined.json
shock-order/early-shock-refused-on-resume.json
shock-order/late-earlier-shock-mined.json
shock-order/late-out-of-order-refused.json
shock-order/missing-shock-refused.json
shock-order/shock-order-broadcast.json
shock-order/shock-order-deployment.json
shock-order/shock-order-forge.log
```

### `docs/integrations/uniswap/evidence/U2_CP3_CORRECTION_REVIEW_probes/`

All listed paths are **new** relative to the directory above.

```text
full_suite.log
mutate.ps1
mutate_orig_r3c.ps1
mutations_M6_fullsuite.log
mutations_orig_r3c_r3d.log
mutations_r3d.log
probe_a.rs
probe_a2.rs
probes.log
probes_q1c.log
red_and_m5.INVALID_stale_mtime.log
red_and_m5.log
red_and_m5.ps1
```

### `docs/integrations/uniswap/evidence/U2_CP5_FIX_EVIDENCE/`

All listed paths are **new** relative to the directory above.

```text
F1-red.log
F2-red.log
F3-final-missing.log
F3-final-opt-out.log
F3-missing-foundry.log
F3-red.log
F4-green.log
F4-red.log
final-forge-fmt.log
final-identity-rs.log
final-market-settlement.log
forge-build.log
forge-fmt.log
identity-rs.log
lib-green.log
market-settlement.log
protected-hashes.json
```

### `docs/integrations/uniswap/evidence/U2_CP5_OWNER_EVIDENCE/`

All listed paths are **new** relative to the directory above.

```text
F1-adoption-green.log
F1-adoption-red.log
F1-green.log
F1-other-attempt-red.log
F1-other-turn-red.log
F4-green.log
F4-reserve-green.log
M04-targeted.log
M08-targeted.log
M09-targeted.log
M10-targeted.log
M11-targeted.log
M12-targeted.log
M13-targeted.log
M14-targeted.log
M15-targeted.log
M19-targeted.log
M20-targeted.log
M21-targeted.log
M27-targeted.log
first-scratch-M04-targeted.log
first-scratch-mutation-run.log
first-scratch-targeted-mutants.json
forge-build.log
forge-fmt.log
identity-rs.log
live-gate-missing.log
live-gate-normal.log
live-gate-skip.log
market-settlement.log
mutation-fast-baseline.log
mutation-rerun.log
mutation-rpc-baseline.log
mutation-run.log
processes.json
protected-hashes.json
reviewer-log-index.json
reviewer-mutation-results.txt
run_targeted_mutants.py
second-scratch-M04-targeted.log
second-scratch-mutation-run.log
second-scratch-targeted-mutants.json
targeted-mutants.json
```

### `docs/integrations/uniswap/evidence/U2_WORKSTREAM_A_probes/`

All listed paths are **new** relative to the directory above.

```text
baseline.log
mutate.ps1
mutate2.ps1
mutations.log
mutations2.log
probe_a.log
probe_a.rs
```
