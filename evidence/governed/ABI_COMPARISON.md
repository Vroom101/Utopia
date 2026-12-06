# Person B canonical adapter ABI comparison

Compared the import at `914eeb4` (Person B `8058cf5`) with the current Worker K integration files. The overlapping canonical wire ABI agrees. Status remains `ABI_PENDING` because the governed evidence verifier pins one signer and epoch for the entire capture. [Exported ABI](../particlecs/canonical-local/canonical-adapter-abi.json) · [Adapter](../../contracts/particlecs/u2/src/GovernedU2MarketAdapter.sol) · [Solidity hashing library](../../contracts/particlecs/u2/src/EngineSwapAuthorization.sol)

## Rust reproduction

The byte-for-byte fixture copy has SHA-256 `e7cb0aa89cff1c2663641c2485277a16fbf420e63327e036528e7c7ef17860d8`. The settlement tests use `SwapRequest` for R1 and the canonical ABI encoding. The verifier tests reuse its private hashing and recovery modules through test-local path imports and call the public authorization policy entry point. The test constructs the R1 type preimage using the verifier's nested swap type. The settlement tests exercise the production R1 digest. These checks required no production exports. [Fixture](../../crates/verifier/tests/fixtures/governed/pb-canonical/canonical-authorization-vectors.json) · [Settlement tests](../../contracts/uniswap-v4/market-settlement/tests/governed_pb_vectors.rs) · [Verifier tests](../../crates/verifier/tests/governed_pb_vectors.rs)

| Category | Passed |
| --- | ---: |
| Type preimages and typehashes | 6/6 |
| Base vectors with nested hashes, domain, authorization and R1 digest, exact selector and calldata, and recovered signer | 4/4 |
| Unsigned renewal vectors with all hashes recomputed and R1 retained | 4/4 |
| Negative cases | 31/31 (24 field mutations, 2 domain changes, 3 bad signatures, 1 epoch-policy case, 1 R1 invariance case) |
| Signer history from retained local evidence | 2/2 lifecycle records, 3/3 validly signed epoch refusals, 1/1 signed renewal |
| Earlier ABI2 digest and signature corpus | 42/42 in each Rust crate |

The signed future, stale, and revoked probes recover their expected signers before the verifier applies epoch policy. The renewed settlement has the same recomputed R1 digest as the stale authorization and a different EIP-712 digest. These checks use retained evidence and local Rust execution. [Signer history and renewal](../particlecs/canonical-local/governance-evidence.json)

## Wire comparison

An offline targeted Foundry build in `contracts/particlecs` used `FOUNDRY_PROFILE=default` with an explicit adapter source path, Solc 0.8.26, `--via-ir`, and remappings to the checkout's U2/Uniswap/OpenZeppelin sources. The build exited 0. The compiled ABI equals the export in order and structure, including input and output names, tuple components, indexed flags and mutability. All 39 items matched (24 functions, 9 errors, 5 events, 1 constructor). Independent Keccak matched all 24 compiled method identifiers and all five exported adapter event topics.

For each swap the signature arguments are `(bytes32,bytes32,uint64,CustodianOp,bytes)`, where `CustodianOp` expands to `(((address,address,uint24,int24,address),uint32,uint8,uint32,bytes32,bytes32,bool,int256,uint256),uint256,uint256,uint256,uint256,uint64,uint64)`. The four computed selectors agree with the export, `integration/abi2`, the settlement table, and the verifier. ABI2 also matches all five shared EIP-712 preimages and typehashes and the domain name/version. Its fixture covers the swap interface and stops at the five authorization/domain types. [Settlement selector table](../../contracts/uniswap-v4/market-settlement/src/governed.rs) · [Verifier selectors](../../crates/verifier/src/market/governed_eip712.rs)

| Swap | Selector | Other function | Selector |
| --- | --- | --- | --- |
| `buyRaw` | `0x749d5dce` | `rotateSigner(address)` | `0x1d06f695` |
| `sellRaw` | `0x7fd54083` | `revokeEpoch(uint64)` | `0xfe3113aa` |
| `buyPart` | `0x79afa135` | `currentEpoch()` | `0x76671808` |
| `sellPart` | `0x80348b79` | `activeSigner()` | `0x93ececc0` |
| | | `epochSigner(uint64)` | `0xea5d9f02` |
| | | `epochRevoked(uint64)` | `0xa1848309` |
| | | `epochActivatedBlock(uint64)` | `0xa72c1924` |
| | | `epochRevokedBlock(uint64)` | `0x6c7459e2` |
| | | `governanceAuthority()` | `0xc81dbbe8` |
| | | `owner()` | `0x8da5cb5b` |
| | | `authority()` | `0xbf7e214f` |
| | | `anchorBinding((bytes32,uint32,bytes32,bytes32,bytes32,uint256,bytes32,uint32,address,address,address,address,address,address,address,address,address,address,address,bytes32,bytes32,bytes32,uint256,uint256,uint256,uint256,uint256))` | `0x05d776aa` |
| | | `anchoredBinding(bytes32)` | `0x96f388ed` |
| | | `associate(bytes32,bytes32,uint8,address,address)` | `0xd4c80d9d` |
| | | `association(bytes32,address)` | `0xe1966b93` |
| | | `accountForSeat(bytes32,uint8)` | `0xccaaea85` |
| | | `settledKey(bytes32,bytes32)` | `0x313a8bc8` |
| | | `domainSeparator()` | `0xf698da25` |
| | | `engineAuthorizationDigest(bytes32,bytes32,uint64,CustodianOp,address)` | `0x8d3926af` |
| | | `deriveOperationIdentity(bytes32,(address,address,uint24,int24,address),uint32,uint8,uint32,bool,int256,uint256)` | `0x8f7a9b76` |

The compiled constructor takes `(address owner_, address authority_, address governanceAuthority_, address initialSigner)` in that order. Worker K's canonical configuration uses the same order. The broker's configured signer readbacks match `currentEpoch() → uint64`, `activeSigner() → address`, and `epochRevoked(uint64) → bool`. Its association readbacks also match the export. [Canonical configuration](../../contracts/uniswap-v4/script/u4/u4-match.governed.json) · [Broker](../../contracts/uniswap-v4/market-settlement/src/chain/anvil/governed.rs)

| Event signature | Topic 0 |
| --- | --- |
| `BindingAnchored(bytes32,bytes32)` | `0x92c67502e9be658446f70020e5ebcef399db53b9b7826911f9bc435d397544d3` |
| `EpochRevoked(uint64,uint256)` | `0xc22a1331621fd6fc1ed5795ecd1c94bdc8921bdd04edf018ded943e2f97857e6` |
| `GovernedOperation(bytes32,address,address,uint8,bytes32,bytes32,bytes32,uint64,uint256,uint256,uint8,uint64,bytes32)` | `0xa156887949452442de9ce2931d0a48fe339777ab08fd7c028c41dd60f7f5ba99` |
| `SeatAssociated(bytes32,uint8,address,address)` | `0x776fa77db32457b1f187956c8744a4aa6949d42659cd4411a7ee1ad1d709a811` |
| `SignerRotated(uint64,address,address,uint256)` | `0x1b78a439c613e26407b87d2f32143522974a38d567bf27e2bd2cc2fcbaea57fb` |
| `TransactionEvent(uint256,bytes4,uint8,address,address,bytes32,bytes32)` | `0x9c24f54c84c9dc02f5a31e02e7efab3638e2c2364bed59035fee5a11e8a7f88b` |
| `TxExecutionResult(uint256,bytes)` | `0xb84116352d80c5b66430049c0300838632f24d3dc69d1a09beddb869cc64cbca` |

The two Account topics match both Rust decoders. Compared with the historical `GovernedOperation` topic `0xf8bee324a9ff71d70370a34a0f7533b059e7a5e688d5e64216a1674a2c002ba9`, the canonical event retains indexed `attemptId`, `account`, and `operator` and extends event data from 8 to 10 words with trailing `uint64 signerEpoch` and `bytes32 authorizationDigest`. Both Rust consumers started the audit with the historical topic alone. Worker K's current canonical paths now match the new topic and validate both trailing words. [Settlement receipt decoder](../../contracts/uniswap-v4/market-settlement/src/chain/anvil/governed.rs) · [Verifier capture decoder](../../crates/verifier/src/market/governed_capture.rs)

The verifier's capture uses one anchored signer and active epoch for all settlements and accepts only older epochs in the anchor's `revokedEpochs`. The Solidity adapter permits rotations within the same attempt and accepts `revokeEpoch(currentEpoch)`. The Rust evidence path therefore cannot certify one capture with successful authorizations spanning a rotation, or express a revoked active epoch in that anchor. The capture verifier has no matcher for `SignerRotated` or `EpochRevoked`. The single-authorization policy checker handles each epoch case with a corresponding expectation. The adapter's `InvalidSignerEpoch()` is `0xedc997e1` for future, stale and revoked cases. The checker returns `AUTH_WRONG_EPOCH`, `AUTH_STALE_EPOCH` and `AUTH_REVOKED_EPOCH` respectively. ABI2 defines no lifecycle function or event expectations. [Verifier anchor and authorization checks](../../crates/verifier/src/market/governed.rs) · [Adapter lifecycle](../../contracts/particlecs/u2/src/GovernedU2MarketAdapter.sol)
