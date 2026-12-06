# Utopia ENSv2 qualification

Checked on December 6, 2026 through the PublicNode Ethereum and Sepolia RPC endpoints. ENS documents the readiness fixture in its Mainnet resolver section. The Sepolia sample was independently located in an ENSv2 ETH Registrar registration event and resolved at the block below. [ENS readiness guide](https://docs.ens.domains/web/ensv2-readiness/) · [Official deployments](https://docs.ens.domains/learn/deployments/)

| Check | Evidence |
| --- | --- |
| Mainnet readiness fixture | Chain `1`, block `26569557`, hash `0x63e82437c142238dde19d73f1723ab4105e11a347a51c77ef3492d42d6f4a2cc`. `ur.integration-tests.eth` → `0x2222222222222222222222222222222222222222`. Configured resolver `0x2Bb00420fc75aDf5A68F3d657348e01bA2fc708e`. Description `✅️ Universal Resolver`. URL absent. |
| Sepolia configured identity | Chain `11155111`, block `12280848`, hash `0x8d6e5fc3b495b21a6ac98697529d27ba20d866c45e0cbfe99e5295b4f6db2499`. `botbuffet.eth` → `0x999A8DBc672A0DA86471e67b9A22eA2B1c91e101`. Configured resolver `0x7fE2eb5357713DC074d9fDae3ccD5539dD0829C6`. URL `https://prompt20.com/tools/botbuffet`. Description absent. |
| Universal Resolver | Both lookups used the documented proxy `0xeEeEEEeE14D718C2B47D9923Deab1335E144EeEe` through viem. |
| Proposed Utopia parent | Sepolia block `12280864`, hash `0xdce3514e7a3687991071e0336bbd99962c6375b2d013c4b40dff7c9d099e8e71`. ETH Registry `0xd4ebcbbdf463c9c45784603db0ddd499bc44a8b4` returned `AVAILABLE`, zero owner, expiry `0`, zero resolver and zero subregistry. ETH Registrar `0xf633e7fc17e2bbe0d0965d18ec1821dcb754a3d3` returned `isAvailable=true`. The one-year quote was `8000021` base units of MockUSDC and zero premium. Recheck before approval. |

- `SEPOLIA_RPC_LOOKUP_PASSED`
- `ENS_NEGATIVE_RESOLUTION_PASSED` for the historical `agentcapital.eth` lookup
- `ENS_POSITIVE_RESOLUTION_PASSED` for the Mainnet fixture and independent Sepolia name
- `UTOPIA_IDENTITY_PROVISIONING_PENDING`
- `UTOPIA_LIVE_ADMISSION_PENDING`
- `COMBINED_INTEGRATION_PENDING`

The earlier environment's browser qualification stays recorded as `NOT_RUN`. This sprint ran the Chrome smoke scenario against the production static bundle with local ENS and Account fixtures. The frontend suite passed 26 tests. Type checking, production compilation and static packaging passed.

The SQLite and signature tests exercise controlled RPC/Account adapters. Live qualification still requires an owner-approved Utopia parent, one configured Agent name, Person B's actual BasicAccount ABI and address, and a session and scheduler adapter from Person A. The agreed team documents are available. The qualifying U3/U4 artifacts and ParticleCS permission readback are still needed for a combined run. See [provisioning](ENSV2_PROVISIONING.md), [admission](ADMISSION_SERVICE_INTERFACE.md), and [spectator evidence](FRONTEND_EVIDENCE_READINESS.md).
