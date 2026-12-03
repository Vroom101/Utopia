//! Deterministic DEVELOPMENT test Agent. Exercises transitions with a fixed script.

use std::io::{self, BufRead, Write};

const BUILD: &str = r#"{"type":"build","role":"Trader"}"#;
const STORE: &str = r#"{"type":"open_retail_store","siteId":"0","askMgc":"20000","stockTargetQty":"1"}"#;
const ONLINE: &str = r#"{"type":"configure_sales","outlet":{"channel":"ONLINE"},"askMgc":"100000","stockTargetQty":"30"}"#;
const PART: &str = r#"{"type":"swap","pool":"PART","direction":"buy","amountIn":"750000","minOut":"1"}"#;
const ONLINE_PART: &str = r#"{"type":"swap","pool":"PART","direction":"buy","amountIn":"1000000","minOut":"1"}"#;
const RAW: &str = r#"{"type":"swap","pool":"RAW","direction":"buy","amountIn":"500000","minOut":"1"}"#;
const RAW_LAST: &str = r#"{"type":"swap","pool":"RAW","direction":"buy","amountIn":"400000","minOut":"1"}"#;
const ONE_GOOD: &str = r#"{"type":"produce","role":"Trader","qty":"1"}"#;
const EIGHT_GOODS: &str = r#"{"type":"produce","role":"Trader","qty":"8"}"#;

fn intents(tier: u8, seat: usize, turn: u16) -> Vec<&'static str> {
    match (tier, seat, turn) {
        (0, 0, 1) => vec![BUILD, STORE, PART],
        (0, 0, 2) => vec![STORE, ONE_GOOD],
        (0, 0, 3..=10) => vec![ONE_GOOD],
        (1, 0, 1) => vec![BUILD, ONLINE, ONLINE_PART],
        (1, 0, 2..=58) if turn % 2 == 1 => vec![ONLINE_PART, EIGHT_GOODS],
        (1, 0, 2..=58) => vec![EIGHT_GOODS],
        // A second outlet supplies the late wallet probe from a stockpile
        // assembled before listing. Both online outlets use the same ask.
        (1, 2, 49) => vec![BUILD, ONLINE_PART, ONLINE_PART],
        (1, 2, 50..=51) => vec![ONLINE_PART, ONLINE_PART, EIGHT_GOODS],
        (1, 2, 52) => vec![ONLINE_PART, EIGHT_GOODS],
        (1, 2, 53..=54) => vec![EIGHT_GOODS],
        (1, 2, 59) => vec![ONLINE],
        (2, 0, 1) => vec![BUILD, RAW, RAW],
        (2, 0, 2..=6) => vec![RAW, RAW, RAW],
        (2, 0, 7) => vec![RAW, RAW_LAST],
        _ => Vec::new(),
    }
}

pub fn frames(tier: u8, seat: usize, turn: u16) -> Vec<String> {
    let wait = |id, claimed_turn| {
        format!(r#"{{"schemaVersion":"0.9","type":"WAIT","id":"{id}","turn":"{claimed_turn}"}}"#)
    };
    if (tier, seat, turn) == (2, 1, 4) {
        return (1..=3).map(|id| wait(id, 60)).collect();
    }
    let mut frames: Vec<_> = intents(tier, seat, turn)
        .into_iter()
        .enumerate()
        .map(|(index, intent)| {
            let id = index + 1;
            format!(r#"{{"schemaVersion":"0.9","type":"INTENT","id":"{id}","turn":"{turn}","intent":{intent}}}"#)
        })
        .collect();
    frames.push(wait(frames.len() + 1, turn));
    frames
}

// The trusted host's canonical INIT and OBSERVATION envelopes encode these
// fields as decimal strings. The script only needs these three coordinates.
#[allow(dead_code)]
fn coordinate<T: std::str::FromStr>(line: &str, key: &str) -> T {
    let (_, tail) = line.split_once(&format!("\"{key}\":\"")).unwrap();
    tail.split_once('"').unwrap().0.parse().ok().unwrap()
}

#[allow(dead_code)]
pub(crate) fn main() -> io::Result<()> {
    let mut input = io::stdin().lock().lines();
    let mut output = io::stdout().lock();
    let init = input.next().unwrap()?;
    let tier = coordinate(&init, "tierId");
    let seat = coordinate(&init, "seatId");
    for line in input {
        let line = line?;
        if !line.contains(r#""type":"OBSERVATION""#) {
            continue;
        }
        for frame in frames(tier, seat, coordinate(&line, "turn")) {
            writeln!(output, "{frame}")?;
        }
        output.flush()?;
    }
    Ok(())
}
