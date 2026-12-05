# U2 integration parity report

**EXECUTION_NOT_VERIFIED / UNCALIBRATED / RANKED_NOT_AUTHORIZED**

The verified results below are for the bounded C4b fixtures on disposable local Anvil chain 31337 with virtual assets. Recovery reopens the orchestrator and durable journal in the test process with a freshly connected real port. The Anvil process, block history, admitted binding, and deployed contracts remain in place. The tests compare committed output with an independent invocation of the unchanged Economy Engine. [Live test source](../../../contracts/uniswap-v4/market-settlement/tests/anvil_live/c4b2.rs)

## Verified recovery

| Test | Result | Evidence |
|---|---|---|
| `c4b2::live_recovery_mined_but_unrecorded_single_swap_keeps_original_ordinal` | The journal at interruption contained `SUBMITTED` and no Turn checkpoint. Reopen found the existing status-1 receipt. The transaction remained `0x461cd243979472dc96b31975fab4b40ffaf1c2ef85d89d979c156988553995e1` / 1, block 28 and ordinal 1 stayed unchanged, and one fee-bearing application was published. | [JSON](evidence/U2_C4B_evidence/run-53080/recovery-mined-single/single-swap-recovery.json) |
| `c4b2::live_recovery_keeps_pending_entitlement_and_reconciles_original_transaction` | Reopen while pending preserved the 100,400 mGC reservation and one recorded submission. The test mined that transaction on the original Anvil. A second reopen applied it once with the same hash and ordinal. No `RELEASED` record appeared, and replacement funding was refused. | [JSON](evidence/U2_C4B_evidence/run-53080/recovery-pending/pending-recovery.json) |
| `c4b2::live_recovery_rejects_modified_payload_and_duplicate_logical_operation` | The durable journal refused a second `PREPARED` for the same key and quarantined a request changed after sealing. Neither refusal mined a block or published a checkpoint. The real contract rejected both the same-payload replay and the changed-payload replay of that consumed key. | [Journal](evidence/U2_C4B_evidence/run-53080/recovery-replay/journal-replay-refusals.json), [Duplicate receipt](evidence/U2_C4B_evidence/run-53080/recovery-replay/duplicate-slot-revert.json), [Changed-payload receipt](evidence/U2_C4B_evidence/run-53080/recovery-replay/changed-payload-revert.json) |
| `c4b2::live_recovery_reopens_every_interruption_boundary_without_resettling` | The nine cases below cover all seven requested boundaries and two additional cuts. Each checks the original chain view and block hash on reopen, one `TURN_COMMITTED`, one `APPLIED` per operation, two native action fees for the two distinct swaps, and one durable checkpoint. A second reopen verifies the same application without another journal record or chain transaction. | Per-case evidence below |

In the two-swap cases, ordinal progress after reopening is confined to operations that had yet to settle. Every already-mined operation retains its original hash and block hash, with one journaled submission. At the publication-before-journal boundary, both the original checkpoint bytes and modification time are preserved. Each row contains the journal and receipts at interruption and after reconciliation.

| Cut in the two-swap Turn | Custodian ordinal at interruption and after recovery | RAW hash / ordinal | PART hash / ordinal | Evidence |
|---|---:|---|---|---|
| Before reservation | 0 to 2 | `0xf36e32a73893292e7a4028ca984a2ad1ae98f642655888a94ea0245ac3597619` / 1 | `0x71c3c41018431ce937f2a8c8f8529c1eb1f0c5d22556ce1afc0518c4749c10aa` / 2 | [JSON](evidence/U2_C4B_evidence/run-53080/recovery-boundaries/before-reservation/recovery.json) |
| After reservation | 0 to 2 | `0x1597e7bb5e33aef2340a638139a32e930f05c11d560a065ecfbfc75b853fdfc0` / 1 | `0x87a67178f9d1298830a810ca600561310715b8134a782cfacdca7b9be4214355` / 2 | [JSON](evidence/U2_C4B_evidence/run-53080/recovery-boundaries/after-reservation/recovery.json) |
| Signed before journal submission record | 0 to 2 | `0xf77a2db41c64890c3fe31b894e0873a81fcb36d4789ba0ab13e968c844ef22e4` / 1 | `0x14c0bc5d315de7a12d6bd678ed9f4d8483bc4af79f6ee9afb9ff1bcd582f741f` / 2 | [JSON](evidence/U2_C4B_evidence/run-53080/recovery-boundaries/signed-before-journal/recovery.json) |
| Before submission | 0 to 2 | `0x30da4354bfef2abfda4de7f21e8e89609d333199639c08921d9ddbe9cd6d0e3a` / 1 | `0x34deb337cf9af82016722983549af8c4ce0b034dcb54c59b0cf506452e67e012` / 2 | [JSON](evidence/U2_C4B_evidence/run-53080/recovery-boundaries/before-submission/recovery.json) |
| After submission with no recorded outcome | 1 to 2 | `0xd38d9da4b92906b8f60920105548ae905a55124c377554c9f7a32aba59ede088` / 1 | `0x969212d0f3b3009f3aa86b13027152a8f6a5049302bd70d14505e65426fbfef9` / 2 | [JSON](evidence/U2_C4B_evidence/run-53080/recovery-boundaries/mined-response-unrecorded/recovery.json) |
| Receipt read before confirmation was written | 1 to 2 | `0xc0cf4aab90fa067ebade4ef4873d8537ca04470213b64d1497181327d6331286` / 1 | `0x3530a132ad976fc5e30dff062fbff17bf3f9644e76c6b502b21c0022017e0141` / 2 | [JSON](evidence/U2_C4B_evidence/run-53080/recovery-boundaries/receipt-read-unconfirmed/recovery.json) |
| After confirmed settlement of the first operation | 1 to 2 | `0x59e5d5b01a76721f6e63ebf1372c2978da505cfc0e7234e251bacd04c8f0afec` / 1 | `0x3172df6fa79fedcdeed811b73bcc56aa2229663606848ecaf0200ec254bf349d` / 2 | [JSON](evidence/U2_C4B_evidence/run-53080/recovery-boundaries/confirmed-before-next-operation/recovery.json) |
| Before local economic application | 2 to 2 | `0xb5f11605e8eccb3a36760d37a5079763d75a2a52a27a223fc1f6e7fe6ca4efd4` / 1 | `0x7cbdf9d0c204667377a8f05624c61f3e912deafe0a9888fbcd280752e7717e7d` / 2 | [JSON](evidence/U2_C4B_evidence/run-53080/recovery-boundaries/before-economic-application/recovery.json) |
| After application before journal completion | 2 to 2 | `0xac1cc32cf3e0ef7d9aa6c14d5fe3fefc720132944845ed0aaf6625bc88e48602` / 1 | `0x1899e0b046a3787e88ff9dd5f48023748119edf348bcf27ea5e5a551c01e53da` / 2 | [JSON](evidence/U2_C4B_evidence/run-53080/recovery-boundaries/after-application-before-journal/recovery.json) |

The separately mined pending recovery used `0xc7a8e5203b343ed38a2d7b0cbbf54f275df0c8ac8e16e3dc969b2802376ff952` / 1. The on-chain duplicate and modified-payload probes both proposed ordinal 2 and reverted with status `0x0`; the custodian stayed at ordinal 1. Their hashes are `0xe7a2a21bb1519dc5601e00a6fe0d26b46e118d002f159a470b0e270732c98546` and `0xfce448a48dc0198bbd88522e46e8fd346de42a04aa81b5185bd2d57b2c6a5a5b`, respectively. [Pending recovery](evidence/U2_C4B_evidence/run-53080/recovery-pending/pending-recovery.json), [Duplicate receipt](evidence/U2_C4B_evidence/run-53080/recovery-replay/duplicate-slot-revert.json), [Changed-payload receipt](evidence/U2_C4B_evidence/run-53080/recovery-replay/changed-payload-revert.json)

## Verified five-Turn production and retail fixture

`c4b2::live_stateful_production_retail_and_shocks_reconcile_every_turn` starts from the P20 genesis fixture and carries the actual committed Engine output forward. It exercises facility construction and activation, Producer and Manufacturer jobs, RAW and PART buys and sells, the Trader job, online listing and stock movement, four NPC purchases, and mandatory operating charges. Five Turns produce six real swaps and two real shocks. Per-Turn JSON records the independent Engine state and events, the published state and events, the live reserves and market GC backing, and ERC-20 balances and ERC-6909 claims. Each row has zero unexplained differences.

| Turn | Ordinal before and after | RAW qty / mGC | PART qty / mGC | Market GC backing (mGC) | NPC purchases | Evidence |
|---|---:|---:|---:|---:|---:|---|
| 1 | 0 to 1 | 3,991 / 40,100,400 | 1,500 / 43,200,000 | 83,300,400 | 0 | [JSON](evidence/U2_C4B_evidence/run-53080/stateful-five-turns/turn-01-reconciliation.json) |
| 2 | 1 to 3 | 4,369 / 40,300,400 | 1,500 / 43,200,000 | 83,500,400 | 0 | [JSON](evidence/U2_C4B_evidence/run-53080/stateful-five-turns/turn-02-reconciliation.json) |
| 3 | 3 to 4 | 4,369 / 40,300,400 | 1,491 / 43,470,000 | 83,770,400 | 0 | [JSON](evidence/U2_C4B_evidence/run-53080/stateful-five-turns/turn-03-reconciliation.json) |
| 4 | 4 to 7 | 3,936 / 40,269,776 | 1,493 / 43,411,943 | 83,681,719 | 0 | [JSON](evidence/U2_C4B_evidence/run-53080/stateful-five-turns/turn-04-reconciliation.json) |
| 5 | 7 to 8 | 3,928 / 40,354,776 | 1,493 / 43,411,943 | 83,766,719 | 4 | [JSON](evidence/U2_C4B_evidence/run-53080/stateful-five-turns/turn-05-reconciliation.json) |

For both scheduled shocks, the Engine emits `SHOCK_APPLIED` before the observation digests and action events. On the live side, the fixture's observation gate reads the successful shock receipt and checks live reserves against the WAIT-only START projection before the first swap reservation. It then independently resolves the fixture's native frames and matches the final digest. The orchestrator uses a sealed deterministic plan, and the fixture witnesses the observation gate through a checkpoint. Live Agent input collection is outside this fixture.

| Turn | Realized START change | Shock hash / ordinal | Block at the observation gate | First swap block | Evidence |
|---|---|---|---:|---:|---|
| 2 | Inject 399 RAW | `0xd2d13741863e04ec05466df4d209eb52568cca6f05acbcd0ce5beb3606485004` / 2 | 29 | 30 | [JSON](evidence/U2_C4B_evidence/run-53080/stateful-five-turns/turn-02-reconciliation.json) |
| 4 | Drain 436 RAW | `0xf8895771b2630b94033fd6680e8fd290a38adc16caf912c7f1908361c7bd226f` / 5 | 32 | 33 | [JSON](evidence/U2_C4B_evidence/run-53080/stateful-five-turns/turn-04-reconciliation.json) |

## Verified C4b-1 coverage retained in the suite

| Test | Verified result | Evidence |
|---|---|---|
| `live_engine_swaps_shocks_and_economic_rejections` | Exact-input RAW and PART buys and sells, min and max input, padded target and slippage boundary, and retained fees on rejected actions. The economic-rejection Turn added no transaction. | [Buy](evidence/U2_C4B_evidence/run-46968/engine/minimum-max-and-padded-buy-op-1.json), [Rejection](evidence/U2_C4B_evidence/run-46968/engine/economic-rejections-without-tx.json) |
| `live_later_first_turn_zero_realized_consecutive_shocks_and_duplicate_revert` | A verified pre-start replay and a later first Turn, zero-realized shocks taking ordinals, duplicate shock rejection, and reserve-bound rejection without a swap. | [Zero realized](evidence/U2_C4B_evidence/run-46968/later-first-turn/zero-injection-and-reserve-bound-op-1.json), [Duplicate](evidence/U2_C4B_evidence/run-46968/later-first-turn/duplicate-shock-reverted.json) |
| `live_refuses_missing_early_and_late_out_of_order_shocks_and_unjournaled_ordinals` and `live_pre_state_drift_fences_before_orchestrator_signs` | A missing shock fails the schedule gate. A future shock discovered on resume fails the ordinal check. The live late/out-of-order orchestrator refusal is ChainViewInconsistent (mined calldata or signer differs from the authorized operation). Reserve drift fences before signing. | [Shock order](evidence/U2_C4B_evidence/run-46968/shock-order/late-out-of-order-refused.json), [Pre-state drift](evidence/U2_C4B_evidence/run-46968/reserve-drift/wrong-pre-state-refused.json) |
| `live_expired_transaction_is_infrastructure_and_retries_the_same_ordinal` and `live_pending_transaction_is_outcome_unknown_and_keeps_the_ledger_uncommitted` | A mined expiry is an infrastructure failure and a retry preserves the ordinal. A pending transaction preserves the unresolved outcome and leaves the ledger uncommitted. | [Expiry](evidence/U2_C4B_evidence/run-46968/expiry/expired-infrastructure-failure.json), [Pending](evidence/U2_C4B_evidence/run-46968/pending-outcome/pending-outcome-unknown.json) |

**Scenario membership is not equal to completeness.** A Merkle proof authorizes an individual shock slot. The journal's completeness gates check that the required slots are filled and that unexpected slots are refused. **Ordinal is not equal to logical Turn order.** The custodian serializes accepted operations across swaps and shocks. The orchestrator enforces logical Turn order. The adversarial test produced live logs for a future Turn followed by an earlier Turn while the custodian still advanced its ordinal. A direct G3 check over those live logs reports OutOfOrder. The orchestrator refuses that sequence earlier, during receipt validation. In a separate run over the same live deployment, the orchestrator saw only the future shock and refused it at the pre-signing shock gate with ShockGateFailed (Unscheduled), without advancing the block or ordinal. [Live pre-signing refusal](evidence/U2_C4B_evidence/run-29700/shock-order/early-shock-refused-before-signing.json), [Reverse-order refusal](evidence/U2_C4B_evidence/run-46968/shock-order/late-out-of-order-refused.json)

## Test-double coverage

The existing `recovery::every_boundary_for_first_and_last_operation_recovers_to_the_native_result` and related tests exercise the in-memory TestChain. They supplement the state-machine checks. The real receipt and journal evidence is in the distinct fixtures above. [Test-double recovery source](../../../contracts/uniswap-v4/market-settlement/tests/recovery.rs)

The test-double cases `c4a::late_duplicate_and_out_of_order_history_stop_the_next_signature` and `shocks::g3_detects_omitted_duplicated_unscheduled_and_out_of_order_shocks` cover the logical Turn ordering gate. [Orchestrator test](../../../contracts/uniswap-v4/market-settlement/tests/c4a.rs), [G3 test](../../../contracts/uniswap-v4/market-settlement/tests/shocks.rs)

Reviewer INFO I1 identifies Engine-versus-Engine comparisons as non-independent evidence. The independent comparisons are between chain data and the Engine, including reserves, market GC backing, ERC-20 balances, ERC-6909 claims, and ordinal changes. [Reviewer report](evidence/U2_CP5_REVIEWER_REPORT.md), [Turn 2 reconciliation](evidence/U2_C4B_evidence/run-53080/stateful-five-turns/turn-02-reconciliation.json)

## Untested

- Anvil process restart and durable chain reload. Tests preserve the original running Anvil and deployed contracts.
- Machine failure, power loss and filesystem durability across them.
- Public-chain reorgs and finality.
- Live Agent observation delivery, input collection and Agent process restart.

## Out of scope

A complete native P20 Match, calibration, ranked authorization, and public-chain execution are outside this report.

## Verification commands and integrity

| Command | Exit code | Recorded result |
|---|---:|---|
| `cargo test --offline --locked -- --nocapture --test-threads=1` in `contracts/uniswap-v4/market-settlement` | 0 | 219 passed, including 14 real-Anvil tests. [Cargo log](evidence/U2_C4B_evidence/run-53080/cargo-market-settlement.log) |
| `cargo test --offline --locked` in `contracts/uniswap-v4/identity-rs` | 0 | 23 library tests and one vector-regeneration test passed. [Cargo log](evidence/U2_C4B_evidence/run-53080/cargo-identity-rs.log) |
| `anvil --host 127.0.0.1 --port 8545 --chain-id 31337 --silent` | Harness-managed | Recovery cases used the original node until that test ended. The harness stopped its Anvil children. [Mined single-swap recovery](evidence/U2_C4B_evidence/run-53080/recovery-mined-single/single-swap-recovery.json) |

The harness ran the same Forge command with case-specific input and output paths. This is the invocation for the single-swap recovery deployment.

```text
forge script script/DeployU2Attempt.s.sol:DeployU2Attempt --sig "run(string,string)" script/c4b-53080-mined-single.input.json script/c4b-53080-mined-single.output.json --rpc-url http://127.0.0.1:8545 --broadcast --unlocked --sender 0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266 --slow --offline --use C:/Users/avane/AppData/Roaming/svm/0.8.26/solc-0.8.26
```

The final run captured 21 successful Forge deployments at exit 0 and six deliberate refusals at exit 1. The per-case logs are preserved with the evidence. [Single-swap Forge log](evidence/U2_C4B_evidence/run-53080/recovery-mined-single/mined-single-forge.log), [Run evidence](evidence/U2_C4B_evidence/run-53080)

The Engine and original-vector guard tests passed. The protected hash check matched all 14 recorded prefixes, including the four protected contracts, original vector files, `journal.rs` at `b0ce60b1`, and the market-settlement lockfile at `f6ff982f`. The Git subprocess in the guard test emitted a permission warning for its global ignore file and both guard tests exited successfully. [Protected hashes](evidence/U2_C4B_evidence/run-53080/protected-hashes.json), [Guard results](evidence/U2_C4B_evidence/run-53080/cargo-market-settlement.log)
