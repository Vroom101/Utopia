# Revision 3 conflicts

- `calibration-report.schema.json` | Completion and the forecast gate have no literal wire identifiers | Map completed reports to `CALIBRATION_PASSED` or `CALIBRATION_FAILED`, use suite stage IDs `"2"` and `"3"`, and use `forecast value` as the gate name.
- `native-build-provenance.schema.json` | SPEC-GAP: No length is specified for a short failure detail | Use 1–256 characters and screen conventional absolute path syntax. Checking for secrets requires inspecting the content.
