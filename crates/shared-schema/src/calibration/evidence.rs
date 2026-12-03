use std::collections::BTreeMap;

use serde_json::Value;

use super::{Matches, array, baseline, field};
use crate::{Result, error, unsigned};

type Key<'a> = (&'a str, &'a str, &'a str);
type Stats<'a> = BTreeMap<Key<'a>, Totals>;

#[derive(Default)]
struct Totals {
    profit: i128,
    profit_by_seat: [i128; 6],
    count: i128,
    credit: u128,
}

pub(super) fn validate(report: &Value, ruleset: &Value, matches: &Matches<'_>) -> Result<()> {
    let starting_cash = signed(&ruleset["match"]["startingCashMgc"], "startingCashMgc")?;
    let adaptive_f = baseline(report, "ADAPTIVE_F");
    let idle = baseline(report, "IDLE").expect("validated suite Baselines");
    let mut stats = Stats::new();
    let mut forecast_rows_present = false;
    for ((stage, _), calibration_match) in matches {
        let mut profits = Vec::new();
        let mut forecast_match = false;
        for (seat, row) in &calibration_match.seats {
            let profit = signed(&row["profitMgc"], "profitMgc")?;
            let artifact = field(row, "artifactSha256")?;
            check_ratio(&row["return"], scale(profit, 100)?, starting_cash, "perMatchReturns.return")?;
            forecast_match |= adaptive_f == Some(artifact);
            profits.push((unsigned(&Value::from(*seat), "seat")? as usize, artifact, profit));
        }
        if forecast_match {
            forecast_rows_present = true;
            continue;
        }
        let best = profits.iter().map(|(_, _, profit)| *profit).max().expect("validated Match Seats");
        let winning_credit = 60 / profits.iter().filter(|(_, _, profit)| *profit == best).count() as u128;
        for (seat, artifact, profit) in profits {
            let total = stats.entry((stage, calibration_match.tier, artifact)).or_default();
            total.profit = add(total.profit, profit)?;
            total.profit_by_seat[seat] = add(total.profit_by_seat[seat], profit)?;
            total.count += 1;
            if profit == best {
                total.credit += winning_credit;
            }
        }
    }
    if ruleset["forecastEnabled"] == true && !forecast_rows_present {
        return Err(error("CALIBRATION_EVIDENCE", "forecast value requires development Match returns for AdaptiveF"));
    }
    validate_measurements(report, &stats, starting_cash)?;
    validate_treasury_coverage(report, matches)?;
    validate_thresholds(&stats, idle)
}

fn validate_treasury_coverage(report: &Value, matches: &Matches<'_>) -> Result<()> {
    let mut remaining: BTreeMap<_, _> = matches.iter().map(|(key, entry)| (*key, entry)).collect();
    for row in array(report, "treasuryDepletion")? {
        let key = (field(row, "stage")?, field(row, "matchIndex")?);
        let entry = remaining.remove(&key).ok_or_else(|| {
            error("CALIBRATION_EVIDENCE", "treasuryDepletion contains a duplicate or unknown Match")
        })?;
        if row["tierId"] != entry.tier || row["scenarioIndex"] != entry.scenario {
            return Err(error("CALIBRATION_EVIDENCE", "treasuryDepletion disagrees with the Match Tier or Scenario"));
        }
    }
    if !remaining.is_empty() {
        return Err(error("CALIBRATION_EVIDENCE", "treasuryDepletion coverage is incomplete"));
    }
    Ok(())
}

fn validate_measurements(report: &Value, stats: &Stats<'_>, starting_cash: i128) -> Result<()> {
    let mut means = measurements(report, "meanReturnByTier", false)?;
    let mut credits = measurements(report, "firstPlaceCredit", false)?;
    let mut deviations = measurements(report, "seatBiasMeasurements", true)?;
    for (key, total) in stats {
        let mean = take(&mut means, (*key, ""), "meanReturnByTier")?;
        check_ratio(&mean["meanReturn"], scale(total.profit, 100)?, scale(starting_cash, total.count)?, "meanReturnByTier")?;

        let credit = take(&mut credits, (*key, ""), "firstPlaceCredit")?;
        if unsigned(&credit["credit"], "credit")? != total.credit
            || unsigned(&credit["matchCount"], "matchCount")? != total.count as u128
        {
            return Err(error("CALIBRATION_EVIDENCE", "firstPlaceCredit contradicts Match returns"));
        }

        for (index, seat) in ["0", "1", "2", "3", "4", "5"].into_iter().enumerate() {
            let deviation = take(&mut deviations, (*key, seat), "seatBiasMeasurements")?;
            check_ratio(&deviation["deviationMgc"], seat_deviation(total, index)?, total.count, "seatBiasMeasurements")?;
        }
    }
    for (name, rows) in [("meanReturnByTier", means), ("firstPlaceCredit", credits), ("seatBiasMeasurements", deviations)] {
        if !rows.is_empty() {
            return Err(error("CALIBRATION_EVIDENCE", format!("{name} includes rows outside the ordinary suite")));
        }
    }
    Ok(())
}

type Measurements<'a> = BTreeMap<(Key<'a>, &'a str), &'a Value>;

fn measurements<'a>(report: &'a Value, name: &str, by_seat: bool) -> Result<Measurements<'a>> {
    let mut rows = Measurements::new();
    for row in array(report, name)? {
        let key = (field(row, "stage")?, field(row, "tierId")?, field(row, "artifactSha256")?);
        let seat = if by_seat { field(row, "seat")? } else { "" };
        if rows.insert((key, seat), row).is_some() {
            return Err(error("CALIBRATION_EVIDENCE", format!("{name} contains duplicate measurements")));
        }
    }
    Ok(rows)
}

fn take<'a>(rows: &mut Measurements<'a>, key: (Key<'a>, &'a str), name: &str) -> Result<&'a Value> {
    rows.remove(&key).ok_or_else(|| error("CALIBRATION_EVIDENCE", format!("{name} coverage is incomplete at {key:?}")))
}

fn validate_thresholds(stats: &Stats<'_>, idle: &str) -> Result<()> {
    // Section 8 uses the held-out suite to decide acceptance. The report lacks
    // BuyAndHold's identity, so these counts are upper bounds for active Baselines.
    for tier in ["0", "1", "2"] {
        let heldout = stats.iter().filter(|((stage, id, _), _)| *stage == "3" && *id == tier);
        let active_candidates = heldout.clone().filter(|((_, _, artifact), _)| *artifact != idle);
        if active_candidates.clone().filter(|(_, total)| total.profit > 0).count() < 2 {
            return Err(failed("positive mean return", tier));
        }
        if active_candidates.filter(|(_, total)| total.credit * 4 >= 60 * total.count as u128).count() < 2 {
            return Err(failed("minimum first-place credit", tier));
        }
        if heldout.clone().any(|(_, total)| total.credit * 5 > 3 * 60 * total.count as u128) {
            return Err(failed("maximum first-place credit", tier));
        }
    }
    for ((_, tier, _), total) in stats {
        for seat in 0..6 {
            if seat_deviation(total, seat)?.unsigned_abs() > 150_000 * total.count as u128 {
                return Err(failed("seat bias", tier));
            }
        }
    }
    // Identically sized Tier and Seat samples make the aggregate Seat deviation
    // an average of the per-Tier deviations.
    let mut stage_profit = BTreeMap::<_, i128>::new();
    for ((stage, _, artifact), total) in stats {
        let aggregate = stage_profit.entry((*stage, *artifact)).or_default();
        *aggregate = add(*aggregate, total.profit)?;
    }
    let heldout: Vec<_> = stage_profit.iter().filter(|((stage, _), _)| *stage == "3").collect();
    let idle_total = stage_profit[&("3", idle)];
    if heldout.iter().filter(|((_, artifact), profit)| *artifact != idle && **profit > idle_total).count() < 3 {
        return Err(failed("business roles beat idle", "aggregate held-out suite"));
    }
    if heldout.iter().filter(|((_, artifact), profit)| *artifact != idle && **profit >= idle_total).count() < 2 {
        return Err(failed("negative controls outside top two", "aggregate held-out suite"));
    }
    Ok(())
}

fn failed(gate: &str, context: &str) -> crate::Error {
    error("CALIBRATION_STATUS", format!("gate {gate:?} claims PASSED but its Match evidence fails the criterion ({context})"))
}

fn seat_deviation(total: &Totals, seat: usize) -> Result<i128> {
    // Rotations make the number of samples per Seat total.count / 6.
    scale(total.profit_by_seat[seat], 6)?.checked_sub(total.profit).ok_or_else(overflow)
}

fn signed(value: &Value, name: &str) -> Result<i128> {
    value.as_str().and_then(|text| {
        let number = text.parse::<i128>().ok()?;
        (number.to_string() == text).then_some(number)
    }).ok_or_else(|| error("SCHEMA", format!("{name} must be a canonical signed decimal string")))
}

fn check_ratio(value: &Value, numerator: i128, denominator: i128, name: &str) -> Result<()> {
    let actual_numerator = signed(&value["numerator"], name)?;
    let actual_denominator = unsigned(&value["denominator"], name)?;
    if denominator <= 0 || actual_denominator == 0
        || reduced(actual_numerator, actual_denominator) != reduced(numerator, denominator as u128)
    {
        return Err(error("CALIBRATION_EVIDENCE", format!("{name} contradicts Match returns or the bound starting cash")));
    }
    Ok(())
}

fn reduced(numerator: i128, denominator: u128) -> (bool, u128, u128) {
    let mut left = numerator.unsigned_abs();
    let mut right = denominator;
    while right != 0 {
        (left, right) = (right, left % right);
    }
    (numerator < 0, numerator.unsigned_abs() / left, denominator / left)
}

fn add(left: i128, right: i128) -> Result<i128> {
    left.checked_add(right).ok_or_else(overflow)
}

fn scale(value: i128, factor: i128) -> Result<i128> {
    value.checked_mul(factor).ok_or_else(overflow)
}

fn overflow() -> crate::Error {
    error("CALIBRATION_EVIDENCE", "calibration arithmetic exceeds the checked i128 range")
}
