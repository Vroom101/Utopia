# Runtime specification gaps

- `runtime-message.schema.json` | Budget exhaustion is described as wait-only while the collection rules also define a budget rejection | Interpret budget-rejected requests as valid frames that count toward transport limits without consuming a Tool attempt or accepted class slot.
- `runtime-message.schema.json` | Reply emission on the third protocol violation is unspecified | Stop collection immediately before replying to the fatal request.
- `runtime-configuration.schema.json` | The candidate per-Turn cap across 60 Turns falls below the candidate Match cap | Use a synthetic prior Match byte counter to exercise the cumulative gate independently.
- Runtime CLI seam | The mock transcript request and outcome are not frozen as shared records | Freeze the `replayTranscript` test operation and its transport-counter assertions.
