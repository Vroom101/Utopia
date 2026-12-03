# Codec schema conflicts

- **SPEC-GAP:** External references use raw SHA-256. The record formats and semantic verification rules for source manifests and external review, cancellation and invalidity evidence remain unspecified.
- **Resolved in Revision 3.** `FAILED` provenance requires `failureReason` and forbids `executableSha256`. `SUCCEEDED` requires the executable digest. `buildLogSha256` is optional and binds exact bytes.
- **SPEC-GAP:** The codec adapter transport defines the request and response envelopes. Operation names, output fields and some diagnostics still rely on the proposed codec test seam. Provenance tests propose `validateJson` with `schema: "native-build-provenance"` and `inputHex`, using the schema checker’s `SCHEMA` diagnostic.
- **SPEC-GAP:** ACAR1 has no explicit positive minimum file count. The zero-entry case exercises the literal archive encoding.
