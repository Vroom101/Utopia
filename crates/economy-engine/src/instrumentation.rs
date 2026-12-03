//! A5 calibration instrumentation: per-policy, per-Tier Seat deviation.
//! Pure measurement; it never touches Engine transitions.

pub const SEATS: usize = 6;
pub const SEAT_TOLERANCE_MGC: i128 = 150_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatResult {
    pub seat: u8,
    pub policy: String,
    pub profit_mgc: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchRow {
    pub seed: String,
    pub tier: String,
    pub rotation: u8,
    pub seats: Vec<SeatResult>,
}

/// Required design. The policy at Seat `s` in rotation `r` is `lineup[(s - r) mod 6]`.
#[derive(Clone, Debug)]
pub struct Design {
    pub lineup: Vec<String>,
    pub tiers: Vec<String>,
    pub seeds: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Pass,
    Fail,
    InsufficientData,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Pass => "PASS",
            Status::Fail => "FAIL",
            Status::InsufficientData => "INSUFFICIENT_DATA",
        }
    }
}

/// Exact reduced rational in mGC; the denominator is always positive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ratio {
    pub num: i128,
    pub den: i128,
}

impl Ratio {
    fn new(num: i128, den: i128) -> Self {
        let g = gcd(num.unsigned_abs(), den.unsigned_abs()).max(1) as i128;
        Ratio { num: num / g, den: den / g }
    }

    fn abs(self) -> Self {
        Ratio { num: self.num.abs(), den: self.den }
    }

    fn exceeds_tolerance(self) -> bool {
        self.num.abs() > SEAT_TOLERANCE_MGC * self.den
    }

    fn greater(self, other: Ratio) -> bool {
        self.num * other.den > other.num * self.den
    }
}

fn gcd(a: u128, b: u128) -> u128 {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatStat {
    pub seat: u8,
    pub observations: u64,
    pub total_mgc: i128,
    pub mean_mgc: Ratio,
    pub deviation_mgc: Ratio,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyTierCell {
    pub tier: String,
    pub policy: String,
    pub seats: Vec<SeatStat>,
    pub overall_mean_mgc: Ratio,
    pub statistic_mgc: Ratio,
    pub worst_seat: u8,
    pub status: Status,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatBiasReport {
    pub status: Status,
    pub statistic_mgc: Option<Ratio>,
    pub issue: Option<String>,
    pub cells: Vec<PolicyTierCell>,
}

fn insufficient(issue: impl Into<String>) -> SeatBiasReport {
    SeatBiasReport { status: Status::InsufficientData, statistic_mgc: None, issue: Some(issue.into()), cells: vec![] }
}

pub fn seat_bias(rows: &[MatchRow], design: &Design) -> SeatBiasReport {
    use std::collections::{BTreeMap, BTreeSet};
    if design.lineup.len() != SEATS || design.tiers.is_empty() || design.seeds.is_empty() || rows.is_empty() {
        return insufficient("empty or invalid design or no Match rows");
    }
    let mut seen = BTreeSet::new();
    // (tier, policy, seat) -> (observations, total)
    let mut acc: BTreeMap<(String, String, u8), (u64, i128)> = BTreeMap::new();
    for row in rows {
        let key = (row.seed.clone(), row.tier.clone(), row.rotation);
        if !design.seeds.contains(&row.seed) || !design.tiers.contains(&row.tier) || row.rotation as usize >= SEATS {
            return insufficient(format!("unexpected Match {key:?}"));
        }
        if !seen.insert(key.clone()) {
            return insufficient(format!("duplicate Match {key:?}"));
        }
        let mut ids: Vec<u8> = row.seats.iter().map(|s| s.seat).collect();
        ids.sort_unstable();
        if ids != (0..SEATS as u8).collect::<Vec<_>>() {
            return insufficient(format!("missing or repeated Seat in {key:?}"));
        }
        for s in &row.seats {
            let expected = &design.lineup[(s.seat as usize + SEATS - row.rotation as usize) % SEATS];
            if &s.policy != expected {
                return insufficient(format!("unexpected policy {} at Seat {} in {key:?}", s.policy, s.seat));
            }
            let entry = acc.entry((row.tier.clone(), s.policy.clone(), s.seat)).or_default();
            entry.0 += 1;
            entry.1 += s.profit_mgc as i128;
        }
    }
    for seed in &design.seeds {
        for tier in &design.tiers {
            for rotation in 0..SEATS as u8 {
                if !seen.contains(&(seed.clone(), tier.clone(), rotation)) {
                    return insufficient(format!("missing Scenario/Tier/rotation {:?}", (seed, tier, rotation)));
                }
            }
        }
    }
    let mut cells = Vec::new();
    let policies: BTreeSet<&String> = design.lineup.iter().collect();
    for tier in &design.tiers {
        for policy in &policies {
            let multiplicity = design.lineup.iter().filter(|p| p == policy).count() as u64;
            let expected_obs = multiplicity * design.seeds.len() as u64;
            let mut stats = Vec::new();
            for seat in 0..SEATS as u8 {
                let (n, total) = acc.get(&(tier.clone(), (*policy).clone(), seat)).copied().unwrap_or_default();
                if n != expected_obs {
                    return insufficient(format!("unequal observations for {policy}, {tier}, Seat {seat}"));
                }
                stats.push((seat, n, total));
            }
            let n = expected_obs as i128;
            let sum: i128 = stats.iter().map(|s| s.2).sum();
            let overall = Ratio::new(sum, SEATS as i128 * n);
            let seats: Vec<SeatStat> = stats
                .iter()
                .map(|&(seat, obs, total)| SeatStat {
                    seat,
                    observations: obs,
                    total_mgc: total,
                    mean_mgc: Ratio::new(total, n),
                    deviation_mgc: Ratio::new(SEATS as i128 * total - sum, SEATS as i128 * n),
                })
                .collect();
            let mut worst = 0usize;
            for i in 1..SEATS {
                if seats[i].deviation_mgc.abs().greater(seats[worst].deviation_mgc.abs()) {
                    worst = i;
                }
            }
            let statistic = seats[worst].deviation_mgc.abs();
            let status = if statistic.exceeds_tolerance() { Status::Fail } else { Status::Pass };
            cells.push(PolicyTierCell {
                tier: tier.clone(),
                policy: (*policy).clone(),
                seats,
                overall_mean_mgc: overall,
                statistic_mgc: statistic,
                worst_seat: worst as u8,
                status,
            });
        }
    }
    let mut max = cells[0].statistic_mgc;
    for c in &cells {
        if c.statistic_mgc.greater(max) {
            max = c.statistic_mgc;
        }
    }
    let status = if max.exceeds_tolerance() { Status::Fail } else { Status::Pass };
    SeatBiasReport { status, statistic_mgc: Some(max), issue: None, cells }
}

fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn ratio_text(r: Ratio) -> String {
    quote(&format!("{}/{}", r.num, r.den))
}

/// One JSON line per Match, sorted by (seed, tier, rotation) with Seats ascending.
pub fn serialize_match_rows(rows: &[MatchRow]) -> String {
    let mut sorted: Vec<&MatchRow> = rows.iter().collect();
    sorted.sort_by(|a, b| (&a.seed, &a.tier, a.rotation).cmp(&(&b.seed, &b.tier, b.rotation)));
    let mut out = String::new();
    for row in sorted {
        let mut seats: Vec<&SeatResult> = row.seats.iter().collect();
        seats.sort_by_key(|s| s.seat);
        let seats: Vec<String> = seats
            .iter()
            .map(|s| format!("{{\"seat\":{},\"policy\":{},\"profitMgc\":{}}}", s.seat, quote(&s.policy), s.profit_mgc))
            .collect();
        out.push_str(&format!(
            "{{\"kind\":\"match\",\"seed\":{},\"tier\":{},\"rotation\":{},\"seats\":[{}]}}\n",
            quote(&row.seed),
            quote(&row.tier),
            row.rotation,
            seats.join(",")
        ));
    }
    out
}

/// One JSON line per (Tier, policy, Seat); an insufficient report yields one explicit non-PASS line.
pub fn serialize_policy_seat_rows(report: &SeatBiasReport) -> String {
    if report.status == Status::InsufficientData {
        let issue = report.issue.as_deref().unwrap_or("insufficient data");
        return format!("{{\"kind\":\"insufficientData\",\"status\":\"INSUFFICIENT_DATA\",\"issue\":{}}}\n", quote(issue));
    }
    let mut out = String::new();
    for cell in &report.cells {
        for seat in &cell.seats {
            out.push_str(&format!(
                "{{\"kind\":\"policySeat\",\"tier\":{},\"policy\":{},\"seat\":{},\"observations\":{},\"totalMgc\":{},\"meanMgc\":{},\"deviationMgc\":{},\"cellStatisticMgc\":{},\"status\":{}}}\n",
                quote(&cell.tier),
                quote(&cell.policy),
                seat.seat,
                seat.observations,
                seat.total_mgc,
                ratio_text(seat.mean_mgc),
                ratio_text(seat.deviation_mgc),
                ratio_text(cell.statistic_mgc),
                quote(cell.status.label())
            ));
        }
    }
    out
}
