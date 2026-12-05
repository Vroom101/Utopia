# Operation identity

Every operation has two identities. The logical key names a slot and is consumed once on success. The payload commitment binds the economic request that filled the slot and is emitted as a receipt. Changing any economic field changes the payload commitment and never the logical key, so a modified request can never execute a slot twice. Match-level identities (logical Match, attempt, scenario, ruleset, deployment) are kept distinct and feed `matchDomain` and `scenarioId`. [Hash implementation](src/OperationIdentity.sol#L1) · [Match derivation helper](test/MatchIdentity.sol#L1)

The machine-readable file `identity-rs/vectors.json` holds every typehash string and every vector below. The Foundry test `test/OperationIdentityVectors.t.sol` and the standalone Rust crate `identity-rs` assert against that one file. Every value was computed with `cast abi-encode` and `cast keccak`, independently of both implementations.

## Encoding rules

All hashes are Ethereum Keccak-256 over standard Solidity `abi.encode` of the typehash followed by the listed fields. Each field occupies one 32-byte word, so there is no packing. The widths below are the declared Solidity types, and values are left-padded with zeroes (unsigned integers, booleans, addresses; `bytes32` as is). `int256` uses two's complement. A typehash is the Keccak-256 of the exact UTF-8 type string with no trailing newline. Every layout starts with its own typehash, which separates domains. `opType` is `1` for a swap and `2` for a shock. `PoolId` is `Keccak-256(abi.encode(PoolKey))` from the pinned v4-core library. [Pinned PoolId library](https://github.com/Uniswap/v4-core/blob/d153b048868a60c2403a3ef5b2301bb247884d46/src/types/PoolId.sol#L9-L17)

**Versioning.** The version tag `V1` is part of every typehash string. The V1 preimages are frozen. A change of any field, width, order, or meaning needs a new typehash string (`V2`), is a new domain, and never reinterprets V1 values. A verifier must reject a commitment whose typehash it does not know.

Every logical key and shock leaf is bound to `chainId` (the EVM chain id). Every key except the shock leaf is bound to `hook`, the address of the hook instance. Every layout is bound to `matchDomain` and `scenarioId`, both immutable hook constructor arguments.

## Five distinct identities

| Identity | Meaning | Where it lives |
| --- | --- | --- |
| Logical Match (`logicalMatchId`) | One scheduled Match in a season: season, stage, index. Never changes across retries. | Off-chain manifest. |
| Execution attempt (`attemptId`) | One authorized execution of a logical Match. `attempt` starts at 0. | Off-chain manifest, inside `matchDomain`. |
| Scenario (`scenarioId`) | Typed hash of the scenario seed commitment. | Hook immutable and every commitment. |
| Ruleset (`rulesetSha256`) | SHA-256 digest of the ruleset, taken as 32 bytes. | Inside `matchDomain`. |
| Deployment domain | `chainId` and the hook address. | Inside every commitment. `chainId` is also inside `matchDomain`. |

## Match identity derivation (V1)

```text
AgentCapitalLogicalMatchV1(bytes32 seasonId,uint8 stage,uint32 matchIndex)
AgentCapitalAttemptV1(bytes32 logicalMatchId,uint32 attempt)
AgentCapitalScenarioV1(bytes32 scenarioSeedCommitment)
AgentCapitalMatchDomainV1(uint256 chainId,bytes32 attemptId,bytes32 scenarioId,bytes32 rulesetSha256)
```

`LOGICAL_MATCH_TYPEHASH_V1 = 0x9b5a02bbd0926a47c959c18a646caf3e9a627cca6d3dcdf009f2a46355f86145`  
`ATTEMPT_TYPEHASH_V1 = 0x196a5d40eb9f727d9121270d572c213f6d5e3f1ec2d3789688791a749bdb34dc`  
`SCENARIO_TYPEHASH_V1 = 0x22b2b44ecbc94f22662d05d0f0b255050f9ca4d484ddc0645d2bb47e7ff7f544`  
`MATCH_DOMAIN_TYPEHASH_V1 = 0x29f691c84f3f21512a01fda7b2b83c6f1129e017dbc5613eda4a13540c7301a8`

```text
logicalMatchId = keccak256(abi.encode(LOGICAL_MATCH_TYPEHASH_V1, seasonId /*bytes32*/, stage /*uint8*/, matchIndex /*uint32*/))
attemptId      = keccak256(abi.encode(ATTEMPT_TYPEHASH_V1, logicalMatchId /*bytes32*/, attempt /*uint32*/))
scenarioId     = keccak256(abi.encode(SCENARIO_TYPEHASH_V1, scenarioSeedCommitment /*bytes32*/))
matchDomain    = keccak256(abi.encode(MATCH_DOMAIN_TYPEHASH_V1, chainId /*uint256*/, attemptId, scenarioId, rulesetSha256 /*bytes32*/))
```

`matchDomain` is passed to the hook as an opaque immutable. The hook does not recompute it and stores nothing extra for it. Because it contains `attemptId`, a rerun of the same logical Match with a higher `attempt` gets a different domain. Season ids are `0x77..77` and `0x99..99`, and the ruleset digests are `0x88..88` and similar constants. Hash inputs in the tables are truncated; the JSON file has the full values.

### logicalMatchId

| # | seasonId | stage | matchIndex | Keccak-256 |
| ---: | --- | --- | --- | --- |
| 1 | `0x77..77` | 1 | 0 | `0x7dfe755297bf091d184e108d8da97ceb481e20a7339ddddaaca5503ec0c862bf` |
| 2 | `0x77..77` | 1 | 1 | `0xe55e1697d10d205b2c0735c3dd57728371a5bb20864cc248b62363e3792e7537` |
| 3 | `0x77..77` | 2 | 0 | `0xab431069e332ed394cc23890b5ee47e4f98bb75f14092497ef6f5fe2fa6cf6c3` |
| 4 | `0x99..99` | 1 | 0 | `0xfa45512670e58b3a4b55eceabf54ac7eec61d0217fa6e9288180fdd00b89664c` |
| 5 | `0x77..77` | 0 | 0 | `0xee9bd7c40de6cde4fdf49b62c0d29b675434205314cb9586c4b0b24a3a3ef479` |
| 6 | `0x77..77` | 255 | 4294967295 | `0x91ab165fe2d5b486ac09ecf966bb161210ed1f23651c1136499b60524e213d33` |
| 7 | `0x00..00` | 1 | 0 | `0x536a0a42d5de6164f7e1e633e008089690b491e36a7bfcb6f5f4eda31b0b252f` |

### attemptId

| # | logicalMatchId | attempt | Keccak-256 |
| ---: | --- | --- | --- |
| 1 | `0x7dfe7552..` | 0 | `0x3e4829034840a47b3b86dc093f49fe8e1cfba20e0669bfc068b6681a776fded9` |
| 2 | `0x7dfe7552..` | 1 | `0xae0d9aa36524aabacc925b7129536e29ca788450b9f753ce693d758b7f5d6eb5` |
| 3 | `0x7dfe7552..` | 2 | `0xc0c12d09c8631f3585732268bf68a4aa3cfa4879bd5e4b220f6e68826a7d4824` |
| 4 | `0xe55e1697..` | 0 | `0xc491370b4ceb2c8f57929415d70237e5369dc0bb2a1bb7a9e61251d5cf1063f3` |
| 5 | `0xab431069..` | 0 | `0xb3a15114c6f7c3e5b07cd868f34f28d615a8d6163807043557621fa7b8b4f56a` |
| 6 | `0xfa455126..` | 0 | `0x664f35a835930f3af8c5170530f1195a6c7030f11e36b9085a27787b8050b70c` |
| 7 | `0x7dfe7552..` | 4294967295 | `0x8776e7fe7dc856c429ec6c8b42baa530f0cbe953b1aa86b65996cbcfc1095ac3` |

Rows 1 to 3 and 7 use the first logicalMatchId result with attempts 0, 1, 2 and 4294967295. Rows 4 to 6 use the second, third and fourth logicalMatchId results with attempt 0. Hash inputs are truncated here; the JSON file has the full values.

### scenarioId

| # | scenarioSeedCommitment | Keccak-256 |
| ---: | --- | --- |
| 1 | `0xaa..aa` | `0x2e56c8dfb1b520bb9dcaf24231a4ed40c83b19963d5d9343072cd80b85a2cff3` |
| 2 | `0xbb..bb` | `0xe94c11b295a0fb83f0abab79b6b529de9193c190c180c8e047cf7665de65d4f2` |
| 3 | `0x00..00` | `0x3633a0f7f458bfb7e1eb64516fe00d3fa96c7aeb803a022cb1ee413aa31918f3` |
| 4 | `0xff..ff` | `0x46019ba210eb1122b16ab1f7dff638040e4c8748eb66c83b786b523a6eb29553` |
| 5 | `0x01..01` | `0x167251748dc47a63d89b1f1ddd819cb1a667f002ade181e4cd16e58cf98d8219` |
| 6 | 0x6666666666666666666666666666666666666666000000000000000000000000 | `0xa7ef59d1d1d330aa94d48e74480d3db279ae6035bc8112d69ca28fb5af7e77bf` |
| 7 | `0x22..22` | `0xb6d8a05d1bff3748ba5adac5c11dbd22bc5236bf89183cbee42db6537b0cee62` |

### matchDomain

| # | chainId | attemptId | scenarioId | rulesetSha256 | Keccak-256 |
| ---: | --- | --- | --- | --- | --- |
| 1 | 1 | `0x3e482903..` | `0x2e56c8df..` | `0x88..88` | `0x87217579969c5d2946c247fbc8d4fc2da03db2a22ae2dd59f0f152f51dc49a0d` |
| 2 | 1 | `0xae0d9aa3..` | `0x2e56c8df..` | `0x88..88` | `0x8792684cc09f4e8d5401f6ddbc397f21f1791380f902d368a00d7ead016ff95b` |
| 3 | 1 | `0xc0c12d09..` | `0x2e56c8df..` | `0x88..88` | `0x85cae5d940dd0ce570a83da87946d91ebf42d1065f378af19d6e37bb25e437fa` |
| 4 | 1 | `0xc491370b..` | `0x2e56c8df..` | `0x88..88` | `0x0317090ac8e277b260b568dc01742aaa08059c1f3321fdf58a8647d50008b048` |
| 5 | 31337 | `0x3e482903..` | `0x2e56c8df..` | `0x88..88` | `0x51d890d8f28c49fe474172784a6f61eb7bcae75bd933550e1fe57d1daa7b5905` |
| 6 | 1 | `0x3e482903..` | `0xe94c11b2..` | `0x88..88` | `0xa417d9f3d42c3d2bb3c9868c05e468339603b25347338c7f425a3a7ca906345d` |
| 7 | 1 | `0x3e482903..` | `0x2e56c8df..` | `0x99..99` | `0xa442b34b6ac7a9cd970a15f6ccf18c5eb8b40cf58de1b3e3feb59824e2d3ba11` |
| 8 | 1 | `0x3e482903..` | `0x2e56c8df..` | 0x2e56c8dfb1b520bb9dcaf24231a4ed40c83b19963d5d9343072cd80b85a2cff3 | `0x406e141bb31b475ac2b3bd9031b12ec065125c10017558bf89481a5edbf262a8` |

### Recovery versus a new attempt

- **Recovery of an existing attempt** re-derives the same `matchDomain` from the same manifest fields. It meets the same consumed logical keys only if the coordinator keeps using the same hook instance; the contracts do not bind a domain to one hook address, and a same-domain redeployment starts with empty consumed keys (a future coordinator requirement, see `SECURITY_NOTES.md`). A restarted process must not mint a new domain. Tests rebuild the identities from the manifest fields alone and the hook rejects the already consumed key. The Rust test checks the same derivation.
- **A separately authorized new attempt** increments `attempt`, gets a distinct `matchDomain`, and necessarily uses a new hook instance with fresh consumed keys. Its slots are independent of the fenced attempt.
- **Domain rotation is not prevented by the contracts.** The hook's domain is immutable, but a deployer can always deploy another hook with another domain. Preventing that is a future coordinator duty. See [SECURITY_NOTES.md](SECURITY_NOTES.md).

### Provenance and publication

The verifier must derive `scenarioId` and `shockScheduleRoot` independently from the scenario seed and the ruleset, without reading them from the deployed hook, and must compare its values with the hook's immutables. The deployer must publish `matchDomain`, `scenarioId`, and `shockScheduleRoot` before play begins, so that any party can check the deployed hook against them. The contract cannot establish that a root faithfully encodes the seed schedule.

## Operation layouts

### LOGICAL_TYPEHASH (swap slot)

```text
AgentCapitalLogicalOperationV1(uint256 chainId,address hook,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,uint8 seat,uint32 intentIndex,uint8 opType)
```

`LOGICAL_TYPEHASH = 0xbfe71e575ea3e22738c1bfde551adfe65299d8ecf0fa97514895e42f6c366176`

Preimage: nine words, `LOGICAL_TYPEHASH, chainId, hook, matchDomain, scenarioId, turn, seat, intentIndex, opType` with `opType = 1`. It excludes pool, direction, amount, minimum output, payer, and recipient.

### PAYLOAD_TYPEHASH_SWAP

```text
AgentCapitalSwapPayloadV1(bytes32 logicalKey,bytes32 poolId,bool zeroForOne,int256 amountSpecified,uint256 minOut,address payer,address recipient)
```

`PAYLOAD_TYPEHASH_SWAP = 0x42e3511f97559c3df357b93029543c2c5c9af695f3c8fdaf3aec57899a9e86f3`

Preimage: eight words, `PAYLOAD_TYPEHASH_SWAP, logicalKey, poolId, zeroForOne, amountSpecified, minOut, payer, recipient`. `amountSpecified` is negative for exact input and positive for exact output. Payer and recipient are always the same frozen Seat registry account.

### LOGICAL_SHOCK_TYPEHASH (shock slot)

```text
AgentCapitalLogicalShockV1(uint256 chainId,address hook,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,bytes32 poolId,uint8 opType)
```

`LOGICAL_SHOCK_TYPEHASH = 0x591280b6f3c1c90141c78dda73d87a89ececf62725d7e98746bf5e17d67109a0`

Preimage: eight words, `LOGICAL_SHOCK_TYPEHASH, chainId, hook, matchDomain, scenarioId, turn, poolId, opType` with `opType = 2`. It excludes direction and magnitude.

### SHOCK_PAYLOAD_TYPEHASH

```text
AgentCapitalShockPayloadV1(bytes32 logicalShockKey,bool inject,uint256 magnitudePercent)
```

`SHOCK_PAYLOAD_TYPEHASH = 0x98f7ebda9bdbcc7a33cba4b4f483090f3fef1e4bf5f6f1dbf2a2fda27a575d23`

Preimage: four words, `SHOCK_PAYLOAD_TYPEHASH, logicalShockKey, inject, magnitudePercent`.

### SHOCK_LEAF_TYPEHASH (Merkle leaf)

```text
AgentCapitalShockLeafV1(uint256 chainId,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,address resource,bool inject,uint256 magnitudePercent)
```

`SHOCK_LEAF_TYPEHASH = 0xe9354815546aa32dacfa74b1010904cdcb24c034bb2c6cf6a288d25f5326a7e8`

Preimage: eight words, `SHOCK_LEAF_TYPEHASH, chainId, matchDomain, scenarioId, turn, resource, inject, magnitudePercent`, where `resource` is the RAW token address.

**This differs from the payload commitment on purpose.** A leaf that named the hook address or the pool id could not exist: the hook address is a CREATE2 output of the init code, which includes the schedule root as a constructor argument, and the pool id contains the hook address. The leaf therefore names the chain, match, scenario, turn, resource token, direction, and magnitude. The hook address and pool id are still bound by the logical shock key, which governs consumption and appears in the event. Two hook instances deployed with identical root, domain, and scenario accept the same proof and each consume their own keys.

## Wire format between router and hook

The router sends seven ABI words as swap hookData: `logicalKey, payloadCommitment, turn, seat, intentIndex, minOut, account`. The hook rejects any other length, recomputes both commitments from its own address, the EVM chain id, its immutable `matchDomain` and `scenarioId`, the `PoolKey` and `SwapParams` the manager actually forwarded, and the carried fields, and reverts with `InvalidOperationIdentity` on any mismatch. `account` must equal the registry account for `seat`. The executor supplies `logicalKey` and `payloadCommitment` in the typed router call so that a cross-language disagreement fails loudly. It does not supply a payer, recipient, domain, or scenario.

`applyRawShock(PoolKey key, uint32 turn, bool inject, uint256 magnitudePercent, bytes32[] proof)` takes no identifier. The hook derives the leaf and the logical key itself.

## Fixed vectors

Constants: `H = 0x1111111111111111111111111111111111111111` (hook), `D = 0x22..22` (matchDomain), `P = 0x33..33` (poolId), `A = 0x4444444444444444444444444444444444444444` (account, payer, recipient, resource), `S = 0x55..55` (scenarioId), `R = 0x6666666666666666666666666666666666666666` (other address). Where a row puts `0x55..55` or `0x22..22` in another position, the swap is deliberate. Logical-key and payload columns that hold a hash show the result of an earlier row; the JSON file has the full values. [Executable vectors](test/OperationIdentityVectors.t.sol#L1)

### Logical swap key

| # | chainId | hook | matchDomain | scenarioId | turn | seat | intentIndex | Keccak-256 |
| ---: | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 1 | H | `0x22..22` | `0x55..55` | 7 | 2 | 3 | `0x5cf92d27269106f942cb12f850a55c01f4945f0fdd331e4ee8378a7c2e2e07ca` |
| 2 | 1 | H | `0x22..22` | `0x55..55` | 8 | 2 | 3 | `0x653fcda680dbc8a570f3eeb9e6f072db0aaee4f1b453728c5fb4e161677063f1` |
| 3 | 1 | H | `0x22..22` | `0x55..55` | 7 | 5 | 0 | `0x3b07ba342d31b4e55e651c29c354cf1fcfa4db08851898f530d9be90343634f2` |
| 4 | 31337 | H | `0x22..22` | `0x55..55` | 7 | 2 | 3 | `0xce30bb644af84ee2cb8ef64063376bf2ccc92331f7a981e90ad9f94f9f893c39` |
| 5 | 1 | R | `0x22..22` | `0x55..55` | 7 | 2 | 3 | `0x0e818364a1e153f2bb1c88914fec2d210d61e298a2d23cea513292b9384611b5` |
| 6 | 1 | H | `0x55..55` | `0x55..55` | 7 | 2 | 3 | `0x1b96c6b9a974b4682eaabe042d72819fd0539c2c264107bf97fb18918e09c732` |
| 7 | 1 | H | `0x22..22` | `0x22..22` | 7 | 2 | 3 | `0x7ad562b24fbaa660f17a4f8efbb609db4a8c6446e0070b29f1db7112b96b2271` |

### Swap payload commitment

| # | logicalKey | poolId | zeroForOne | amountSpecified | minOut | payer | recipient | Keccak-256 |
| ---: | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | `0x5cf92d27..` | `0x33..33` | true | -100400 | 9 | A | A | `0x4357d24e3b9c74b0ccc7cb68b4bb3d0920826306020d0760e6e0d7395a37e62d` |
| 2 | `0x5cf92d27..` | `0x33..33` | false | 80 | 0 | A | A | `0x00583037f11f2ea90172e92b3620147080f96f3ecc2928c7f88d45f788040c26` |
| 3 | `0x653fcda6..` | `0x33..33` | true | -100400 | 9 | A | A | `0xe899859a57407a40f622be024a6ff0b17b372b728a79b4c52cea7459e605e996` |
| 4 | `0x5cf92d27..` | `0x33..33` | true | -100400 | 9 | A | R | `0x2671e04cc757767ffccbd87fac1071382107fff272c56c4f82602e4701e28d43` |
| 5 | `0x5cf92d27..` | `0x33..33` | true | -100400 | 9 | R | A | `0xd9df73edf07918c03cb354824ae8a2492c249cdd7d4e09224994743634735555` |
| 6 | `0x5cf92d27..` | `0x55..55` | true | -100400 | 9 | A | A | `0x61b307deb6260a90f7d2723e08bbc38e221dbd6b0cb26c96dceae1b28f256d03` |
| 7 | `0x3b07ba34..` | `0x33..33` | true | -9223372036854775808 | 0 | A | A | `0x449924b3a868d817a19ad39d6eaca1854d59c859a406e09adefabad6a3c0a0eb` |

### Logical shock key

| # | chainId | hook | matchDomain | scenarioId | turn | poolId | Keccak-256 |
| ---: | --- | --- | --- | --- | --- | --- | --- |
| 1 | 1 | H | `0x22..22` | `0x55..55` | 7 | `0x33..33` | `0x4265c8dca39c1f7288956de69bca6e6618ab80fe9a9a23d7fcd88e3ae0aa3a2a` |
| 2 | 1 | H | `0x22..22` | `0x55..55` | 8 | `0x33..33` | `0x6244a54a0a678e8211ac9d88428b5ef4ba77f967dfe99f108f0b0b6e5c2ef656` |
| 3 | 31337 | H | `0x22..22` | `0x55..55` | 9 | `0x33..33` | `0x42e2a42983f1ff2f289440d7e939b977d5c60e939327e2bc0460c66fde57ed9b` |
| 4 | 1 | R | `0x22..22` | `0x55..55` | 7 | `0x33..33` | `0x7cf073fb37eb52ec2dae5571987284ccdc9b43cdca69e24234fc7fb58b1dcdeb` |
| 5 | 1 | H | `0x55..55` | `0x55..55` | 7 | `0x33..33` | `0x95a15ad8c7f2080f885ee9dc09a9a895a7eac5bca0a23a8b74c4b81481a3c175` |
| 6 | 1 | H | `0x22..22` | `0x22..22` | 7 | `0x33..33` | `0x9f54e4b87500fc392065f01786332cf7739acae3da60fe8e71b7420e30b0525e` |
| 7 | 1 | H | `0x22..22` | `0x55..55` | 7 | `0x55..55` | `0x085c47c8bba28695dba497295c816f62576d5ee1c37d31fc25cf983e152e28b5` |

### Shock payload commitment

| # | logicalShockKey | inject | magnitudePercent | Keccak-256 |
| ---: | --- | --- | --- | --- |
| 1 | `0x4265c8dc..` | true | 5 | `0x6901d85fa67626ac988b1f9acf01eda63edeffcd1be493b33879fbb4ebf67224` |
| 2 | `0x4265c8dc..` | false | 5 | `0xe681e4448f20c262839395f7839d08ed38e4eb7b2e9eab0d6eec3500111f4725` |
| 3 | `0x4265c8dc..` | true | 10 | `0xa5576bac3676227a844fb0232ed839e9f721b152dc610e4542d24f741012ec9e` |
| 4 | `0x6244a54a..` | true | 5 | `0x55a01117ce960294235dcec1e632432ad2edc5daf2a619d34b31d14c002ccb7f` |
| 5 | `0x42e2a429..` | false | 10 | `0x8ce2fb16a970d9f38ce3e562aeafc432fb3ef0de7bc7501dca2001a46ecbd719` |
| 6 | `0x4265c8dc..` | false | 7 | `0xf2437e4876457e69215a51333d1526cda2a3a7ea001e8507b392696e48b2ed46` |
| 7 | `0x7cf073fb..` | true | 5 | `0x6b03ae329f4bd96e9795d2b8ed3030078cec3abc7dd153198f8e3641a138d27a` |

### Shock leaf

| # | chainId | matchDomain | scenarioId | turn | resource | inject | magnitudePercent | Keccak-256 |
| ---: | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 1 | `0x22..22` | `0x55..55` | 7 | A | true | 5 | `0x768a47feae1c29f1db0306cb19239f647c550c39597e963e329431170e649cc8` |
| 2 | 1 | `0x22..22` | `0x55..55` | 7 | A | false | 5 | `0x0c185199006c0b82d930f6d202be035248d68fa1797a5b96ce15446aac1d2526` |
| 3 | 1 | `0x22..22` | `0x55..55` | 8 | A | true | 5 | `0x666aab4848d85b83aa5d888265c7ad2c31660a5a8f8bf1c7967bc2929f20a343` |
| 4 | 31337 | `0x22..22` | `0x55..55` | 7 | A | true | 10 | `0x946d231dcd88d8210e76b8f9873ee9ed8e0a585b3caa1bb7e9a0107623004a70` |
| 5 | 1 | `0x55..55` | `0x55..55` | 7 | A | true | 5 | `0x50647c51fc40aae1a4b896a631680f3351d93fa0a1e6a17dac7fbf718ccdc0f5` |
| 6 | 1 | `0x22..22` | `0x22..22` | 7 | A | true | 5 | `0xcf777e61bf0bb9391fcb1c955538dc28ac99dc150ec442a4862127fdfa8d45b9` |
| 7 | 1 | `0x22..22` | `0x55..55` | 7 | R | true | 5 | `0x40556e8903353b76f1a7dd98de69d7e6c6dd53252b34b891e75771553e5cae26` |

## Shock schedule Merkle tree

The hook stores one immutable `shockScheduleRoot`, fixed at construction with no setter. It verifies proofs with OpenZeppelin `MerkleProof.verifyCalldata`, which hashes each pair in sorted order.

Construction, for the Rust implementer:

1. Compute each leaf as above. The 256-byte leaf preimage can never be confused with a 64-byte internal node preimage.
2. Level 0 is the list of leaves in any fixed order. The order does not matter to verification. Duplicate leaves are allowed and harmless.
3. Pair adjacent nodes left to right. The parent is `keccak256(min(a, b) || max(a, b))`, where `min` and `max` compare the two 32-byte values as big-endian unsigned integers and the halves are concatenated with no padding.
4. An unpaired last node moves to the next level unchanged. It is not duplicated and not hashed with itself.
5. Repeat until one node remains. That node is the root. A proof lists the sibling at each level where one exists, from the leaf upward. An unpaired node skips that level, so proofs can be shorter than `ceil(log2(n))`.

Worked example with leaves F1 to F4 (the first four shock-leaf rows):

| Node | Value |
| --- | --- |
| F1 | `0x768a47feae1c29f1db0306cb19239f647c550c39597e963e329431170e649cc8` |
| F2 | `0x0c185199006c0b82d930f6d202be035248d68fa1797a5b96ce15446aac1d2526` |
| F3 | `0x666aab4848d85b83aa5d888265c7ad2c31660a5a8f8bf1c7967bc2929f20a343` |
| F4 | `0x946d231dcd88d8210e76b8f9873ee9ed8e0a585b3caa1bb7e9a0107623004a70` |
| N01 = H(F1, F2) | `0x9287bbe58f79e1342ff98cd331a71a0ebbcb79512723e3f78532115af351bc6b` |
| N23 = H(F3, F4) | `0xf5259022d16a2b6d50eaaf88b1ec4bad3551b1d365fc93d71d306ada606bbab6` |
| root = H(N01, N23) | `0xc6ba257fdf840a9afdd67de3a9eab47ec65a4a84fdd66c9f80cbfe576de20358` |

Proofs, listed leaf upward: F1 is `[F2, N23]`, F2 is `[F1, N23]`, F3 is `[F4, N01]`, and F4 is `[F3, N01]`. With three leaves F1, F2, F3 the root is `0xe77897b169d3b3a42519b54bceafcf94d3865ba928d00dcf77be95e6a7c55889`: F3 is unpaired at level 0 and its proof is the single element N01. Both the Solidity test and the Rust test assert all of these values and verify each proof.

## Cross-language checks

The Rust crate and the Solidity tests build the canonical preimage independently, each with its own encoder from the field layout above, and hash it with its own Keccak-256. Neither side hashes bytes produced by the other. Both are compared to the shared `vectors.json`, whose values came from `cast`. Both sides also assert that changing each of seasonId, stage, matchIndex, attempt, scenario, ruleset, and chainId changes `matchDomain`, that changing the hook address or chain id changes the hook-bound commitments, that re-deriving from identical manifest fields preserves the domain, and that `attempt + 1` changes it.

| Check | Command | Result |
| --- | --- | --- |
| Rust crate `identity-rs` (12 tests) | `cd contracts/uniswap-v4/identity-rs && CARGO_TARGET_DIR=<temp dir> cargo test --offline` | 12 passed, 0 failed |
| Foundry `OperationIdentityVectorTest` | `forge test --match-contract OperationIdentityVectorTest` | see GAS.md |

The crate depends only on `sha3` (no default features) and, for tests, `hex` and `serde_json`, resolved from the local cargo cache with the workspace lockfile. It re-implements only the word layout, Keccak-256, and the sorted-pair tree.

## Consumption rules

- A swap consumes its logical key only when settlement succeeds. Any revert rolls back the consumption, so the same key stays retryable. Replaying the identical request and replaying a modified request for the same slot both revert with `OperationAlreadyConsumed`.
- A shock verifies its proof before consuming anything, then consumes its logical key even if the realized movement is zero. A shock whose vault transfer fails reverts completely and the scheduled shock can be retried.
- One mapping, `consumed`, holds every consumed key. Swap and shock keys use different typehashes and cannot collide.

## Shock completeness and ordering

A valid proof shows that a shock was scheduled. It does not show that the schedule is complete, and the contract does not enumerate the schedule. The contract therefore cannot refuse a swap because an earlier scheduled shock is pending, and it does not order shocks. These obligations sit with the verifier and the Rust journal.

| Failure | On-chain defence | Detection |
| --- | --- | --- |
| Unscheduled shock | Proof check. Reverts with `InvalidShockProof`. | Not applicable. |
| Wrong direction, magnitude, turn, pool, scenario, or match | Proof check or `PARAMS`. | Not applicable. |
| Replay or modified replay | Logical key consumed. | Not applicable. |
| Omitted shock | None. | The verifier recomputes the schedule from the scenario seed and compares it with the chain's `ShockApplied` events: `(turn, inject, magnitudePercent, realizedQty)` per pool. A missing scheduled event is an integrity failure. |
| Delayed shock | None. | The Rust journal must not run a Turn's swaps before that Turn's scheduled START shock is observed as applied. The verifier compares the shock event's log position with the same Turn's `OperationSettled` events. |
| Out-of-order shock | None. | The verifier checks event order against the schedule. Reserves depend on order, so reordering changes `realizedQty` and is also visible as a parity mismatch. |
| Shock after the same Turn's swaps | None. | The native START phase applies the shock before swaps within a Turn. This is a Rust-side obligation, checked by the verifier from log order. |

An on-chain ordering guard needs per-Turn schedule state, such as a counter of applied shocks or a per-Turn "shock pending" bit, and would need the root to commit to the number of shocks per Turn. That would change the leaf and the swap path, and it is not implemented.

## Execution binding V1 (U2 Checkpoint 2): SUPERSEDED

**Superseded by execution binding V2 (next section) and not used for admission.** The F-1 fix changed the meaning of the V1 `genesisHash` field without changing the V1 type string, so one V1 typehash names two incompatible digests. `test/vectors/binding_vectors.json` (SHA-256 `239c3994...2ce8`) encodes the intermediate F-1 meaning and is SUPERSEDED and NON-AUTHORITATIVE; it is kept only for the historical V1 library tests. The original pre-F-1 V1 vectors are preserved unchanged in `test/vectors/historical/binding_vectors.v1_original_pre_f1.json` (SHA-256 `a7d16bd1...d654`). The text below describes V1 as it was.

The production authorization layer adds one more identity, the execution binding of an admitted attempt. It is derived and stored by `src/DeploymentAuthority.sol` and computed by `src/lib/ExecutionBindingV1.sol`. The match derivations moved from the test helper to `src/lib/MatchIdentityV1.sol` with identical hashes (`test/MatchIdentity.sol` is now an alias, and `identity-rs/vectors.json` still checks them). Version V1 never changes; a field change is a new typehash string.

```text
BINDING_TYPEHASH_V1 = keccak256("AgentCapitalExecutionBindingV1(bytes32 logicalMatchId,uint32 attempt,bytes32 attemptId,bytes32 scenarioId,bytes32 rulesetSha256,uint256 chainId,bytes32 matchDomain,address poolManager,address hook,address router,address gc,address raw,address part,address vault,address controller,address authority,address swapOperator,address shockOperator,bytes32 shockScheduleRoot,bytes32 seatsHash,bytes32 routesHash,bytes32 genesisHash)")
bindingDigest = keccak256(abi.encode(BINDING_TYPEHASH_V1, <the 22 fields in this order>))
```

`vault` is also the SettlementCustodian (router executor, hook vault and buffer). Derived fields, all one word each in the digest:

| Field | Derivation |
| --- | --- |
| `seatsHash` | `keccak256(abi.encodePacked(uint256 n, address[] seats))`, every address padded to one word, Seats in index order 0 to n-1 |
| per-token routes hash | `keccak256(abi.encode(Route[]))` where `Route = (address caller, address from, address to)`, in this order: input leg `(router, seat_i, manager)`, output leg `(manager, manager, seat_i)`, custodian funding `(vault, vault, seat_i)`, custodian pull-back `(vault, seat_i, vault)`, pool seed `(hook, controller, manager)`, and for RAW only `(hook, vault, manager)` and `(manager, manager, vault)` |
| `routesHash` | `keccak256(abi.encode(gcRoutesHash, rawRoutesHash, partRoutesHash))` |
| GC genesis hash | `keccak256(abi.encode(address[3] holders = [controller, controller, vault], uint256[3] amounts = [rawMgc, partMgc, supply - rawMgc - partMgc]))`: each pool's mGC seed is bound, not only the sum (review finding F-1; `AttemptToken.finalize` sums repeated holders) |
| RAW and PART genesis hash | `keccak256(abi.encode(address[2] holders = [controller, vault], uint256[2] amounts = [seed, supply - seed]))` where `seed` is the pool quantity of that token |
| `genesisHash` | `keccak256(abi.encode(gcGenesis, rawGenesis, partGenesis))` |

Cross-language check: `identity-rs/src/binding.rs` re-derives all of it from the word layout only, and `identity-rs/examples/gen_binding_vectors.rs` writes `test/vectors/binding_vectors.json` (a NEW file; the six U1 vector files and `identity-rs/vectors.json` are unchanged). `U2CBindingVectorTest` and five `identity-rs` tests (17 in total, the original 12 unchanged; vectors regenerated for the F-1 GC genesis change, which added the `gcGenesis` section and changed the binding digests) assert the same file: `cd identity-rs && cargo test --locked --offline`.

## Execution binding V2 (authoritative)

`DeploymentAuthority.admit` accepts only V2 (`src/lib/ExecutionBindingV2.sol`); the V1 admission ABI no longer exists.

```text
BINDING_TYPEHASH_V2 = keccak256("AgentCapitalExecutionBindingV2(bytes32 logicalMatchId,uint32 attempt,bytes32 attemptId,bytes32 scenarioId,bytes32 rulesetSha256,uint256 chainId,bytes32 matchDomain,uint32 firstTurn,address poolManager,address hook,address router,address gc,address raw,address part,address vault,address controller,address authority,address swapOperator,address shockOperator,bytes32 shockScheduleRoot,bytes32 seatsHash,bytes32 routesHash,uint256 rawGenesisQty,uint256 rawGenesisMgc,uint256 partGenesisQty,uint256 partGenesisMgc,uint256 gcSupply)")
bindingDigest = keccak256(abi.encode(BINDING_TYPEHASH_V2, <the 27 fields in this order>))
```

Differences from V1:

| Field | Meaning |
| --- | --- |
| `genesisHash` (V1) | Removed. Replaced by the explicit fields below. |
| `firstTurn` | New. The first Turn the attempt's journal may commit; non-zero (`BadIdentity` at admission). Stored at admission, immutable for the attempt. Both execution entry points refuse an operation whose Turn is below it (`TurnBeforeFirstTurn`). It is not an ordinal and not a block deadline. |
| `rawGenesisQty`, `rawGenesisMgc` | Genesis `hook.reserves` of the RAW pool. Each must equal the live value (`BadGenesis`). |
| `partGenesisQty`, `partGenesisMgc` | Genesis `hook.reserves` of the PART pool. Each must equal the live value (`BadGenesis`). |
| `gcSupply` | GC total supply. It is not derivable from the reserves (the custodian buffer is the rest), so it is a field. Must equal `gc.totalSupply()` (`BadGenesis`). RAW and PART supplies are the fixed constants 16,000 and 6,000 and are not fields. |

Derived, never carried: aggregate GC backing `gcBackingMgc = rawGenesisMgc + partGenesisMgc`; GC genesis hash `keccak256(abi.encode([controller, controller, vault], [rawGenesisMgc, partGenesisMgc, gcSupply - gcBackingMgc]))`; RAW and PART genesis hashes `keccak256(abi.encode([controller, vault], [seed, supply - seed]))`. `seatsHash`, the route tables, `routesHash` and every other field keep their V1 meaning.

Execution identity: `executeSwap(attemptId, bindingDigest, op)` and `executeShock(ShockOp)` (which carries `bindingDigest`) revert with `BindingMismatch` unless the digest equals the admitted V2 digest; the V1 digest of the same deployment is refused.

Vectors: `test/vectors/binding_v2_vectors.json` (version 2, AUTHORITATIVE), written by `identity-rs/examples/gen_binding_v2_vectors.rs` from `identity-rs/src/binding.rs` (`binding::v2`, own word encoding). It holds the typehash string and hash, the rejected V1 typehash, seven binding rows with expected digests and derived backing and genesis hashes (one row differs from row 0 only in `firstTurn`, one moves mGC between pools, one swaps the RAW and PART quantities), and Seat and route rows. Checked by `U2CBindingV2VectorTest` and the `identity-rs` `v2_tests`; `identity-rs/tests/binding_v2_regen.rs` requires the committed file to be byte-identical to the generator output.

## Shock operation and ordinal (U2, review finding F-2)

A shock runs only through `DeploymentAuthority.executeShock(ShockOp)`. The op binds the admitted digest, the attempt, the logical shock key (recomputed on-chain and compared, `BadShockKey`), the Turn (`>= firstTurn`), the exact RAW pool key (`WrongPool`, `WrongHook`), direction and magnitude (proved against the schedule root by the hook), the expected RAW pre-state qty and mGC (`StaleState`), the planned post-state qty (`ShockMismatch`, checked after the hook call, so the realized amount, including zero, is the planned one), the operation ordinal and an inclusive block deadline. Swaps and shocks share one ordinal sequence per attempt (`SettlementCustodian.lastOrdinal`; each op must be `lastOrdinal + 1`). A zero-realized shock consumes its ordinal and its logical key. Logical Turn order stays the journal's; the block deadline is an execution-time guard only.
