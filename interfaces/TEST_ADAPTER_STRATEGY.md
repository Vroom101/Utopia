# Test Adapter Strategy (Revision 1)

Production components are Rust crates: `canonical-codec`, `economy-engine`, `agent-runtime`, `tournament-runner` (scheduler module), `verifier`. JavaScript is used only for tests and fixture tooling. No TypeScript production implementation of any of these exists or may be created to satisfy a test import.

## Adapter contract
Each component exposes one command-line binary named after its crate. The binary reads one JSON request on standard input and writes one JSON response on standard output.

- Request: `{ "schemaVersion": "0.8", "op": "<operation>", "input": { ... } }`
- Success: `{ "ok": true, "output": { ... } }`
- Failure: `{ "ok": false, "error": { "code": "<SPECIFIC_CODE>", "reason": "<text>" } }`
- Exit code 0 for both cases; non-zero only for crashes (a crash is a test failure, never a pass).

Test adapters live in `tests/_adapters/<component>.mjs`. Each adapter exports `call(op, input)`:
1. Locate the binary from `AGENTCAPITAL_BIN_<COMPONENT>` or, if unset, run `cargo run --quiet -p <crate> --`.
2. If neither exists, throw `MissingImplementationError` (this is the only way a test may report RED_MISSING_IMPLEMENTATION).
3. Return the parsed response. Tests assert the specific `error.code`, never just "an error".

Adapters contain no domain logic: no hashing, scheduling, economics or verification. Expected values come only from fixtures.

## Status classification
- Missing binary or crate: RED_MISSING_IMPLEMENTATION.
- Binary present, wrong behaviour: RED_BEHAVIOURAL.
- Compilation success alone is never a pass.

## Toolchain
Rust 1.100.0 (rust-toolchain.toml), Foundry 1.10.0, solc 0.8.26. See TOOLCHAIN.md.

## Viewer exception
The replay viewer is the React, TypeScript and PixiJS application in `apps/web`. It is not a Rust crate and needs no Rust rendering engine. Its playback-state module is tested through a thin Node harness (`apps/web/replay-harness.mjs` or `AGENTCAPITAL_VIEWER_HARNESS`) that uses the same JSON envelope. A missing harness is RED_MISSING_IMPLEMENTATION. The viewer consumes authoritative events only and computes no economics.

## Mechanical guard
`node interfaces/tools/check_boundaries.mjs` enforces the JS/TS path allowlist, the adapter import allowlist (no computed imports, no hashing or domain logic) and the `packages/` allowlist. Run it before every integrity manifest.
