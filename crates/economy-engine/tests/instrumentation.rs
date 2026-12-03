//! A5 instrumentation: synthetic behavioural tests with hand-computed expectations.
use economy_engine::instrumentation::*;

fn s(x: &str) -> String {
    x.to_string()
}

fn design(lineup: [&str; 6], tiers: &[&str], seeds: &[&str]) -> Design {
    Design {
        lineup: lineup.iter().map(|x| s(x)).collect(),
        tiers: tiers.iter().map(|x| s(x)).collect(),
        seeds: seeds.iter().map(|x| s(x)).collect(),
    }
}

/// Full rotation set; `profit(policy, absolute_seat)` gives the synthetic mGC profit.
fn rotated(lineup: [&str; 6], tier: &str, seed: &str, profit: &dyn Fn(&str, usize) -> i64) -> Vec<MatchRow> {
    (0..6u8)
        .map(|rotation| MatchRow {
            seed: s(seed),
            tier: s(tier),
            rotation,
            seats: (0..6usize)
                .map(|seat| {
                    let policy = lineup[(seat + 6 - rotation as usize) % 6];
                    SeatResult { seat: seat as u8, policy: s(policy), profit_mgc: profit(policy, seat) }
                })
                .collect(),
        })
        .collect()
}

fn ratio(n: i128, d: i128) -> Ratio {
    Ratio { num: n, den: d }
}

#[test]
fn retail_policy_seat_bias_is_not_pooled() {
    let lineup = ["A", "B", "Idle", "Idle", "Idle", "Idle"];
    let rows = rotated(lineup, "Standard", "dev-seed-1", &|p, seat| match (p, seat) {
        ("A", 0) => 240_000,
        ("B", 0) => -240_000,
        _ => 0,
    });
    let report = seat_bias(&rows, &design(lineup, &["Standard"], &["dev-seed-1"]));
    // A: overall mean 240000/6 = 40000, Seat 0 deviation +200000; B: -200000. Pooling would give 0.
    assert_eq!(report.status, Status::Fail);
    assert_eq!(report.statistic_mgc, Some(ratio(200_000, 1)));
    let a = report.cells.iter().find(|c| c.policy == "A").unwrap();
    let b = report.cells.iter().find(|c| c.policy == "B").unwrap();
    assert_eq!(a.seats[0].deviation_mgc, ratio(200_000, 1));
    assert_eq!(b.seats[0].deviation_mgc, ratio(-200_000, 1));
    assert_eq!(a.worst_seat, 0);
}

#[test]
fn retail_seat_bias_threshold_is_exact_in_mgc() {
    let lineup = ["A"; 6];
    // Seat 0 mean -L, others 0: overall -L/6, deviation at Seat 0 = -5L/6.
    for (loss, status, num, den) in [(180_000i64, Status::Pass, 150_000i128, 1i128), (180_001, Status::Fail, 900_005, 6)] {
        let rows = rotated(lineup, "Standard", "dev-seed-1", &|_, seat| if seat == 0 { -loss } else { 0 });
        let report = seat_bias(&rows, &design(lineup, &["Standard"], &["dev-seed-1"]));
        assert_eq!(report.status, status, "loss {loss}");
        assert_eq!(report.statistic_mgc, Some(ratio(num, den)));
        assert_eq!(report.cells[0].seats[0].deviation_mgc, ratio(-num, den));
        assert_eq!(report.cells[0].seats[0].observations, 6);
    }
}

#[test]
fn retail_seat_bias_missing_or_incomplete_data_is_never_pass() {
    let lineup = ["A"; 6];
    let d = design(lineup, &["Standard"], &["dev-seed-1"]);
    let full = rotated(lineup, "Standard", "dev-seed-1", &|_, _| 0);
    assert_eq!(seat_bias(&full, &d).status, Status::Pass); // control: complete zero data passes
    let assert_insufficient = |rows: &[MatchRow], d: &Design, what: &str| {
        let r = seat_bias(rows, d);
        assert_eq!(r.status, Status::InsufficientData, "{what}");
        assert_eq!(r.statistic_mgc, None, "{what}");
        assert!(r.issue.is_some() && r.cells.is_empty(), "{what}");
    };
    assert_insufficient(&[], &d, "no rows");
    assert_insufficient(&full[1..], &d, "missing rotation 0");
    assert_insufficient(&full[..5], &d, "missing rotation 5");
    assert_insufficient(&full, &design(lineup, &["Standard"], &["dev-seed-1", "dev-seed-2"]), "absent seed");
    assert_insufficient(&full, &design(lineup, &["Standard", "Expanded"], &["dev-seed-1"]), "absent Tier");
    let mut dup = full.clone();
    dup.push(full[0].clone());
    assert_insufficient(&dup, &d, "duplicate Match");
    let mut short = full.clone();
    short[2].seats.pop();
    assert_insufficient(&short, &d, "missing Seat");
    let mut repeated = full.clone();
    repeated[2].seats[5].seat = 4;
    assert_insufficient(&repeated, &d, "repeated Seat");
    let mut swapped = full.clone();
    swapped[3].seats[0].policy = s("B");
    assert_insufficient(&swapped, &d, "unexpected policy");
    assert_insufficient(&full, &design(["B"; 6], &["Standard"], &["dev-seed-1"]), "wrong lineup");
    let mut stray = full.clone();
    stray[0].tier = s("Expanded");
    assert_insufficient(&stray, &d, "undeclared Tier row");
}

#[test]
fn retail_seat_bias_tiers_and_policy_multiplicity_do_not_pool() {
    let lineup = ["A", "Idle", "Idle", "Idle", "Idle", "Idle"];
    let mut rows = rotated(lineup, "Standard", "dev-seed-1", &|p, seat| if p == "A" && seat == 0 { 240_000 } else { 0 });
    rows.extend(rotated(lineup, "Expanded", "dev-seed-1", &|p, seat| if p == "A" && seat == 0 { -240_000 } else { 0 }));
    let report = seat_bias(&rows, &design(lineup, &["Standard", "Expanded"], &["dev-seed-1"]));
    assert_eq!(report.status, Status::Fail);
    let cell = |tier: &str, policy: &str| report.cells.iter().find(|c| c.tier == tier && c.policy == policy).unwrap();
    assert_eq!(cell("Standard", "A").seats[0].deviation_mgc, ratio(200_000, 1));
    assert_eq!(cell("Expanded", "A").seats[0].deviation_mgc, ratio(-200_000, 1));
    let idle = cell("Expanded", "Idle");
    assert_eq!((idle.statistic_mgc, idle.status), (ratio(0, 1), Status::Pass));
    assert_eq!(idle.seats[0].observations, 5);
    assert_eq!(cell("Expanded", "A").seats[0].observations, 1);
    assert_eq!(report.cells.len(), 4);
}

#[test]
fn retail_seat_bias_sums_over_seeds_and_reports_the_worst_cell() {
    let lineup = ["A"; 6];
    // Seat 2 profit +120000 (seed s1) and +60000 (seed s2), other Seats 0.
    let mut rows = rotated(lineup, "Standard", "s1", &|_, seat| if seat == 2 { 120_000 } else { 0 });
    rows.extend(rotated(lineup, "Standard", "s2", &|_, seat| if seat == 2 { 60_000 } else { 0 }));
    let report = seat_bias(&rows, &design(lineup, &["Standard"], &["s1", "s2"]));
    // Seat 2: 12 obs, total 6*120000+6*60000 = 1,080,000, mean 90,000; overall 15,000; deviation 75,000.
    let cell = &report.cells[0];
    assert_eq!(cell.seats[2].mean_mgc, ratio(90_000, 1));
    assert_eq!(cell.overall_mean_mgc, ratio(15_000, 1));
    assert_eq!(cell.statistic_mgc, ratio(75_000, 1));
    assert_eq!((cell.worst_seat, report.status), (2, Status::Pass));
}

#[test]
fn retail_seat_bias_rows_serialize_deterministically() {
    let lineup = ["A"; 6];
    let d = design(lineup, &["Standard"], &["dev-seed-1"]);
    let rows = rotated(lineup, "Standard", "dev-seed-1", &|_, seat| if seat == 0 { -180_000 } else { 0 });
    let mut shuffled = rows.clone();
    shuffled.reverse();
    for m in &mut shuffled {
        m.seats.reverse();
    }
    let first = serialize_match_rows(&rows);
    assert_eq!(first, serialize_match_rows(&shuffled));
    let lines: Vec<&str> = first.lines().collect();
    assert_eq!(lines.len(), 6);
    assert_eq!(
        lines[0],
        r#"{"kind":"match","seed":"dev-seed-1","tier":"Standard","rotation":0,"seats":[{"seat":0,"policy":"A","profitMgc":-180000},{"seat":1,"policy":"A","profitMgc":0},{"seat":2,"policy":"A","profitMgc":0},{"seat":3,"policy":"A","profitMgc":0},{"seat":4,"policy":"A","profitMgc":0},{"seat":5,"policy":"A","profitMgc":0}]}"#
    );
    let report = seat_bias(&rows, &d);
    let policy_rows = serialize_policy_seat_rows(&report);
    assert_eq!(policy_rows, serialize_policy_seat_rows(&seat_bias(&shuffled, &d)));
    let plines: Vec<&str> = policy_rows.lines().collect();
    assert_eq!(plines.len(), 6);
    assert_eq!(
        plines[0],
        r#"{"kind":"policySeat","tier":"Standard","policy":"A","seat":0,"observations":6,"totalMgc":-1080000,"meanMgc":"-180000/1","deviationMgc":"-150000/1","cellStatisticMgc":"150000/1","status":"PASS"}"#
    );
    assert!(plines[1].contains(r#""seat":1,"observations":6,"totalMgc":0,"meanMgc":"0/1","deviationMgc":"30000/1""#));
    // Insufficient data serializes an explicit, non-PASS row.
    let bad = serialize_policy_seat_rows(&seat_bias(&rows[1..], &d));
    assert!(bad.starts_with(r#"{"kind":"insufficientData","status":"INSUFFICIENT_DATA","issue":"#));
    assert!(!bad.contains("PASS"));
}
