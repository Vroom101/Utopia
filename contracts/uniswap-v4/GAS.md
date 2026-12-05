# U1-E local build and test measurements

`forge fmt --check`, `forge build --sizes`, and `forge test` passed. The full run reported 118 passed, 0 failed, and 0 skipped. The security suites hold 54 adversarial tests plus 14 identity vector tests, and the standalone Rust crate `identity-rs` passed 12 tests with `cargo test --offline` (command in [OPERATION_IDENTITY.md](OPERATION_IDENTITY.md)). The parity summaries aggregate the counters written by the individual tests. [Swap coverage](test-results/parity_summary.json#L1) · [Shock runner](test/RawShockParity.t.sol#L122) · [Shock coverage](test-results/shock_summary.json#L1)

## Compiler and bytecode

Forge 1.10.0 used Solidity `0.8.26+commit.8a97fa7a`, Cancun, via IR, the optimizer enabled at 200 runs, and IPFS metadata hashing. The build used the default size limits and the full tests used the default gas limit of 1,073,741,824. Initcode measurements exclude constructor arguments. [Foundry profile](foundry.toml#L1) · [Toolchain and pins](DEPENDENCIES.lock.md#L5) · [Hook artifact](out/AgentCapitalMarketHook.sol/AgentCapitalMarketHook.json#L1)

| Contract from `forge build --sizes` | Runtime bytes | Initcode bytes |
| --- | ---: | ---: |
| [AgentCapitalMarketHook](src/AgentCapitalMarketHook.sol#L18) | 10,757 | 12,281 |
| [AgentCapitalSwapRouter](src/AgentCapitalSwapRouter.sol#L15) | 4,477 | 4,785 |
| [ControlledGameToken](src/tokens/ControlledGameToken.sol#L6) | 2,353 | 3,310 |
| [PoolManager](https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/PoolManager.sol#L70) | 17,151 | 17,336 |
| BalanceDeltaLibrary | 111 | 139 |
| BeforeSwapDeltaLibrary | 111 | 139 |
| CurrencyLibrary | 111 | 139 |
| LPFeeLibrary | 215 | 244 |
| ProtocolFeeLibrary | 113 | 141 |
| StateLibrary | 269 | 299 |

Hook addresses are mined per constructor arguments, which now include the scenario id and the shock schedule root, so they differ from earlier runs. Every mined address carries permission mask `0x2a88`. The initcode figures exclude constructor arguments.

## Shock gas and coverage

`forge test --gas-report --match-test 'testDrainClampsAt2000WithRealBacking|testDrainAtFloorDoesNotMoveTokens|testAuthorizedShockThenSwapRejectsNativeReserveBound'` measured one positive drain, one zero drain, and one positive injection, each with a 4-level Merkle proof. Across those calls, `applyRawShock` measured 67,057 gas minimum, 117,559 average, 139,514 median, and 146,108 maximum, so the proof check adds roughly 15,000 gas over the earlier 52,293 to 111,372 range. `executeSwap` measured 89,616 gas in the same run. [Control tests](test/RawShockControls.t.sol#L11)

The Engine-derived tests covered 244 isolated shocks and 100 two-Turn sequences with 200 START shocks and 500 swaps. Every shock now carries a Merkle proof against an immutable root built from the 444 vector shocks, and every proof verified. Four upstream `RULESET_RANGE` probes reverted on-chain with `PARAMS`. The backing invariant ran after each applied shock, each sequence swap, each Turn RECORD, and each range probe. Run `scripts/summarize-shocks.ps1` after the full suite to combine the four measured fragments. [Vector generation](oracle/README.md#L127) · [Backing and supply assertions](test/RawShockParity.t.sol#L391) · [Coverage report](test-results/shock_summary.json#L1)

The initial drain test reverted before the hook entry point existed. Compilation then caught an unsupported `Currency` inequality, and the first vector parser run rejected the request field name `type` until it was mapped through a separate wire type. The final run produced no Engine mismatches. [Shock implementation](src/AgentCapitalMarketHook.sol#L163) · [Wire schema](test/RawShockParity.t.sol#L22)

## Cross-language identity check

`cd contracts/uniswap-v4/identity-rs && CARGO_TARGET_DIR=<system temp dir> cargo test --offline` ran 12 tests and all passed. The crate re-implements only the word layout, Keccak-256, and the sorted-pair tree, and asserts the same `identity-rs/vectors.json` as `OperationIdentityVectorTest`. Dependencies are `sha3` 0.11 without default features and, for tests, `hex` 0.4 and `serde_json`, resolved from the offline cache with the workspace lockfile.

## Per-test gas

The figures are from the full test run. Shock-control tests include local fixture deployment and seeding. Parity tests pause gas metering during JSON decoding. [Shock controls](test/RawShockControls.t.sol#L11) · [Shock parity](test/RawShockParity.t.sol#L122) · [Swap vectors](test/NativeVectorParity.t.sol#L35) · [Market tests](test/AgentCapitalMarket.t.sol#L17) · [Market invariants](test/MarketInvariants.t.sol#L28)

| Suite | Test | Gas |
| --- | --- | ---: |
| MarketControlsTest | testControllerInitializesAndSeedsOnlyOnce | 790,844 |
| MarketControlsTest | testFrozenSupplyAndTransferControls | 163,345 |
| MarketControlsTest | testRestrictedSwapAndCoreLiquidity | 829,363 |
| MarketGcFirstTest | testBuyReserveBounds | 1,272,413 |
| MarketGcFirstTest | testCashFloorAndReservePrecedence | 1,784,426 |
| MarketGcFirstTest | testExactInRejections | 4,828,439 |
| MarketGcFirstTest | testExactOutOneRaw | 1,220,499 |
| MarketGcFirstTest | testExactOutRejections | 3,298,198 |
| MarketGcFirstTest | testGenesisExactInBuys | 1,732,630 |
| MarketGcFirstTest | testGenesisExactOutBuys | 1,732,053 |
| MarketGcFirstTest | testGenesisSells | 1,732,596 |
| MarketGcFirstTest | testOneBelowCashFloorRejects | 650,252 |
| MarketGcLastTest | testBuyReserveBounds | 1,272,603 |
| MarketGcLastTest | testCashFloorAndReservePrecedence | 1,784,655 |
| MarketGcLastTest | testExactInRejections | 4,829,304 |
| MarketGcLastTest | testExactOutOneRaw | 1,220,704 |
| MarketGcLastTest | testExactOutRejections | 3,298,772 |
| MarketGcLastTest | testGenesisExactInBuys | 1,733,060 |
| MarketGcLastTest | testGenesisExactOutBuys | 1,732,423 |
| MarketGcLastTest | testGenesisSells | 1,732,618 |
| MarketGcLastTest | testOneBelowCashFloorRejects | 650,365 |
| MarketInvariantsTest | testControllerAndOtherCannotModifyCoreLiquidity | 479,489 |
| MarketInvariantsTest | testDonateRevertsWithoutCoreLiquidity | 324,097 |
| MarketInvariantsTest | testIndependentPoolsAndClaimMintBurnBothDirections | 1,211,865 |
| MarketInvariantsTest | testPinnedHookPermissionMaskExactly | 12,549 |
| MarketInvariantsTest | testRawCannotUsePartGcBacking | 1,251,843 |
| MarketInvariantsTest | testRevertAfterHookAccountingRollsBackClaimsReservesAndBalances | 863,388 |
| MarketInvariantsTest | testShortSettlementRevertsCurrencyNotSettled | 754,717 |
| NativeArithmeticParityTest | testArithmetic00 | 763,568,525 |
| NativeArithmeticParityTest | testArithmetic01 | 764,195,832 |
| NativeArithmeticParityTest | testArithmetic02 | 768,565,836 |
| NativeArithmeticParityTest | testArithmetic03 | 773,544,874 |
| NativeArithmeticParityTest | testArithmetic04 | 774,312,597 |
| NativeArithmeticParityTest | testArithmetic05 | 765,598,094 |
| NativeArithmeticParityTest | testArithmetic06 | 763,814,374 |
| NativeArithmeticParityTest | testArithmetic07 | 769,658,159 |
| NativeArithmeticParityTest | testArithmetic08 | 774,980,993 |
| NativeArithmeticParityTest | testArithmetic09 | 775,248,884 |
| NativeSequenceParityTest | testStatefulEngineSequencesIncludingReverts | 564,914,973 |
| NativeVectorParityTest | testEngineSwapBoundaryAndProvisionalV4ExactOutFirstHalf | 520,012,623 |
| NativeVectorParityTest | testEngineSwapBoundaryAndProvisionalV4ExactOutSecondHalf | 616,712,411 |
| OperationIdentityVectorTest | testAttemptIdVectors | 180,461 |
| OperationIdentityVectorTest | testDomainSeparationEveryFieldChangesEveryCommitment | 10,592 |
| OperationIdentityVectorTest | testEveryIdentityComponentChangesMatchDomainAndRecoveryPreservesIt | 40,030 |
| OperationIdentityVectorTest | testLogicalMatchIdVectors | 213,394 |
| OperationIdentityVectorTest | testLogicalShockKeyVectors | 313,800 |
| OperationIdentityVectorTest | testLogicalSwapKeyVectors | 347,211 |
| OperationIdentityVectorTest | testMatchDomainVectors | 276,791 |
| OperationIdentityVectorTest | testMerkleWorkedExample | 141,230 |
| OperationIdentityVectorTest | testScenarioIdVectors | 149,155 |
| OperationIdentityVectorTest | testShockLeafVectors | 347,034 |
| OperationIdentityVectorTest | testShockPayloadVectors | 213,594 |
| OperationIdentityVectorTest | testSwapPayloadVectors | 346,339 |
| OperationIdentityVectorTest | testTypehashStringsAndConstants | 113,007 |
| OperationIdentityVectorTest | testVectorChainIsInternallyConsistent | 53,279 |
| RawShockControlsTest | testAuthorizedShockThenSwapRejectsNativeReserveBound | 18,318,122 |
| RawShockControlsTest | testDrainAtAndBelowFloorConsumesZeroRealizationIds | 17,979,736 |
| RawShockControlsTest | testDrainAtFloorDoesNotMoveTokens | 17,808,368 |
| RawShockControlsTest | testDrainClampsAt2000WithRealBacking | 17,867,619 |
| RawShockControlsTest | testInjectClampsAt16000AndCeilingShockNeedsNoVaultFunding | 18,630,388 |
| RawShockControlsTest | testInjectionInsufficientAllowanceRollsBackAndIdCanBeRetried | 18,590,474 |
| RawShockControlsTest | testInjectionInsufficientBalanceRollsBackAllowanceAndId | 18,042,487 |
| RawShockControlsTest | testOnlyDedicatedShockControllerCanApply | 18,264,104 |
| RawShockControlsTest | testPartAndUnknownPoolRejectWithoutConsumingId | 17,917,431 |
| RawShockParityTest | testEngineIsolatedRawShocks | 868,461,984 |
| RawShockParityTest | testEngineRawShockSequencesFirstHalf | 312,998,726 |
| RawShockParityTest | testEngineRawShockSequencesSecondHalf | 314,035,061 |
| RawShockParityTest | testEngineRulesetRangeProbesRejectOnChain | 152,609,517 |
| SecurityMarketTest | testAuthorizationDirectPoolManagerAndSecondRouterSwaps | 851,000 |
| SecurityMarketTest | testAuthorizationLiquidityAddRemoveAndDonate | 444,604 |
| SecurityMarketTest | testAuthorizationOnlyExecutorCanSubmitEvenAgainstController | 375,070 |
| SecurityMarketTest | testAuthorizationUnauthorizedInitializeAndSeed | 385,902 |
| SecurityMarketTest | testAuthorizationUnauthorizedShockCaller | 628,173 |
| SecurityMarketTest | testCustodyEveryExternalMutatorRejectsDirectAttackerCalls | 968,273 |
| SecurityMarketTest | testCustodyUnlistedAccountCannotReceiveTokens | 304,911 |
| SecurityMarketTest | testIdentityForgedKeyForOtherDomainScenarioHookOrChainRejected | 542,466 |
| SecurityMarketTest | testIdentityForgedKeyPayloadTurnSeatMinOutAndAccount | 979,191 |
| SecurityMarketTest | testIdentitySeatRecipientAndNoCrossSeatSpending | 1,012,685 |
| SecurityMarketTest | testIdentityTruncatedAndExtraHookDataRejected | 408,009 |
| SecurityMarketTest | testIdentityUnregisteredSeatAndFrozenRegistry | 362,891 |
| SecurityMarketTest | testIsolationRawIdCannotCrossToPart | 448,844 |
| SecurityMarketTest | testIsolationSameDomainDifferentScenarioRejectsAuthorization | 30,076,043 |
| SecurityMarketTest | testIsolationSameMatchSecondHookInstanceRejectsFirstHooksAuthorization | 170,209,972 |
| SecurityMarketTest | testIsolationTwoMatchesOnOnePoolManager | 29,705,673 |
| SecurityMarketTest | testReplayDistinctTurnSeatAndIntentEachAcceptedExactlyOnce | 1,613,923 |
| SecurityMarketTest | testReplayIdenticalShockReverts | 572,468 |
| SecurityMarketTest | testReplayModifiedPayloadSameSlotCannotExecuteTwice | 994,635 |
| SecurityMarketTest | testReplayModifiedShockPayloadWithValidProofReverts | 1,027,310 |
| SecurityMarketTest | testReplayRecoveryRederivesSameDomainAndNewAttemptGetsFreshDomain | 201,089,956 |
| SecurityMarketTest | testReplaySwapSameIdAndAfterShock | 869,985 |
| SecurityMarketTest | testSettlementFailureLeavesOperationUnusedAndRetryWorks | 1,068,426 |
| SecurityMarketTest | testSettlementInt256AndInt128BoundariesAndZero | 551,601 |
| SecurityMarketTest | testSettlementNestedManagerUnlockAndUnsettledTakeMint | 555,253 |
| SecurityReentrancyTest | testReentrancyTokenCannotApplyShockDuringSettlement | 1,046,528 |
| SecurityReentrancyTest | testReentrancyTokenCannotCallUnlockCallbackDuringSettlement | 627,494 |
| SecurityReentrancyTest | testReentrancyTokenCannotReenterExecutorSwap | 890,974 |
| SecurityRegressionTest | testFundedSeatCannotUseLegacyDirectSwap | 17,279,924 |
| SecurityRegressionTest | testShockWithCallerSelectedIdentifierSignatureIsGone | 17,289,348 |
| SecurityRegressionTest | testShockWithoutBoundIdentityCannotMoveReserves | 17,279,587 |
| SecurityShockScheduleTest | testScenarioConstructorRejectsZeroRootAndZeroScenario | 410,233,057 |
| SecurityShockScheduleTest | testScenarioContractDoesNotEnforceShockOrderingOrCompleteness | 607,328 |
| SecurityShockScheduleTest | testScenarioFailedSettlementLeavesKeyUnconsumedAndScheduledShockRetries | 1,309,028 |
| SecurityShockScheduleTest | testScenarioIdenticalShockReplayReverts | 575,005 |
| SecurityShockScheduleTest | testScenarioInsufficientVaultBalanceLeavesKeyUnconsumed | 569,548 |
| SecurityShockScheduleTest | testScenarioInvalidProofShapesRevertWithoutConsuming | 608,692 |
| SecurityShockScheduleTest | testScenarioMagnitudeOutsideNativeRangeRevertsBeforeProofCheck | 89,841 |
| SecurityShockScheduleTest | testScenarioModifiedShockReplayWithValidProofRevertsBecauseLogicalKeyConsumed | 1,323,426 |
| SecurityShockScheduleTest | testScenarioOtherMatchDomainInstanceRejectsProof | 75,039,435 |
| SecurityShockScheduleTest | testScenarioPartPoolAndUnknownPoolRejectedAsParams | 509,547 |
| SecurityShockScheduleTest | testScenarioProofForAnotherLeafCannotBorrowParameters | 1,078,378 |
| SecurityShockScheduleTest | testScenarioRootAndScenarioCannotBeReplaced | 916,978 |
| SecurityShockScheduleTest | testScenarioScheduledShockAppliesAndEmitsIndependentReceipt | 516,113 |
| SecurityShockScheduleTest | testScenarioSecondInstanceWithSameScheduleKeepsSeparateConsumption | 55,608,505 |
| SecurityShockScheduleTest | testScenarioUnscheduledTurnAndUnscheduledMagnitudeRevert | 601,485 |
| SecurityShockScheduleTest | testScenarioWrongRootInstanceRejectsProofForPrimaryRoot | 137,347,857 |
| SecurityShockScheduleTest | testScenarioWrongScenarioIdInstanceRejectsProof | 16,954,098 |
| SecurityShockScheduleTest | testScenarioWrongTurnMagnitudeAndDirectionAreEachRejected | 577,217 |
| SecurityShockScheduleTest | testScenarioZeroRealizedShockConsumesLogicalKey | 1,823,914 |

# U2 Checkpoint 2 measurements (local EVM, recovery session)

**Superseded in part** by "U2 F-2 and execution binding V2 measurements" at the end of this file: `applyRawShock` was removed and `admit`, `executeSwap` and the sizes changed. The figures in this section are kept as measured before that change.

All figures below are measurements from forge 1.10.0 with the unchanged `foundry.toml` (Solidity 0.8.26, Cancun, via IR, optimizer 200 runs, default size limits). They are not limits or guarantees.

## Contract sizes (`forge build --sizes`, no size-limit override)

| Contract | Runtime bytes | Initcode bytes | Runtime margin to 24,576 | Initcode margin to 49,152 |
| --- | ---: | ---: | ---: | ---: |
| DeploymentAuthority | 19,082 | 19,292 | 5,494 | 29,860 |
| SettlementCustodian | 4,093 | 4,307 | 20,483 | 44,845 |
| AttemptToken | 2,766 | 3,732 | 21,810 | 45,420 |
| AgentCapitalMarketHook (U1, unchanged) | 10,757 | 12,281 | 13,819 | 36,871 |
| AgentCapitalSwapRouter (U1, unchanged) | 4,477 | 4,785 | 20,099 | 44,367 |

## Representative calls (`forge test --match-contract U2CGas --gas-report --isolate`)

`--isolate` runs every top-level call as its own transaction, so accounts and storage start cold. One representative call per test in `test/U2CGas.t.sol`; the attempt has 6 Seats. Function gas excludes the 21,000 transaction base.

| Call | Case | Gas (function) | Test total |
| --- | --- | ---: | ---: |
| `DeploymentAuthority.admit` | 6 Seats, 3 tokens, full 256-index Seat scan (D2) | 1,572,987 to 1,573,020 (23 calls incl. set-up admits) | 1,709,184 |
| `DeploymentAuthority.executeSwap` | RAW buy, RAW sell, PART buy, PART sell (authority + custodian + router + hook) | 299,336 to 299,460 (4 calls) | 537,384 to 537,836 |
| `DeploymentAuthority.applyRawShock` | inject 5 %, drain 10 %, drain at the 2,000 floor (realized 0) | 87,429 min, 147,204 median, 150,151 max (3 calls) | 351,282 to 394,321 |
| `DeploymentAuthority.fence` | | 58,583 | 64,265 |
| `DeploymentAuthority.complete` | | 58,451 | 64,441 |
| `DeploymentAuthority.rotateOperators` | separation re-run over 6 Seats | 135,226 | 143,125 |

Deployment cost in the same run: DeploymentAuthority 3,810,355; SettlementCustodian 961,987; AttemptToken 734,592; AgentCapitalSwapRouter 1,044,988 (the hook is etched in this fixture, so no deployment figure).

Fix D2 makes `admit` read every Seat index (256 router reads). In the non-isolated `test_adv20_gasAdmitExecuteSwapAndShock` measurement `admit` went from 820,897 gas before the fix to 1,577,437 after it (+756,540, the cost of the 250 extra router reads); `admit` is a one-off owner transaction per attempt. The same test measured `executeSwap` through authority and custodian at 305,425, `applyRawShock` (5-level proof) at 149,139, a direct cold router swap at 198,866, so authority plus custodian overhead 106,559.

## Parity through the authority (counts from the full run)

- `U2CVectorsThroughAuthorityTest`: 1,328 swap vectors (1,230 accepted and Engine-equal, 56 rejected by the hook with the Engine code, 10 ledger-level, 4 zero input, 6 larger than the buffer, 22 start states outside the bounds), 1,000 arithmetic vectors (431 accepted and Engine-equal, 484 rejected by the hook with the Engine code, 85 zero input) and 1,500 sequence actions from 200 sequences (1,149 accepted, 151 rejected same code, 200 zero input), 0 mismatches.
- `U2CShockVectorsThroughAuthorityTest` (new): 244 isolated shocks and 100 two-Turn sequences (200 shocks, 500 swaps: 476 accepted and Engine-equal, 6 rejected by the hook with the Engine code, 17 zero input refused by the authority, 1 RAW sell at the 16,000 ceiling refused as larger than the buffer where the Engine says RESERVE_BOUND), plus the 4 RULESET_RANGE probes, all through `applyRawShock` and `executeSwap`.
- `U2CQualificationTest.test_L1_historicalOutOfBoundsFixturesRefusedAtAdmission`: the 22 historical out-of-bounds swap start states are each seeded on a hook and refused at admission with `BadGenesis`.

# U2 F-2 and execution binding V2 measurements (local EVM)

Same compiler settings (forge 1.10.0, unchanged `foundry.toml`, no size-limit override). Measurements, not limits.

## Contract sizes (`forge build --sizes`)

| Contract | Runtime bytes | Initcode bytes | Runtime margin to 24,576 | Initcode margin to 49,152 | Change from the previous section (runtime) |
| --- | ---: | ---: | ---: | ---: | ---: |
| DeploymentAuthority | 21,656 | 21,866 | 2,920 | 27,286 | +2,574 |
| SettlementCustodian | 4,373 | 4,594 | 20,203 | 44,558 | +280 |
| AttemptToken | 2,766 | 3,732 | 21,810 | 45,420 | 0 |
| AgentCapitalMarketHook (U1, unchanged) | 10,757 | 12,281 | 13,819 | 36,871 | 0 |
| AgentCapitalSwapRouter (U1, unchanged) | 4,477 | 4,785 | 20,099 | 44,367 | 0 |

The authority's runtime margin is now 2,920 bytes. Further on-chain checks in the authority should be budgeted against it.

## Representative calls (`forge test --match-contract U2CGas --gas-report --isolate`)

| Call | Case | Gas (function) | Test total |
| --- | --- | ---: | ---: |
| `DeploymentAuthority.admit` (V2) | 6 Seats, 3 tokens, full 256-index Seat scan | 1,601,968 to 1,602,001 (23 calls incl. set-up admits) | 1,751,210 |
| `DeploymentAuthority.executeSwap` (with binding digest and `firstTurn` check) | RAW buy, RAW sell, PART buy, PART sell | 303,069 to 303,193 (4 calls) | 568,688 to 569,179 |
| `DeploymentAuthority.executeShock(ShockOp)` | drain 10 % at the 2,000 floor (realized 0) | 122,600 | 413,544 |
| `DeploymentAuthority.executeShock(ShockOp)` | inject 5 %, drain 10 % | 182,375 median, 185,322 max | 453,085 to 456,117 |
| `DeploymentAuthority.fence` | | 58,539 | 64,203 |
| `DeploymentAuthority.complete` | | 58,429 | 64,467 |
| `DeploymentAuthority.rotateOperators` | | 135,398 | 143,322 |

The three `executeShock` calls give min 122,600, median 182,375, max 185,322. Against `applyRawShock` in the previous section (87,429 / 147,204 / 150,151) the F-2 bindings add about 35,000 gas per shock: the logical key recomputation, the pre- and post-state reads, the custodian ordinal call and the two receipts. `admit` is about 29,000 higher (the four genesis fields, `gcSupply`, `firstTurn`, the stored RAW pool id). `executeSwap` is about 3,700 higher (the digest and `firstTurn` checks).

Deployment cost in the same run: DeploymentAuthority 4,760,524; SettlementCustodian 1,022,263; AttemptToken 734,592; AgentCapitalSwapRouter 1,044,988.

Non-isolated `test_adv20_gasAdmitExecuteSwapAndShock` (`-vv`): `admit` 1,606,649; `executeSwap` through authority and custodian 309,258; `executeShock` (5-level proof) 189,302; direct cold router swap 198,870; authority plus custodian overhead per swap 110,388.

## Parity through the authority

- `U2CVectorsThroughAuthorityTest`: unchanged counts, now with the binding digest on every `executeSwap`; 0 mismatches.
- `U2CShockVectorsThroughAuthorityTest`: the same 244 isolated shocks, 100 two-Turn sequences and 4 RULESET_RANGE probes, now through `executeShock(ShockOp)`. Each op carries the vector-derived pre-state (`previousReserveQty`, the RAW mGC), the planned post-state (`newReserveQty`) and the next ordinal of the shared sequence; each `ShockSettled` receipt is checked. 0 mismatches.
