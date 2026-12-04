# U1 dependency lock

The five top-level pins resolved during `scripts/install-deps.ps1`. Package versions are the metadata at each resolved revision. The installer and remappings follow the repo dependency report. [Installer](scripts/install-deps.ps1#L3) · [Remappings](remappings.txt#L1) · [Dependency report](../../docs/integrations/uniswap/UNISWAP_V4_DEPENDENCY_REPORT.md#L101)

| Library | Revision | Package version |
| --- | --- | --- |
| Uniswap v4-core | `d153b048868a60c2403a3ef5b2301bb247884d46` | [1.0.2](https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/package.json#L3) |
| Uniswap v4-periphery | `7ebd04b161745b75ed0c24ba2df3bc7c25f65606` | [1.0.3](https://github.com/Uniswap/v4-periphery/blob/7ebd04b161745b75ed0c24ba2df3bc7c25f65606/package.json#L3) |
| OpenZeppelin Uniswap Hooks ([release v1.1.1](https://github.com/OpenZeppelin/uniswap-hooks/releases/tag/v1.1.1)) | `bd5287c4a9f5c22c2393f7587a9b357662916115` | [1.2.1](https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/package.json#L3) |
| OpenZeppelin Contracts | `fcbae5394ae8ad52d8e580a3477db99814b9d565` | [5.5.0](https://github.com/OpenZeppelin/openzeppelin-contracts/blob/fcbae5394ae8ad52d8e580a3477db99814b9d565/package.json#L4) |
| Solmate | `4b47a19038b798b4a33d9749d25e570443520647` | [6.2.0](https://github.com/transmissions11/solmate/blob/4b47a19038b798b4a33d9749d25e570443520647/package.json#L4) |
| Forge Std (v4-core test gitlink) | `1de6eecf821de7fe2c908cc48d3ab3dced20717f` | [1.9.3](https://github.com/foundry-rs/forge-std/blob/1de6eecf821de7fe2c908cc48d3ab3dced20717f/package.json#L3) |

The local toolchain uses Forge 1.10.0, Solidity 0.8.26, Cancun, via-IR compilation, and 200 optimizer runs. [Forge build revision](https://github.com/foundry-rs/foundry/tree/083e22994195d6a7e3ad3104d0b57f478c9b9062) · [Foundry profile](foundry.toml#L1)

The hook uses `BaseHook` directly because it manages two pool keys per instance and seeds each pool once. `BaseCustomCurve` inherits single-pool initialization from `BaseCustomAccounting`. [Hook reserve storage and seeding](src/AgentCapitalMarketHook.sol#L48) · [BaseCustomAccounting initialization](https://github.com/OpenZeppelin/uniswap-hooks/blob/bd5287c4a9f5c22c2393f7587a9b357662916115/src/base/BaseCustomAccounting.sol#L314-L325)

The hook now imports OpenZeppelin Contracts `MerkleProof` (the same pinned 5.5.0 revision) to verify the shock schedule. The standalone `identity-rs` crate pins `sha3` 0.11 (no default features), and for tests `hex` 0.4 and `serde_json` 1, through its own `Cargo.lock` copied from the workspace lockfile. It builds offline from the local cargo cache. [Identity crate](identity-rs/Cargo.toml#L1)
