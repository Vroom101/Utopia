# Qual2 seat roster (derived, NOT part of the sealed publication)
Maps Seat index 0..5 -> policy name for the sealed Qual2 bundle (CONTRACT_BACKED_VERIFIED, TRUSTED_LOCAL_RPC, EXECUTION_NOT_VERIFIED, UNCALIBRATED, RANKED_NOT_AUTHORIZED).
Files: qual2-seat-roster.json (canonical JSON), qual2-seat-roster.sha256, verify_roster.py (`python -I verify_roster.py`, exit 0 = all match; `--write` regenerates).
Policy names come only from the execution config (u4-match.qual2.json seats[] order) and bundle match/seats.json `policy`; they agree.
The sealed replay carries NO strategy/policy names (scan for policy/strategy keys and policy-name values: 0 hits).
Viewer adapter: read Seat ids from replay-viewer-input.json at `seatOwnership[].seatId` (also `matchManifest.seats[].seatId`, `initialState.seats[]` by index),
 per-seat activity from `events[].payload.seat` (SWAP_EXECUTED, ACTION_ACCEPTED), `financialUpdates[].seat`, marks from the MATCH_END event `payload.finalMarks[].seat`.
Then join seatId -> policy via this roster's `seats[].seatId.seatsJsonSeat` / `seats[].policy`; the viewer must NOT infer strategy from the replay.
Replay copies: qual2-final/replay/ and contract-match-v1/replay/ differ only in the `verification` block (published one is the later verified view).
SHOCK operations (4) carry no seat field; they are listed as unattributed, not assigned to any Seat.
play.json has no agent-executable field; executable sha256 is from anchor-ack, seats.json, match-manifest and the on-disk native-policy.exe (all equal).
No keys or credentials are included; deploymentSeatAddress values are the public placeholder addresses 0x...5000-5005 from deployment/manifest.json.
