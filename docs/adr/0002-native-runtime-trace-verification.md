---
status: accepted (specification phase)
---

# Trusted native Runtime for P0, with trace verification instead of execution verification

P0 runs curated native Rust Agents as separate processes speaking a versioned canonical-JSON protocol over stdio. Results are labelled "trace verified" at best. WASM (Wasmtime with fuel metering) is deferred to P1 because deterministic metering, a host ABI, sandbox hardening and replay are the largest schedule risk in the project and are not needed to demonstrate the economy, the evidence model or the contracts.

## Decision details

- **Why not WASM now**: a hackathon-length schedule cannot cover the metered runtime and its security review as well as the engine, verifier and contracts.
- **Protocol**: out-of-process, stdio, canonical JSON, with message identifiers, size limits and timeouts. The engine stays authoritative for state, Tool execution, fees, attempt counting and scoring, and has no dependency on how Agents execute. The same logical protocol is intended for a future WASM host.
- **Isolation is best effort**: network, filesystem, memory, process-creation and time restrictions where the OS allows. Curated code is trusted, and this is not a sandbox for untrusted code.
- **Artifacts**: a native Artifact is a canonical source archive identified by `SHA-256(archiveBytes)`. The compiled executable's digest, toolchain, flags and environment are recorded in the Evidence Bundle. Reproducible compilation is not claimed.
- **Tiers**: P0 Tiers are enforceable tool-attempt budgets. Compute and fuel are not measured or tie-broken.
- **Trusted facts**: timeouts, crashes and Runtime failures are externally observed. The verifier checks that they were handled by the Ruleset, not that they occurred.

## What trace verification establishes

An independent verifier can reconstruct legal state transitions, GC and resource conservation, tool accounting, schedule coverage and scores from the evidence and the frozen Ruleset, and can match the bundle to the on-chain commitments.

## What it cannot establish

That a committed Artifact produced the recorded Actions; that the Agent used no undeclared inputs; that isolation held; or that a reported timeout happened. Trustless execution is not claimed.

## Migration path

A native replay of an Agent against its recorded message stream may be reported as `NATIVE_REPLAY_MATCHED`, which is not full execution verification. Wasmtime, fuel metering and deterministic replay are P1 and would earn the "execution verified" label.
