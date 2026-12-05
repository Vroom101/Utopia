# Checkpoint 5 mutation disposition

The independent reviewer executed 23 mutations. Ten were killed and thirteen survived. The original verdicts below are retained. The three mutations listed as NOT_RUN were outside those 23. [Reviewer report](U2_CP5_REVIEWER_REPORT.md), [Original mutation results](U2_CP5_OWNER_EVIDENCE/reviewer-mutation-results.txt), [Reviewer log index with hashes and result excerpts](U2_CP5_OWNER_EVIDENCE/reviewer-log-index.json)

Source references in the survivor tables are relative to `contracts/uniswap-v4/market-settlement` unless the Solidity path is given. The targeted reruns used one mutation at a time in a scratch copy of the current code. The runner compares the original, mutated, restored, and repository SHA-256 values and counts an exact test assertion failure as a kill. [Runner](U2_CP5_OWNER_EVIDENCE/run_targeted_mutants.py), [Targeted results](U2_CP5_OWNER_EVIDENCE/targeted-mutants.json)

## Original kills

| Mutation | Guard removed or changed | Reviewer kill evidence |
|---|---|---|
| M05 | Strict G3 position and Turn ordering | `review_r2::g5_finish_refuses_two_shock_logs_at_the_same_position` |
| M25 | Refusal of a future shock before signing | `c4a::missing_or_early_shocks_stop_before_signing` |
| M16 | Refusal of a duplicate shock slot | `orchestrator::omitted_duplicated_and_delayed_shock_logs_fail_the_gates_and_quarantine` |
| M06 | Recovered shared ordinal comparison | `c4a::resume_fences_unjournaled_ordinal_even_if_book_reserves_are_unchanged` |
| M07 | Refusal of a consumed or pending slot before submission | `orchestrator::a_slot_already_consumed_before_submission_is_an_unjournaled_submission` |
| M17 | Receipt chain-view check | `chain::tests::a_chain_receipt_read_from_another_chain_view_is_quarantined` |
| M18 | Re-read confirmation equality before publication | `qualification::a_changed_receipt_on_the_same_chain_view_blocks_the_commit` |
| M22 | Recognition of the exact mined write-ahead transaction on recovery | Four live recovery failures, including `c4b2::live_recovery_mined_but_unrecorded_single_swap_keeps_original_ordinal` |
| M23 | Class C handling of broadcast RPC errors | Three `followup` failures, including `rpc_timeout_after_the_node_accepted_is_reconciled_by_lookup_without_a_duplicate` |
| M01c | Both live binding-digest comparisons | `live_authority_rejects_unauthorized_re_admission_and_port_refuses_altered_fenced_or_missing_binding` fails on the altered binding |

## Original survivors

| Mutation | Classification | Concrete disposition | Targeted rerun |
|---|---|---|---|
| M01 | Redundant defence | The unmutated `live_attempt` check compares the Authority's stored digest with the expected digest at `src/chain/anvil/mod.rs:178-190`. The verified admission log digest and stored digest originate from the same canonical Solidity admission call at `../src/DeploymentAuthority.sol:174-203`. M01c's live altered-binding failure demonstrates that removing both checks exposes the case. This relies on consistent Authority state and event reads. | Covered by the original M01, M01b and M01c runs |
| M01b | Redundant defence | Startup still recomputes the binding from the canonical event and compares the event, digest, and expected binding at `src/chain/anvil/mod.rs:136-159`. Solidity writes the digest at admission at `../src/DeploymentAuthority.sol:187-203` and updates only status, fence metadata and active ID when fencing or closing at lines 491-508. M01c shows the consequence of removing both checks. A later RPC-only inconsistency is a distinct threat from the canonical state transition. | Covered by the original M01, M01b and M01c runs |
| M02 | Redundant defence | `src/chain/anvil/mod.rs:178-190` still requires the active attempt mapping to equal the expected attempt. Solidity sets that mapping when admitting an active attempt at `../src/DeploymentAuthority.sol:187-203` and clears it on fencing and completion at lines 491-508. The fenced-deployment test in the M02 run passed through that guard. | Covered by original M02 live evidence |
| M04 | Missing test coverage | Prior shock journal position is intact, and the current shock receipt and log agree with each other. The current position ties the prior position. The next swap must stop before signing at `src/orchestrator.rs:1179`. | KILLED, exit 101. [Targeted assertion](U2_CP5_OWNER_EVIDENCE/M04-targeted.log) |
| M08 | Missing test coverage | The read-only relay changes the mined attempt word while preserving deadline, signer, receipt, logs and live chain state. `src/chain/anvil/receipt.rs:60-65` must refuse the response. | KILLED, exit 101. [Targeted assertion](U2_CP5_OWNER_EVIDENCE/M08-targeted.log) |
| M10 | Missing test coverage | Anvil's live receipt and operation ordinal are retained. The relay reports a conflicting post-block custodian ordinal at `src/chain/anvil/receipt.rs:119-124`. | KILLED, exit 101. [Targeted assertion](U2_CP5_OWNER_EVIDENCE/M10-targeted.log) |
| M27 | Missing test coverage | The relay adds a second transaction hash to the canonical-block response while keeping its block hash unchanged. `src/chain/anvil/receipt.rs:50-55` must refuse the response. The real transaction and original isolated block are retained as evidence. | KILLED, exit 101. [Targeted assertion](U2_CP5_OWNER_EVIDENCE/M27-targeted.log) |
| M11 | Missing test coverage | The relay changes the ERC-6909 claim read only. Receipt, ERC-20 balances, supply and book reserves stay intact. `src/chain/anvil/mod.rs:237-246` must refuse that mismatch. | KILLED, exit 101. [Targeted assertion](U2_CP5_OWNER_EVIDENCE/M11-targeted.log) |
| M20 | Missing test coverage | The fixture port reports an unexpected ordinal while all pre-reserve checks still pass. The test requires the operation-specific quarantine before preflight or signing at `src/orchestrator.rs:1192-1195`. | KILLED, exit 101. [Targeted assertion](U2_CP5_OWNER_EVIDENCE/M20-targeted.log) |
| M12 | Missing test coverage | The RAW swap receipt remains valid while the final PART reserve read drifts. `src/orchestrator.rs:1461-1474` must refuse to create a checkpoint. | KILLED, exit 101. [Targeted assertion](U2_CP5_OWNER_EVIDENCE/M12-targeted.log) |
| M13 | Missing test coverage | An explicit fixture port matches the Engine's initial pools while the authorized binding declares different genesis reserves. `src/orchestrator.rs:714-720` must refuse before signing. The production EngineStart validation remains independently in place. | KILLED, exit 101. [Targeted assertion](U2_CP5_OWNER_EVIDENCE/M13-targeted.log) |
| M19 | Missing test coverage | An alternate checkpoint filename for the same Turn exists before publication. `src/orchestrator.rs:1548-1556` must preserve the existing file and refuse to publish a second one. | KILLED, exit 101. [Targeted assertion](U2_CP5_OWNER_EVIDENCE/M19-targeted.log) |
| M15 | Missing test coverage | A plan contains a valid scheduled shock after a valid swap. `src/core.rs:495-501` must reject this order in derivation. | KILLED, exit 101. [Targeted assertion](U2_CP5_OWNER_EVIDENCE/M15-targeted.log) |

## Mutations the original review did not run

| Mutation | Original | New test and disposition |
|---|---|---|
| M09 | NOT_RUN | KILLED, exit 101. [Targeted assertion](U2_CP5_OWNER_EVIDENCE/M09-targeted.log). The relay changes only the mined deadline word to one before the mined block, with the rest of the reconstructed calldata intact. |
| M14 | NOT_RUN | KILLED, exit 101. [Targeted assertion](U2_CP5_OWNER_EVIDENCE/M14-targeted.log). The test supplies a verified EngineStart followed by a first request with altered Seat cash and unchanged reserves and supply. |
| M21 | NOT_RUN | KILLED, exit 101. [Targeted assertion](U2_CP5_OWNER_EVIDENCE/M21-targeted.log). The live port tracks a signed but never broadcast transaction. The nonce is still current and the lookup must remain unresolved. |

The live relay perturbs a single read at a time and never broadcasts. Its negative-response coverage and the targeted tests exercise individual guards. The original 23-mutant full-suite review and the targeted scratch reruns have different scopes. [Targeted clean fixtures](U2_CP5_OWNER_EVIDENCE/mutation-fast-baseline.log), [Targeted clean live baseline](U2_CP5_OWNER_EVIDENCE/mutation-rpc-baseline.log)

The final scratch run killed all 13 targeted mutations. This includes ten of the original survivors and the three originally NOT_RUN cases. M01, M01b, and M02 retain their original survivor results and the redundant-defence dispositions above. Each targeted mutation exited 101 on its expected test assertion and the runner exited 0. Every mutated source was restored byte-for-byte and matched the repository SHA-256. Earlier scratch attempts stopped during compilation because the copy omitted the repository's linker configuration and then the schema inputs. Both attempts verified restoration and their logs are retained. [Final scratch command and exits](U2_CP5_OWNER_EVIDENCE/mutation-rerun.log), [Linker attempt](U2_CP5_OWNER_EVIDENCE/first-scratch-M04-targeted.log), [Schema-input attempt](U2_CP5_OWNER_EVIDENCE/second-scratch-M04-targeted.log)
