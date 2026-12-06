# Gas budget

Run `python -B tools/deployment/deploy.py gas deployment/gas-sepolia-full-match.json`. Change the decimal `priceGwei`, counts, gas inputs and contingency in a local copy. Gas inputs describe mined transaction gas. `null` leaves a cost explicitly unknown. Agent count is reported. Scale costs by actual transactions and accounts, and remeasure setup/admission when roster size changes.

| Cost | Basis |
| --- | --- |
| Contract creation | 15,544,451 gas measured in smoke deployment receipts (all calls except setup/seal). The public scenario assumes use of the official PoolManager and subtracts the local 3,787,277 gas PoolManager CREATE. Custom deployment compatibility is pending. |
| Market setup and controller seal | 3,708,495 gas measured in smoke receipts. This includes both pools and six-Seat setup. The smaller scenario conservatively retains this amount. |
| Admission and completion | 1,599,237 and 53,617 gas in smoke receipts. Public inputs use U2 V2 representative high function gas plus a 21,000 base, before additional calldata or network effects. |
| Swap and supply shock | 252,433 and 153,545 gas as observed maxima in the smoke receipts. Public scenarios use U2 V2 high function gas plus a 21,000 base, 324,193 and 206,322. Validate gas estimation on the actual public deployment and account path. |
| ParticleCS BasicAccount provisioning | Official catalog reports 76,742,295 observed gas on Sepolia and a 100,000,000 send limit there. One observed mint is a planning input. Confirm the actual SDK overlay, provider and budget per provisioned Account. [Bloxchain official catalog](https://github.com/PracticalParticle/Bloxchain-Protocol/blob/main/official-deployed-addresses.json) |
| ParticleCS governance configuration and governed market overhead | Unknown. Collect Person B's setup, allow/reject, treasury and governed settlement receipts and count each transaction once. |
| ENS identity provisioning | Unknown. Measure parent registration if needed, subname creation and record writes separately. |

Local receipt source is `Utopia_U3_U4/crates/verifier/tests/fixtures/market/smoke1/contract-match-v1/runtime/gas.json`. The actual smoke spent 31,863,161 gas for deployment, admission, 41 swaps, four shocks and completion. Its START ordering makes it a `NON_QUALIFYING_EXHIBITION`. U2 function-side gas is from [contracts/uniswap-v4/GAS.md](../../contracts/uniswap-v4/GAS.md).

| Scenario | Counts | Known gas | Test ETH at hypothetical 1 gwei and 25% contingency |
| --- | --- | ---: | ---: |
| A. Complete local exhibition | 6 Agents / 60 Turns, planning input 41 swaps + 4 shocks | 31,869,733 | 0.039837167 equivalent |
| B. Small genuine public sponsor demo | 2 Agents, 2 swaps + 1 shock, 1 governed Account, 2 identities | 94,765,102 | 0.118456378 plus unknowns |
| C. Complete public Match | 6 Agents / 60 Turns, 41 swaps + 4 shocks, 6 governed Accounts, 6 identities | 491,739,070 | 0.614673838 plus unknowns |

The 1 gwei figure is a scenario input. Replace it with the measured network fee policy and budget per sending identity. Flows that serialize 45 settlement receipts take roughly 27 minutes at an illustrative 12 seconds per block and three blocks per floor, before deployment, Agent turns, retries or governance. The short public demo leaves time for real confirmations and uses fewer Accounts. The 60-Turn local exhibition remains required. Start the delayed treasury lifecycle early enough to demonstrate the actual review window.

