# AgentCapital hash preimages

Schema Revision 3 uses the wire token `0.8`. The frozen schemas define field spellings and bounds. The [schema changelog](SCHEMA_CHANGELOG.md#revision-3) records the amendments. Vector IDs below are the exact `name` fields in [domains.json](../fixtures/golden/domains.json) unless another file is named. Each hash vector provides its expected `digestHex` and either its complete preimage or the bytes needed to assemble it.

## Typed JSON SHA-256

Compute `SHA256(UTF8(domain) || 00 || UTF8(RFC8785(input)))`, where `00` is one zero byte. Validate first, including duplicate-key rejection and the closed schema. RFC 8785 recursively orders object keys by UTF-16 code units, preserves array order and emits UTF-8 without insignificant whitespace or a trailing LF. Canonical decimal strings carry schema-constrained integers, including signed i128, unsigned u8/u16/u32/u64/u128/u256 and narrower domain ranges. They have the width and range defined on the referenced schema fields and occupy only their quoted decimal characters in the preimage. Byte order and padding apply only to binary fields. Digests inside JSON are lowercase, unprefixed 64-character strings and are hashed as JSON text.

Each whole-object entry includes every present field, including `schemaVersion`. Optional fields remain absent or explicit null according to the input schema. Array ordering is supplied by the authoritative producer and checked by the verifier before hashing.

| Commitment | Full UTF-8 domain | Input and ordering | Golden ID |
| --- | --- | --- | --- |
| Ruleset | `AGENTCAPITAL_RULESET_V1` | Whole [Ruleset](../schemas/ruleset.schema.json), including embedded Runtime Configuration | `RULESET` |
| Runtime configuration | `AGENTCAPITAL_RUNTIME_CONFIGURATION_V1` | Whole [Runtime Configuration](../schemas/runtime-configuration.schema.json) | `RUNTIME_CONFIGURATION` |
| Baseline Set | `AGENTCAPITAL_BASELINE_SET_V1` | Whole [Baseline Set](../schemas/baseline-set.schema.json), with Producer, Manufacturer, Trader, Adaptive and BuyAndHold in declared order. Each binds kind, both sentinels, Baseline ID and Artifact digest. | `BASELINE_SET` |
| Calibration seed set | `AGENTCAPITAL_CALIBRATION_SEED_SET_V1` | Whole [Calibration Seed Set](../schemas/calibration-seed-set.schema.json). Canonical top-level key order is `calibrationEpoch`, `calibrationSuiteId`, `scenarios`, `schemaVersion`. Each Scenario contains `scenarioIndex`, then `seed`. | `CALIBRATION_SEED_SET_DEVELOPMENT`, `CALIBRATION_SEED_SET_HELD_OUT` |
| Calibration report | `AGENTCAPITAL_CALIBRATION_REPORT_V1` | Whole [Calibration Report](../schemas/calibration-report.schema.json), including the declared calibration Baselines and any seed-set bindings | `CALIBRATION_REPORT` |
| Season manifest | `AGENTCAPITAL_SEASON_MANIFEST_V1` | Whole seeded [Season Manifest](../schemas/season-manifest.schema.json), including its derived ABI commitment and master seed | `SEASON_MANIFEST` |
| Schedule policy | `AGENTCAPITAL_SCHEDULE_POLICY_V1` | Whole [Schedule Policy](../schemas/schedule-policy.schema.json). Preserve the evaluated Seat cycle and Tier array. Store this label in `schedulePolicyHashDomain` on Schedule Manifest. | `SCHEDULE_POLICY` |
| Schedule manifest or Qualification matrix | `AGENTCAPITAL_SCHEDULE_MANIFEST_V1` | Whole [Schedule Manifest](../schemas/schedule-manifest.schema.json), including the Schedule Policy digest and domain | `SCHEDULE_MANIFEST` |
| Final matrix | `AGENTCAPITAL_SCHEDULE_MANIFEST_V1` | Whole closed [Final matrix](../schemas/final-matrix.schema.json), with exactly `schemaVersion`, `seasonId` and ordered `matches`. Every Match has stage `"1"`. Match identity covers `(seasonId, stage, matchIndex)`. | `FINAL_MATRIX` |
| Match manifest | `AGENTCAPITAL_MATCH_MANIFEST_V1` | Whole [Match Manifest](../schemas/match-manifest.schema.json), including ordered Seats, seeds, attempt and genesis digest | `MATCH_MANIFEST` |
| State digest | `AGENTCAPITAL_STATE_V1` | Whole [Game State](../schemas/game-state.schema.json) at genesis or RECORD. Seat index is implicit in array order. | `STATE`, `STATE_RECORD`, `STATE_NEXT_JOB_ID` |
| Seat-visible Observation digest | `AGENTCAPITAL_OBSERVATION_V1` | Entire delivered `observation` value used in the [Runtime Message](../schemas/runtime-message.schema.json) and [Observation Sidecar](../schemas/observation-sidecar.schema.json). | `OBSERVATION` and the four single-field `OBSERVATION_*` variants |
| Qualification result | `AGENTCAPITAL_STAGE_RESULT_V1` | Whole [Stage Result](../schemas/stage-result.schema.json) with stage `"0"` and ranked Participant entries | `QUALIFICATION_RESULT` |
| Final Stage Result | `AGENTCAPITAL_STAGE_RESULT_V1` | Whole Stage Result with stage `"1"` and unranked Baseline references in the rankings array | `FINAL_STAGE_RESULT` |
| Evidence Bundle | `AGENTCAPITAL_EVIDENCE_MANIFEST_V1` | Whole [Evidence Manifest](../schemas/evidence-manifest.schema.json), with `files` sorted by ascending raw UTF-8 bytes of bundle-relative `path`. Paths are unique and `sha256` references exact file bytes. | `QUALIFICATION_EVIDENCE`, `EVIDENCE_MANIFEST`, `EVIDENCE_FAILED_BUILD_WITHOUT_LOG`, `EVIDENCE_FAILED_BUILD_WITH_LOG` |
| Final result manifest | `AGENTCAPITAL_RESULT_MANIFEST_V1` | Whole [Result Manifest](../schemas/result-manifest.schema.json) containing `schemaVersion`, `seasonId`, `qualificationResultSha256`, `finalRosterKeccak256`, `finalMatrixSha256` and `finalResultSha256` | `RESULT_MANIFEST` |

Rank Participants using descending `stageScore`, descending `worstTier` and ascending `toolAttempts`. The Qualification vector exercises competition ranks 1, 1, 3, 4. Baselines consume zero ranking positions. Submission sequence breaks Qualification finalist-selection ties only.

Development uses `calibrationSuiteId: "2"` and held-out uses `calibrationSuiteId: "3"`. Epoch and Scenario index are uint32 decimal strings. Seeds are lowercase 64-character hex strings. All enter the SHA-256 preimage as quoted JSON text. Validate that `scenarios` is strictly increasing by numeric index before hashing. In particular, `"2"` precedes `"10"`. Decreasing and duplicate indices yield `SEED_SET_ORDER`. The Calibration Report's legacy epoch and digest fields agree with their matching entries when present.

The State digest includes `schemaVersion`, `turn`, `tierId`, `priorityBaseSeat`, `expectedSupplyMgc`, `pools`, `npcTreasuryMgc`, `phase`, `seats`, `sinks`, `regime`, `demand`, `reservations`, `shockNotices`, `previousNpcResult` and `nextJobId`, serialized in RFC 8785 key order. This includes all nested Seat state, including internal fields such as `waitReceived`. The Match-wide `nextJobId` is a positive uint64 decimal string initialized to `"1"`. Successful job creation consumes an ID in cyclic Seat priority and then Action submission order. Completed or removed jobs leave the counter advanced.

The Observation digest includes the recipient's cash, inventory, active and pending facilities, remaining capacity, jobs, remaining attempts and Turn caps, plus pool reserves, Seat statuses, shock notices and the previous NPC result. The standalone digest binds the payload value. The `OBSERVATION_ISSUED` event binds its Turn and Seat, and the event chain binds its Match through the Match Manifest digest. Envelope metadata and framing stay outside the payload preimage.

## Event-chain SHA-256

| Commitment | Preimage, in byte order | Golden ID |
| --- | --- | --- |
| Genesis | UTF-8 `AGENTCAPITAL_EVENT_GENESIS_V1`, one zero byte, exactly 32 raw bytes decoded from `matchManifestSha256` | `match-genesis` |
| Link | UTF-8 `AGENTCAPITAL_EVENT_V1`, one zero byte, exactly 32 raw bytes decoded from the previous link, UTF-8 RFC 8785 bytes of the full inner [Event](../schemas/event.schema.json) | `first-event`, `observation-issued`, `turn-state-digest`, `drain-shock`, `inject-shock` |

Use the genesis digest as the previous digest for sequence `"1"`. The event includes its schema version, uint64 sequence, Turn and typed payload. The integer serialization is the typed JSON encoding above. A trace record's enclosing fields, recorded digest and line endings are outside the link preimage.

The `SHOCK_APPLIED` payload uses the uppercase direction tokens `DRAIN` and `INJECT` for bounded uniform outputs 0 and 1 with `n = 2`. The payload commits requested and realized quantities separately. The shock moves RAW and creates or destroys zero GC. Observation shock notices retain lowercase direction tokens.

## Raw SHA-256

| Commitment | Preimage, in byte order | Golden ID |
| --- | --- | --- |
| Artifact | Exact ACAR1 bytes. ASCII `ACAR1`, big-endian uint32 entry count, then entries in ascending raw UTF-8 path order. Each entry is big-endian uint16 path byte length, path bytes, uint8 mode, big-endian uint64 content byte length and raw content. | `sort-modes-empty-and-binary-content` |
| Evidence file | Exact stored file bytes, including line endings and trailing LF when present. The containing Evidence Manifest identifies the path separately. | `receipts-file`, `qualification-result-file`, `qualification-evidence-file`, `result-manifest-file` |
| Native source Artifact | Exact ACAR1 bytes used by `sourceArtifactSha256` in [Native Build Provenance](../schemas/native-build-provenance.schema.json) | `native-source-artifact` |
| Native executable | Exact executable file bytes used by `executableSha256` on a successful build | `native-executable-file` |
| Native Cargo lockfile | Exact `Cargo.lock` bytes used by `cargoLockSha256` | `native-cargo-lock` |
| Native build log | Exact stored log bytes used by `buildLogSha256` when supplied | `native-failed-build-log` |
| Native Build Provenance file | Exact stored `native-build-provenance.json` bytes listed in Evidence Manifest `files[].sha256`, including whitespace and line endings. | `native-build-provenance-file`, `provenance-file-schema-reference`, `native-failed-build-provenance-without-log`, `native-failed-build-provenance-with-log` |
| External evidence reference | Exact referenced file bytes, including for `sourceManifestSha256`. The raw digest is opaque while the bytes are unavailable. | `native-executable-file`, `raw-file-schema-reference` |

Raw SHA-256 uses no domain label, separator, binary-to-hex conversion or JSON canonicalization. This also applies when an evidence file stores a value with a separate typed digest. The Qualification snapshot has a typed manifest digest for the chain anchor and an exact-file SHA-256 when listed in Final evidence.

An external evidence reference declares `algorithm: "SHA-256"` and a 32-byte digest encoded as 64 lowercase hex characters. `availability: "SUPPLIED"` requires a bundle-relative `path`. `availability: "NOT_SUPPLIED"` requires an absent path and `contentVerification: "NOT_VERIFIED"`. With supplied bytes, `contentVerification: "VERIFIED"` requires a recomputed raw digest match and a semantic check of the content. A digest alone conveys no verification claim. An omitted `externalReferences` array also conveys no such claim.

Each resolved `externalReferences[].path` must identify a predecessor of the Evidence Manifest. Reject references to `evidence-manifest.json` or `publication-manifest.json` with `EXTERNAL_PATH_PREDECESSOR`.

### Native Build Provenance

Both outcomes record the source Artifact, source manifest and Cargo lockfile digests, plus the attempted compiler version, compilation target, build profile, flags, Runtime Configuration digest, entrypoint and declared build environment. `SUCCEEDED` requires `executableSha256` over the actual executable bytes. `FAILED` requires a structured `failureReason` with `code` and redacted `detail` and forbids `executableSha256`, including an all-zero placeholder. Either outcome may carry `buildLogSha256` over the exact log bytes. The failed-build Evidence Manifest vectors bind the sidecar and any supplied log through `files[].sha256`. The verifier rejects any Submission backed by failed provenance with `FAILED_BUILD_SUBMISSION`.

The generated sidecars use RFC 8785 JSON bytes followed by one LF as their stored representation. Hash the stored bytes directly. The failed-build log vector uses both CRLF and LF so its digest also checks line-ending preservation. The two invalid provenance vectors expect `SCHEMA` for the forbidden executable digest.

## ABI-encoded Ethereum Keccak-256

Compute `keccak256(abi.encode(domainWord, fields...))`. The domain word is `keccak256(UTF8(domain))`, inserted as the first raw bytes32. The remaining fields are in the listed order. Range-check each unsigned integer at its declared width and left-pad with zeros to a 32-byte big-endian word. Decode each address to 20 bytes and left-pad to 32. Decode each digest to exactly 32 raw bytes. A tuple array in the third argument uses a head word of 96, followed at that offset by its length as uint256 and its static tuple words in array order. Standard ABI concatenates these words without separators.

| Commitment | Full UTF-8 domain | Fields in order after domain word | Golden ID |
| --- | --- | --- | --- |
| Approved Roster | `AGENTCAPITAL_ROSTER_V1` | `seasonId:uint64`, array of `(participantId:uint32, slot:uint8, submissionSeq:uint64, artifactSha256:bytes32, sourceManifestSha256:bytes32)` sorted by numeric participant ID then slot | `ROSTER`, `ordered-roster-with-width-boundaries` in [roster.json](../fixtures/golden/roster.json) |
| Season commitment | `AGENTCAPITAL_SEASON_V1` | `chainId:uint256, registryAddress:address, seasonId:uint64, mode:uint8, rulesetSha256:bytes32, calibrationReportSha256:bytes32, rosterKeccak256:bytes32, schedulePolicySha256:bytes32, baselineSetSha256:bytes32, targetBlock:uint64` | `SEASON` |
| Master seed | `AGENTCAPITAL_MASTER_SEED_V1` | `seasonCommitmentKeccak256:bytes32, targetBlockHash:bytes32` | `MASTER_SEED` |
| Scenario seed | `AGENTCAPITAL_SCENARIO_V1` | `masterSeed:bytes32, stage:uint8, scenarioIndex:uint32` | `SCENARIO` |
| Match seed | `AGENTCAPITAL_MATCH_V1` | `scenarioSeed:bytes32, tierId:uint8, matchIndex:uint32` | `MATCH` |
| Agent seed | `AGENTCAPITAL_AGENT_SEED_V1` | `matchSeed:bytes32, seatId:uint8` | `AGENT_SEED` |
| Baseline seed | `AGENTCAPITAL_BASELINE_SEED_V1` | `scenarioSeed:bytes32, tierId:uint8, seatId:uint8, baselineArtifactSha256:bytes32` | `BASELINE_SEED` |
| Final roster | `AGENTCAPITAL_FINAL_ROSTER_V1` | `seasonId:uint64`, array of `(kind:uint8, participantId:uint32, slot:uint8, artifactSha256:bytes32)`. Finalists (kind 0) are in ascending numeric participant ID order, followed by Baselines (kind 1) in declared fill order. | `FINAL_ROSTER`, `final-roster-with-versioned-baseline-set` in [final-roster.json](../fixtures/golden/final-roster.json) |
| RNG draw | `AGENTCAPITAL_RNG_V1` | `scenarioSeed:bytes32, streamId:uint8, turn:uint16, drawIndex:uint32` | `RNG` |
| Development calibration master seed | `AGENTCAPITAL_CAL_DEV_V1` | `devEpoch:uint32` | `CAL_DEV` |
| Held-out calibration master seed | `AGENTCAPITAL_CAL_HELDOUT_V1` | `rulesetCandidateSha256:bytes32, heldoutEpoch:uint32` | `CAL_HELDOUT` |

The registry Season ID is the external first field after the domain in the Approved Roster commitment. It is also a required document field in Final Roster. Participants use positive IDs. Baselines use `participantId = "0"` and `slot = "0"`. Each of the five ranked-stage Baselines must have a distinct Artifact digest. A repeated digest yields `DUPLICATE_BASELINE_ARTIFACT` when hashing the set or validating it before ABI projection. Validate every Final Roster Baseline's exact `(baselineId, artifactSha256)` pair against the frozen Baseline Set before projecting its ABI tuple. The Season commitment binds the typed Baseline Set digest, which gives the Baseline ID meaning alongside the ABI Artifact digest. Apply the same identity check to Baseline Seeds before hashing. `IDLE` and `ADAPTIVE_F` belong only in calibration evidence.

## Digest dependency order

1. Hash the raw Artifacts, executables produced by successful builds, `Cargo.lock` files, supplied build logs and available external evidence bytes. Compute the typed Runtime Configuration and Ruleset digests, then hash the exact Native Build Provenance files from their raw-input and Runtime Configuration bindings. Compute the Baseline Set, Schedule Policy and Approved Roster commitments from their frozen documents and external references.
2. Derive the calibration suite seeds from the development epoch and the held-out candidate Ruleset digest and epoch. Hash each ordered seed-set document. Hash the Calibration Report with its seed-set, Ruleset and calibration Baseline bindings.
3. Compute the ABI Season commitment from those inputs and the target height. Use the independently fetched block hash for the master seed. The seeded Season Manifest and pre-publication receipts can now reference the Season commitment and master seed. Derive Scenario, Match, Agent and Baseline seeds from the relevant inputs.
4. Hash the Qualification schedule, genesis states and Match manifests. Compute event-chain genesis, then each link in sequence using full-state and Seat-visible Observation digests in their respective events. Hash the Qualification Stage Result, then build the Final Roster and Final matrix.
5. Hash the exact Qualification evidence files, including Native Build Provenance sidecars and the pre-publication receipts. Compute the typed Qualification Evidence Manifest digest and give that digest and the three Qualification result commitments to the registry.
6. Complete Final Matches and hash the Final Stage Result. Hash the Result Manifest from the Qualification result, Final Roster, Final matrix and Final Stage Result digests. Hash the exact Final evidence files, including the stored Qualification Evidence Manifest bytes and Result Manifest bytes. Compute the typed Final Evidence Manifest digest and publish it with the Result Manifest digest.
7. The external [Publication Manifest](../schemas/publication-manifest.schema.json) records both stage anchors after publication. The [Receipts](../schemas/receipts.schema.json) file contains seeded facts only. Each Evidence Manifest lists its predecessors and omits itself and the Publication Manifest. The Result Manifest carries result digests only.

The Submission time gate is `block.timestamp < submissionDeadline`. The permissionless close time gate is `block.timestamp >= submissionDeadline`. Both compare Unix seconds. For any close before the deadline, including by an administrator, the verifier returns `SUBMISSION_CLOSE_EARLY`. The `submissionClose.receiptReference.logIndex` identifies the matching registry `SubmissionsClosed` log in the successful receipt.

## Open encodings

- **SPEC-GAP:** External source manifest, review, cancellation and invalidity record formats and their semantic checks are unspecified. Their digests use raw SHA-256 and remain opaque when bytes are unavailable.

## ACAR1 path validation (Wave 1 amendment)

Validate every path and the complete file namespace before accepting an archive for extraction. The encoder applies the same rules to its input entries. Paths use the ASCII subset `[A-Za-z0-9._/-]` with `/` as the segment separator. Keep the original bytes and spelling of accepted paths and use ascending raw UTF-8 byte order on the wire. ASCII lowercase is used only to compare path identities for collision detection. Reject invalid paths without trimming, collapsing separators, changing case or rewriting any path.

| Code | Rejection |
| --- | --- |
| `ACAR_PATH_EMPTY_SEGMENT` | An empty segment within a relative nonempty path, including a trailing `/`. |
| `ACAR_PATH_TRAILING_DOT` | A file or directory segment ends with ASCII `.`. The prior `.` and `..` segment rule still yields `ACAR_PATH`. |
| `ACAR_PATH_TRAILING_SPACE` | A file or directory segment ends with ASCII space. Report this before applying the general character-subset rule. |
| `ACAR_PATH_RESERVED_DEVICE` | The portion of any segment before its first `.` is an ASCII case-insensitive match for `CON`, `PRN`, `AUX`, `NUL`, `COM1` through `COM9`, or `LPT1` through `LPT9`. This applies with or without an extension. |
| `ACAR_PATH_PREFIX_COLLISION` | A file and an implied directory have the same ASCII case-insensitive path, as with `a` and `a/b.rs`. This code takes precedence over a case collision at the same path. |
| `ACAR_PATH_CASE_COLLISION` | Distinct spellings of a file path or implied directory path have the same ASCII case-insensitive path, as with `a.rs` and `A.rs`. Files can share an implied directory with identical spelling. |

Empty or absolute paths still yield `ACAR_PATH`, and exact duplicate file paths yield `ACAR_DUPLICATE_PATH`. Apply the namespace rules to the full set of paths regardless of encoder input order. The decoder also enforces raw wire order and reports `ACAR_PATH_ORDER` for out-of-order entries.


## Baseline identity errors (Wave 1 amendment)

`deriveBaselineSeed` requires `baselineId` and `baselineSet` and checks Seat, Tier and the frozen Baseline Set before hashing. Checks run in this order.

| Code | Reason |
| --- | --- |
| `BASELINE_IDENTITY_REQUIRED` | `baselineId` and `baselineSet` are required (adapter level; digest-only input is rejected). |
| `BASELINE_TIER_INVALID` | Baseline Tier must be in 0..=2. |
| `BASELINE_SEAT_INVALID` | Baseline Seat must be in 0..=5. |
| `DUPLICATE_BASELINE_ARTIFACT` | The Baseline Set holds a repeated Artifact digest (existing code). |
| `BASELINE_ID_UNKNOWN` | The Baseline ID is absent from the frozen set. |
| `BASELINE_IDENTITY_MISMATCH` | The Artifact belongs to a different Baseline in the set. |
| `BASELINE_ARTIFACT_UNKNOWN` | The Artifact is absent from the frozen set. |
