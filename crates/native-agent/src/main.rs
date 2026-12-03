use std::io::{self, BufRead, Read, Write};
use std::process::exit;
use std::time::Duration;

use native_agent::{Context, RetailContext, decide, reply_frames};
use serde_json::Value;

fn emit(out: &mut impl Write, frame: &Value) {
    serde_json::to_writer(&mut *out, frame).expect("serialize frame");
    out.write_all(b"\n").and_then(|()| out.flush()).unwrap_or_else(|_| exit(0));
}

fn wait_frame(turn: &str, id: &str) -> Value {
    serde_json::json!({"schemaVersion": "0.8", "type": "WAIT", "id": id, "turn": turn})
}

fn build_flood(turn: &str, intent_count: usize) -> Vec<Value> {
    reply_frames(turn, vec![serde_json::json!({"type": "build", "role": "Producer"}); intent_count])
}

fn emit_padded(out: &mut impl Write, frame: &Value, size: usize) {
    let mut raw = serde_json::to_vec(frame).expect("serialize fault frame");
    raw.resize(size, b' ');
    out.write_all(&raw).and_then(|()| out.write_all(b"\n")).and_then(|()| out.flush()).ok();
}

fn inject_wrong_turn(fault: &str, turn: &str, out: &mut impl Write) -> bool {
    match (fault, turn) {
        ("wrong-turn-earlier", "1") => {
            emit(out, &wait_frame(turn, "17"));
            return true;
        }
        ("wrong-turn-earlier", "2") => {
            for (id, claimed_turn) in [("33", "1"), ("34", turn), ("35", "1")] {
                emit(out, &serde_json::json!({"schemaVersion": "0.8", "type": "ERROR",
                    "turn": claimed_turn, "id": id, "message": "test error"}));
            }
        }
        ("wrong-turn-after-intents" | "wrong-turn-message-limit", "1") => {
            for frame in build_flood(turn, 1) {
                emit(out, &frame);
            }
            return true;
        }
        ("wrong-turn-after-intents", "2") => {
            let frames = build_flood(turn, 3);
            let mut wrong = frames[0].clone();
            wrong["turn"] = Value::from("1");
            emit(out, &wrong);
            emit(out, &frames[0]); // Reuses the wrong-Turn id, but is a valid request in Turn 2.
            emit(out, &frames[0]); // This reuse is a correlation violation in Turn 2.
            emit(out, &wrong); // Wrong Turn and the id of an accepted request.
        }
        ("wrong-turn-byte-limit" | "wrong-turn-match-byte-limit", "1") => {
            let mut frames = build_flood(turn, 5);
            frames[4]["turn"] = Value::from("2");
            for frame in &frames[..4] {
                emit_padded(out, frame, 4096);
            }
            emit_padded(out, &frames[4], 70 * 1024);
        }
        ("wrong-turn-message-limit", "2") => {
            let mut frames = build_flood(turn, 9);
            frames[8]["turn"] = Value::from("1");
            for frame in &frames[..8] {
                emit_padded(out, frame, 2048);
            }
            emit(out, &frames[8]);
        }
        ("wrong-turn-reply-to", "1") => {
            let mut frame = wait_frame("2", "5");
            frame["replyTo"] = Value::from("999");
            emit(out, &frame);
        }
        _ => return false,
    }
    // Stay alive after the terminal frame so the host must kill and reap the child.
    std::thread::sleep(Duration::from_secs(600));
    true
}

/// Deliberate misbehaviour for host tests, enabled only by `AGENTCAPITAL_TEST_FAULT`.
/// Returns true when the Turn has been consumed by the fault.
fn inject_fault(fault: &str, turn: &str, out: &mut impl Write) -> bool {
    match fault {
        "sleep" => {
            std::thread::sleep(Duration::from_secs(600));
            true
        }
        "crash" => exit(3),
        "garbage" => {
            out.write_all(b"not json {\xff\n").and_then(|()| out.flush()).ok();
            true
        }
        "oversize" => {
            out.write_all("a".repeat(5000).as_bytes()).and_then(|()| out.write_all(b"\n")).ok();
            out.flush().ok();
            true
        }
        "partial" => {
            out.write_all(b"{\"schemaVersion\":\"0.8\",\"type\":\"WAIT\"").ok();
            out.flush().ok();
            std::thread::sleep(Duration::from_secs(600));
            true
        }
        "flood" => {
            let chunk = [b'a'; 65536];
            for _ in 0..256 {
                if out.write_all(&chunk).and_then(|()| out.flush()).is_err() {
                    break;
                }
            }
            std::thread::sleep(Duration::from_secs(600));
            true
        }
        "byte-flood" => {
            for frame in build_flood(turn, 5).into_iter().take(5) {
                let mut raw = serde_json::to_vec(&frame).expect("serialize fault frame");
                raw.resize(4096, b' ');
                if out.write_all(&raw).and_then(|()| out.write_all(b"\n")).and_then(|()| out.flush()).is_err() {
                    break;
                }
            }
            true
        }
        "message-flood" if turn == "2" => {
            for frame in build_flood(turn, 8) {
                emit(out, &frame);
            }
            true
        }
        "violation" => {
            let other = if turn == "60" { "59" } else { "60" };
            for id in ["1", "2", "3"] {
                emit(out, &wait_frame(other, id));
            }
            std::thread::sleep(Duration::from_secs(600));
            true
        }
        "phase-violation" => {
            for id in ["17", "18", "19"] {
                emit(out, &serde_json::json!({"schemaVersion": "0.8", "type": "INFO_REQUEST",
                    "turn": turn, "id": id, "tool": "forecast"}));
            }
            true
        }
        "envprobe" => {
            let id = if std::env::var_os("PATH").is_some() { "101" } else { "102" };
            emit(out, &wait_frame(turn, id));
            true
        }
        _ => inject_wrong_turn(fault, turn, out),
    }
}

/// Faults that misbehave on the raw stdin byte stream, before any frame is parsed:
/// `never_read` never touches stdin; `stop_mid_read` / `exit_mid_read` consume a prefix of a
/// large request (past the first 100 KB) and then stall or exit while the host is still writing.
fn raw_stdin_fault(fault: &str) {
    match fault {
        "never_read" => std::thread::sleep(Duration::from_secs(600)),
        "stop_mid_read" | "exit_mid_read" => {
            let mut buffer = [0u8; 65536];
            let mut total = 0usize;
            let mut stdin = io::stdin().lock();
            while total < 100_000 {
                match stdin.read(&mut buffer) {
                    Ok(0) | Err(_) => exit(0),
                    Ok(n) => total += n,
                }
            }
            if fault == "exit_mid_read" {
                exit(3);
            }
            std::thread::sleep(Duration::from_secs(600));
        }
        _ => {}
    }
}

fn main() {
    let fault = std::env::var("AGENTCAPITAL_TEST_FAULT").unwrap_or_default();
    raw_stdin_fault(&fault);
    let mut out = io::stdout().lock();
    let mut context: Option<Context> = None;
    let mut retail: Option<RetailContext> = None;
    for line in io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(frame) = serde_json::from_str::<Value>(&line) else { continue };
        match frame["type"].as_str() {
            Some("INIT") if context.is_none() && retail.is_none() && frame["schemaVersion"] == "0.9" => {
                retail = RetailContext::from_init(&frame);
            }
            Some("INIT") if retail.is_none() && frame["schemaVersion"] != "0.9" => {
                context = Context::from_init(&frame);
            }
            Some("OBSERVATION") => {
                let turn = frame["turn"].as_str().unwrap_or("1");
                if let Some(retail) = &retail {
                    if frame["schemaVersion"] == "0.9" {
                        if fault == "retail-error-once" && turn == "1" {
                            emit(&mut out, &serde_json::json!({
                                "schemaVersion":"0.9","type":"ERROR","turn":turn,"id":"16","message":"test error",
                            }));
                        }
                        for reply in retail.reply_frames(turn, &frame["observation"]) {
                            emit(&mut out, &reply);
                        }
                    }
                    continue;
                }
                if inject_fault(&fault, turn, &mut out) {
                    continue;
                }
                let intents = match (&context, turn.parse::<u16>()) {
                    (Some(context), Ok(number)) => decide(context, number, &frame["observation"]),
                    _ => Vec::new(),
                };
                for reply in reply_frames(turn, intents) {
                    emit(&mut out, &reply);
                }
            }
            Some("SHUTDOWN") if retail.is_none() || frame["schemaVersion"] == "0.9" => {
                exit(if fault == "badexit" { 7 } else { 0 });
            }
            _ => {}
        }
    }
}
