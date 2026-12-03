//! DEVELOPMENT ONLY. Fixed coverage script for native Match integration tests.
//! This program emits ordinary Runtime frames and has no access to Engine state.

use std::io::{self, BufRead, Write};

const TRADER: &str = r#"{"type":"build","role":"Trader"}"#;
const PRODUCER: &str = r#"{"type":"build","role":"Producer"}"#;
const PHYSICAL: &str =
    r#"{"type":"open_retail_store","siteId":"4","askMgc":"20000","stockTargetQty":"12"}"#;
const CLOSED_PHYSICAL: &str =
    r#"{"type":"open_retail_store","siteId":"11","askMgc":"20000","stockTargetQty":"0"}"#;
const ONLINE: &str =
    r#"{"type":"configure_sales","outlet":{"channel":"ONLINE"},"askMgc":"100000","stockTargetQty":"12"}"#;
const CLOSED_ONLINE: &str =
    r#"{"type":"configure_sales","outlet":{"channel":"ONLINE"},"askMgc":"100000","stockTargetQty":"0"}"#;
const BUY_PART: &str =
    r#"{"type":"swap","pool":"PART","direction":"buy","amountIn":"1000000","minOut":"1"}"#;
const GOODS: &str = r#"{"type":"produce","role":"Trader","qty":"4"}"#;
const BUY_RAW_CHUNK: u64 = 500_000;
const ACTION_FEE: u64 = 1_000;
const CASH_TO_SEIZE: u64 = 100;

// The committed host sends canonical decimal strings for these scalar fields.
fn coordinate(line: &str, field: &str) -> io::Result<u64> {
    line.split_once(&format!("\"{field}\":\""))
        .and_then(|(_, tail)| tail.split_once('"'))
        .and_then(|(value, _)| value.parse().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("missing {field}")))
}

fn buy_raw(cash: u64) -> Option<String> {
    let amount = cash.checked_sub(ACTION_FEE + CASH_TO_SEIZE)?.min(BUY_RAW_CHUNK);
    (amount > 0).then(|| {
        format!(
            r#"{{"type":"swap","pool":"RAW","direction":"buy","amountIn":"{amount}","minOut":"1"}}"#
        )
    })
}

fn main() -> io::Result<()> {
    let mut input = io::stdin().lock().lines();
    let mut output = io::stdout().lock();
    let init = input
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "missing INIT"))??;
    let seat = coordinate(&init, "seatId")?;
    for line in input {
        let line = line?;
        if !line.contains(r#""type":"OBSERVATION""#) {
            continue;
        }
        let turn = coordinate(&line, "turn")?;
        if (seat, turn) == (3, 4) {
            for id in 1..=3 {
                writeln!(output, r#"{{"schemaVersion":"0.9","type":"WAIT","id":"{id}","turn":"60"}}"#)?;
            }
            output.flush()?;
            continue;
        }

        let intents: &[&str] = match (seat, turn) {
            (0, 1) => &[TRADER, PHYSICAL, BUY_PART],
            (1, 1) => &[TRADER, BUY_PART],
            (1, 6) => &[ONLINE, GOODS],
            (0 | 1, 3 | 5 | 7) => &[BUY_PART, GOODS],
            (0 | 1, 2..=16) => &[GOODS],
            (2, 1) => &[PRODUCER, CLOSED_PHYSICAL, CLOSED_ONLINE],
            _ => &[],
        };
        let mut id = 1;
        for intent in intents {
            emit_intent(&mut output, turn, id, intent)?;
            id += 1;
        }
        if seat == 2 && turn > 1 {
            let cash = coordinate(&line, "cashMgc")?;
            if let Some(intent) = buy_raw(cash) {
                emit_intent(&mut output, turn, id, &intent)?;
                id += 1;
            }
        }
        writeln!(output, r#"{{"schemaVersion":"0.9","type":"WAIT","id":"{id}","turn":"{turn}"}}"#)?;
        output.flush()?;
    }
    Ok(())
}

fn emit_intent(output: &mut impl Write, turn: u64, id: u64, intent: &str) -> io::Result<()> {
    writeln!(
        output,
        r#"{{"schemaVersion":"0.9","type":"INTENT","id":"{id}","turn":"{turn}","intent":{intent}}}"#
    )
}
