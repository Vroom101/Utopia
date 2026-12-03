use super::*;

pub fn verify(chain: &Value) -> Result<()> {
    check(chain["schemaVersion"] == "0.8", "SCHEMA")?;
    let season = &chain["season"];
    let lifecycle = string(&chain["lifecycleState"])?;
    let qualification = &chain["qualificationCommitment"];
    let results = &chain["resultsCommitment"];
    let final_start = &chain["finalStartedBlock"];
    let finalized = &chain["finalizedBlock"];
    let cancellation = &chain["cancellation"];
    check(final_start.is_null() == chain["finalStartedAt"].is_null()
        && finalized.is_null() == chain["finalizedAt"].is_null()
        && (lifecycle == "CANCELLED") == !cancellation.is_null(), "CHAIN_LIFECYCLE")?;
    let effective_state = if lifecycle == "CANCELLED" { string(&cancellation["previousState"])? } else { lifecycle };
    let (requires_qualification, requires_final, requires_results, requires_finalized) = match effective_state {
        "QUALIFICATION" => (false, false, false, false),
        "QUALIFICATION_COMMITTED" => (true, false, false, false),
        "FINAL" => (true, true, false, false),
        "RESULTS_COMMITTED" => (true, true, true, false),
        "FINALIZED" => (true, true, true, true),
        "SEEDED" => return Err("MISSING_MATCH"),
        _ => return Err("CHAIN_LIFECYCLE"),
    };
    check(requires_qualification == qualification.is_object()
        && requires_final == !final_start.is_null()
        && requires_results == results.is_object()
        && requires_finalized == !finalized.is_null(), "CHAIN_LIFECYCLE")?;
    let config = &season["config"];
    let registration = clock(&config["registrationDeadline"])?;
    let deadline = clock(&config["submissionDeadline"])?;
    for row in rows(&chain["registrations"])? {
        check(clock(&row["timestamp"])? < registration, "REGISTRATION_DEADLINE")?;
    }
    for row in rows(&chain["submissions"])? {
        check(clock(&row["timestamp"])? < deadline, "SUBMISSION_DEADLINE")?;
    }
    let close = &chain["submissionClose"];
    let close_time = clock(&close["blockTimestamp"])?;
    check(close_time >= deadline, "SUBMISSION_CLOSE_EARLY")?;
    let close_height = clock(&close["blockHeight"])?;
    let _: u64 = number(&close["receiptReference"]["logIndex"])?;
    for (value, size) in [(&close["callerAddress"], 20), (&close["transactionHash"], 32), (&close["blockHash"], 32)] {
        check(is_hex(value, size), "SUBMISSION_CLOSE_LIFECYCLE_MISMATCH")?;
    }
    let frozen = clock(&chain["frozenBlock"])?;
    check(close_height <= frozen
        && close["seasonId"] == season["seasonId"]
        && close["submissionDeadline"] == config["submissionDeadline"]
        && close["transactionHash"].is_string()
        && close["transactionHash"] == close["receiptReference"]["transactionHash"]
        && close["previousState"] == "REGISTRATION_OPEN"
        && close["resultingState"] == "SUBMISSIONS_CLOSED", "SUBMISSION_CLOSE_LIFECYCLE_MISMATCH")?;
    for row in rows(&chain["registrations"])? {
        check(clock(&row["blockNumber"])? <= close_height, "SUBMISSION_CLOSE_LIFECYCLE_MISMATCH")?;
    }
    for row in rows(&chain["submissions"])? {
        check(clock(&row["blockNumber"])? <= close_height, "SUBMISSION_CLOSE_LIFECYCLE_MISMATCH")?;
    }
    let target = clock(&season["targetBlock"])?;
    check(target == frozen + clock(&config["targetDistanceBlocks"])?, "WRONG_TARGET_BLOCK")?;
    let seeded = clock(&chain["seedFinalizedBlock"])?;
    check(seeded > target && seeded - target <= 256, "SEED_FINALIZATION_WINDOW")?;
    let depth = clock(&config["confirmDepth"])?;
    let qualification_start = clock(&chain["qualificationStartedBlock"])?;
    let qualification_time = clock(&chain["qualificationStartedAt"])?;
    check(qualification_start >= seeded + depth, "SEED_CONFIRMATION_DEPTH")?;
    check(qualification_time >= close_time, "SUBMISSION_CLOSE_LIFECYCLE_MISMATCH")?;
    let qualification_expiry = qualification_time + clock(&config["qualificationDuration"])?;
    if cancellation["reason"] == "STAGE_TIMEOUT" {
        let expiry = match string(&cancellation["previousState"])? {
            "QUALIFICATION" => qualification_expiry,
            "FINAL" => clock(&chain["finalStartedAt"])? + clock(&config["finalDuration"])?,
            _ => return Err("STAGE_TIMEOUT_LIFECYCLE"),
        };
        check(clock(&cancellation["timestamp"])? > expiry, "STAGE_DEADLINE_NOT_PASSED")?;
    }
    if !qualification.is_null() {
        check(clock(&qualification["committedAt"])? <= qualification_expiry
            && clock(&qualification["committedAt"])? >= qualification_time
            && clock(&qualification["blockNumber"])? >= qualification_start, "QUALIFICATION_COMMITMENT_WINDOW")?;
    }
    if !final_start.is_null() {
        check(clock(final_start)? >= clock(&qualification["blockNumber"])? + depth,
            "QUALIFICATION_CONFIRMATION_DEPTH")?;
        let final_time = clock(&chain["finalStartedAt"])?;
        check(final_time >= clock(&qualification["committedAt"])?, "FINAL_START_ORDER")?;
        if !results.is_null() {
            let result_time = clock(&results["committedAt"])?;
            check((final_time..=final_time + clock(&config["finalDuration"])?).contains(&result_time)
                && clock(&results["blockNumber"])? >= clock(final_start)?, "FINAL_COMMITMENT_WINDOW")?;
            if !chain["finalizedAt"].is_null() {
                check(clock(&chain["finalizedAt"])? >= result_time + clock(&config["challengeWindow"])?,
                    "CHALLENGE_WINDOW_NOT_ELAPSED")?;
                check(clock(&chain["finalizedBlock"])? >= clock(&results["blockNumber"])? + depth,
                    "RESULTS_CONFIRMATION_DEPTH")?;
            }
        }
    }
    for row in rows(&chain["invalidityEvents"])? {
        check(!results.is_null() && row["seasonId"] == season["seasonId"]
            && row["resultManifestSha256"] == results["resultManifestSha256"]
            && is_hex(&row["evidenceSha256"], 32)
            && clock(&row["blockNumber"])? >= clock(&results["blockNumber"])?
            && clock(&row["timestamp"])? >= clock(&results["committedAt"])?, "INVALIDITY_LIFECYCLE")?;
    }
    Ok(())
}

fn clock(value: &Value) -> Result<u128> {
    number::<u64>(value).map(u128::from)
}

fn is_hex(value: &Value, size: usize) -> bool {
    value.as_str().is_some_and(|text| text.len() == size * 2
        && text.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)))
}
