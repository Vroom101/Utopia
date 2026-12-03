# Lane 3F output schema (perf-run/1)

One JSON file per workload under `evidence/perf/`. Validated by `lib/record.mjs` (`validateRun`) before writing.

| Field | Meaning |
|---|---|
| schemaVersion | `perf-run/1` |
| status | `MEASURED` (all measured samples ok), `PARTIAL` (some failed), `NOT_RUN` (requires `reason`) |
| workload | `{id, description, fixtureSha256{}, ...}` workload identity and fixture hashes |
| machine | os, osRelease, osVersion, arch, cpuModel, cpuCount, totalMemBytes, freeMemBytesAtStart, powerScheme (no hostname/user) |
| tools | node, cargo, rustc, python versions |
| buildHashes | `{name: {path, bytes, sha256}}` for each executable/binary used |
| browser | null, or `{version, glRenderer, backendClass, dpr, headless}`; `SOFTWARE_NOT_HARDWARE_GPU` for SwiftShader |
| config | warmup, repetitions, timeoutMs, mode (`serial`), concurrency (1) |
| samples | every iteration in order: `{index, phase: warmup/measured, ok, ms, extra{phasesMs{}...}, error?, timedOut?}` raw, nothing dropped |
| failures | one entry per failed sample (warmup included); count must equal failed samples |
| summary | `measured` (n,min,max,mean,p50,p95,sum over successful measured samples, nearest-rank), `phasesMs{}` same per phase, `failedMeasured`, first-sample value |
| authoritative | deterministic digests/verdicts only (output hashes, verdicts). MUST NOT contain timing; timings are never part of any authoritative digest |
| notes | measurement boundary and limitations |

Pilot wrapper (`lib/pilot.mjs`) match records: `{key, authoritative, faults[], timing{wallMs, cpuMs, peakTreeRssBytes, storageBytes, startupMs[], verifyMs, verifyBytes}}`; the digest covers `authoritative` only. `evaluateParallelStop(serial, parallel)` returns `{stop, reasons[]}`: `STATE_DIVERGENCE`, `FAULT_INFLATION`, `MISSING_PARALLEL_KEY`, `UNEXPECTED_PARALLEL_KEY`, `NO_SERIAL_BASELINE`. Pilot is capped at nine Matches and refuses to execute without `authorizedPilot: true`.

Percentiles: nearest-rank (`ceil(p*n)`), no interpolation. Memory/CPU sampling is polling (Win32_Process via one PowerShell loop at a nominal interval, effective interval recorded); peaks and CPU are lower bounds and short-lived processes can be missed.
