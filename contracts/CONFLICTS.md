# Contract deadline conflicts (Revision 4)

No deadline conflict remains.

- **A02 RESOLVED in the contract ABI and tests.** Submission requires `block.timestamp < submissionDeadline`. Closing requires `block.timestamp >= submissionDeadline` for every caller, with no administrator exception. An early close while registration is open reverts with `SubmissionDeadlineNotReached(seasonId, timestamp, deadline)`. The admin may cancel before freeze using `ORGANIZER_ABORT_PRE_FREEZE`.
- The chain-evidence schema comment, `INTERFACE_FREEZE.md` and `HASH_PREIMAGES.md` were amended by Schema Revision 4 to apply the boundary to every close, so the verifier wording and the contract now agree. The earlier non-admin-only wording is superseded.
- The interface and tests use `SubmissionsClosed` with indexed `seasonId` and `caller` and both states in the event data. The matching receipt log supplies `receiptReference.logIndex`.
