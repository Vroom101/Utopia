//! `match-runner run --out <dir> [--scenario <n> | --chain-evidence <file>] [--agent-bin <path>] [--ruleset <file>] [--fault <seat>=<mode>]...`
//! `match-runner season-inputs [--agent-bin <path>] [--ruleset <file>]`
//! `match-runner coordinate-qualification --economy 0.9 --ruleset <file> --chain-evidence <file> --out <dir>`
//! `match-runner verification-request --run <dir>`
//! `match-runner agreement --run <dir> [--verification <file>]` (needs a run captured with `--capture-delivered true`)
//! `match-runner to-replay --bundle <dir> [--match <index>] [--verification <file>] --out <file>`

use std::path::PathBuf;
use std::process::ExitCode;

use match_runner::{Economy, RunDefinition, RunnerError, coordinate_qualification, run, run_from_chain, season_inputs, to_replay, to_replay_retail_from_run, verification_request, write_run};

fn usage() -> RunnerError {
    RunnerError::new("USAGE", "run --out <dir> [--scenario <n> | --chain-evidence <file>] [--agent-bin <path>] [--ruleset <file>] \
        [--fault <seat>=<mode>]... | season-inputs [--agent-bin <path>] [--ruleset <file>] | \
        coordinate-qualification --economy 0.9 --ruleset <file> --chain-evidence <file> --out <dir> | verification-request --run <dir> | \
        to-replay --bundle <dir> [--match <index>] [--verification <file>] --out <file>")
}

fn options(args: &[String]) -> Result<Vec<(&str, &str)>, RunnerError> {
    args.chunks(2).map(|pair| match pair {
        [name, value] if name.starts_with("--") => Ok((name.as_str(), value.as_str())),
        _ => Err(usage()),
    }).collect()
}

fn default_agent() -> PathBuf {
    if let Some(path) = std::env::var_os("AGENTCAPITAL_BIN_NATIVE_AGENT") {
        return path.into();
    }
    let exe = std::env::current_exe().unwrap_or_default();
    exe.with_file_name(format!("native-agent{}", std::env::consts::EXE_SUFFIX))
}

fn execute(args: Vec<String>) -> Result<(), RunnerError> {
    let (command, rest) = args.split_first().ok_or_else(usage)?;
    let options = options(rest)?;
    let get = |name: &str| options.iter().find(|(key, _)| *key == name).map(|(_, value)| *value);
    let definition = || -> Result<RunDefinition, RunnerError> {
        let mut definition = RunDefinition::committed(get("--agent-bin").map(PathBuf::from).unwrap_or_else(default_agent))?;
        if let Some(path) = get("--ruleset") {
            definition.ruleset = canonical_codec::parse_json(&std::fs::read(path)?)?;
        }
        // The economy version is the host's explicit anchor; the Ruleset must agree with it.
        if let Some(tag) = get("--economy") {
            definition.economy = Economy::parse(tag)?;
        }
        Ok(definition)
    };
    match command.as_str() {
        "run" => {
            let out = PathBuf::from(get("--out").ok_or_else(usage)?);
            let mut definition = definition()?;
            let chain_path = get("--chain-evidence");
            if let Some(scenario) = get("--scenario") {
                if chain_path.is_some() {
                    return Err(RunnerError::new("USAGE", "--scenario and --chain-evidence are mutually exclusive"));
                }
                definition.scenario = scenario.parse().map_err(|_| usage())?;
            }
            definition.capture_delivered = get("--capture-delivered") == Some("true");
            for (_, spec) in options.iter().filter(|(key, _)| *key == "--fault") {
                let (seat, mode) = spec.split_once('=').ok_or_else(usage)?;
                definition.faults.insert(seat.parse().map_err(|_| usage())?, mode.to_owned());
            }
            let outcome = match chain_path {
                Some(path) => run_from_chain(&definition, &std::fs::read(path)?)?,
                None => run(&definition)?,
            };
            write_run(&out, &outcome)?;
            println!("{}", serde_json::to_string_pretty(&outcome.summary)?);
        }
        "season-inputs" => {
            println!("{}", serde_json::to_string_pretty(&season_inputs(&definition()?)?)?);
        }
        "coordinate-qualification" => {
            let out = PathBuf::from(get("--out").ok_or_else(usage)?);
            let chain = std::fs::read(get("--chain-evidence").ok_or_else(usage)?)?;
            let mut definition = definition()?;
            definition.capture_delivered = get("--capture-delivered") == Some("true");
            println!("{}", coordinate_qualification(&definition, &chain, &out)?);
        }
        "verification-request" => {
            let run_dir = PathBuf::from(get("--run").ok_or_else(usage)?);
            println!("{}", verification_request(&run_dir)?);
        }
        "agreement" => {
            let run_dir = PathBuf::from(get("--run").ok_or_else(usage)?);
            let report_path = get("--verification").map(PathBuf::from)
                .unwrap_or_else(|| run_dir.join("verification-report.json"));
            let report = canonical_codec::parse_json(&std::fs::read(report_path)?)?;
            let table = match_runner::four_way_agreement(&run_dir, Some(&report))?;
            println!("{}", serde_json::to_string_pretty(&table)?);
            if table["agreement"] != "AGREE" {
                return Err(RunnerError::new("OBSERVATION_DISAGREEMENT", "the four Observation sources do not agree"));
            }
        }
        "to-replay" => {
            let run_dir = PathBuf::from(get("--bundle").ok_or_else(usage)?);
            let out = PathBuf::from(get("--out").ok_or_else(usage)?);
            let report_path = get("--verification").map(PathBuf::from)
                .unwrap_or_else(|| run_dir.join("verification-report.json"));
            let mut report = canonical_codec::parse_json(&std::fs::read(report_path)?)?;
            if report["ok"] == true {
                report = report["output"].take();
            }
            let index = get("--match").map(|text| text.parse()).transpose().map_err(|_| usage())?.unwrap_or(0);
            let retail = canonical_codec::parse_json(&std::fs::read(run_dir.join("bundle/ruleset.json"))?)?["schemaVersion"] == "0.9";
            let replay = if retail { to_replay_retail_from_run(&run_dir, index, &report)? } else { to_replay(&run_dir, index, &report)? };
            std::fs::write(out, serde_json::to_vec(&replay)?)?;
        }
        _ => return Err(usage()),
    }
    Ok(())
}

fn main() -> ExitCode {
    match execute(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
