# Scheduler specification gaps

- `final-matrix.schema.json`, `final-roster.schema.json` | Final Seat mappings require `submissionSeq` while Final Roster omits it | Specify that the Final scheduler joins selected Submissions from the Approved Roster for sequence metadata.
- `stage-result.schema.json` | Display order of unranked Baselines is unspecified | Use Final Roster fill order.
- Scheduler CLI seam | Operation names, inputs and missing/duplicate result codes are unspecified | Freeze the test operations and adopt `MISSING_MATCH_RESULT` and `DUPLICATE_MATCH_RESULT`.
