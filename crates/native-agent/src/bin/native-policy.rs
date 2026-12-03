//! Offline calibration executable. The production 0.9 Runtime provides all Match inputs.
#[path = "../wave3/mod.rs"]
mod wave3;

use std::io::{self, BufRead, Write};
use std::process::ExitCode;

use serde_json::Value;
use wave3::{agent::Agent, dispatch, obs, rules};

fn play(spec: &dispatch::Spec) -> Result<(), Box<dyn std::error::Error>> {
    let mut lines = io::stdin().lock().lines();
    let init = lines.next().ok_or("missing 0.9 INIT")??;
    let init = obs::parse_init(&serde_json::from_str(&init)?)?;
    let mut agent = Agent::new(init, spec.policy());
    let mut turn = 1;
    let mut out = io::stdout().lock();
    let mut match_bytes = 0;
    // One INIT, at most 60 Observations, three intent acknowledgements plus shutdown per Turn.
    for line in lines.take(1 + usize::from(rules::TURNS) * (1 + rules::MAX_INTENTS)) {
        let frame: Value = serde_json::from_str(&line?)?;
        if frame["schemaVersion"] != "0.9" {
            return Err("expected 0.9 host frame".into());
        }
        match frame["type"].as_str() {
            Some("SHUTDOWN") => return Ok(()),
            Some("INTENT_ACK") => continue,
            Some("OBSERVATION") if turn <= rules::TURNS
                && frame["turn"] == turn.to_string()
                && frame["id"] == (4 * u64::from(turn) + 1).to_string()
                && frame.as_object().is_some_and(|object| object.len() == 5)
                && frame.get("observation").is_some() => {}
            _ => return Err("unexpected 0.9 host frame or nonsequential Observation".into()),
        }
        let replies = agent.reply(&turn.to_string(), &frame["observation"]);
        let payloads = replies.iter().map(serde_json::to_vec).collect::<Result<Vec<_>, _>>()?;
        let turn_bytes = payloads.iter().map(Vec::len).sum::<usize>();
        match_bytes += turn_bytes;
        if payloads.len() > rules::MAX_MESSAGES || turn_bytes > rules::MAX_TURN_BYTES
            || match_bytes > rules::MAX_MATCH_BYTES
            || payloads.iter().any(|p| p.len() > rules::MAX_MESSAGE_BYTES)
        {
            return Err("policy reply exceeds a P20 Runtime limit".into());
        }
        for payload in payloads {
            out.write_all(&payload)?;
            out.write_all(b"\n")?;
            out.flush()?;
        }
        turn += 1;
    }
    Ok(())
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let config_query = match args.next() {
        Some(arg) if arg == "--catalog" && args.len() == 0 => {
            println!("{}", dispatch::catalog());
            return ExitCode::SUCCESS;
        }
        Some(arg) if arg == "--offline-calibration-config" && args.len() == 0 => true,
        Some(_) => {
            eprintln!("unsupported native-policy argument");
            return ExitCode::FAILURE;
        }
        None => false,
    };
    let selector = std::env::var(dispatch::SELECTOR_ENV).ok();
    let Some(spec) = selector.as_deref().and_then(dispatch::spec) else {
        eprintln!("missing or unknown {}", dispatch::SELECTOR_ENV);
        return ExitCode::FAILURE;
    };
    if config_query {
        return match serde_json::to_writer(io::stdout().lock(), &spec.configuration()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("native-policy: {err}");
                ExitCode::FAILURE
            }
        };
    }
    if let Err(err) = play(spec) {
        eprintln!("native-policy: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
