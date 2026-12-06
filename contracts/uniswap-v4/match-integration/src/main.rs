//! `agentcapital-match`:
//!
//! * `manifest --config <file> --out <file>`: write the retail 0.9 Match manifest the configuration derives (RFC 8785
//!   canonical bytes), so the orchestrator can issue and pin it (stage 1) and name it as `matchManifest` in the config.
//! * `admit --config <file> --out <dir> [--rpc-port <port>]`: deploy and admit only, on the already-running fresh
//!   loopback Anvil; write `<out>/admission/deployment-manifest.json` and exit with no Turn played.
//! * `play`: verify the stage files, signed acknowledgement and live admission before executing the admitted Match.
//! * `run`: uses the same authorization gate and accepts `--recovery-test yes` for the START recovery exercise.
//! * `export-final`: publish a sealed Match using an independent verifier report and its viewer projection, offline.
//! * `start-node --rpc-port <port> --foundry-bin <dir> --log-dir <dir> [--proc-log <file>]`: start a fresh Anvil
//!   (127.0.0.1, chain 31337) DETACHED from this process, wait until it answers, and print and record its PID and
//!   port. Its owner stops it later by that PID.
//!
//! The Match commands CONNECT to the node and never start or stop it; it stays up for the independent capture.
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use match_integration::node::{start_detached, ProcLog};
use match_integration::run::{self, AnchorInput};
use match_integration::Error;

fn flags(args: &[String]) -> Option<std::collections::BTreeMap<&str, &str>> {
    if args.len() % 2 != 0 {
        return None;
    }
    let mut map = std::collections::BTreeMap::new();
    for pair in args.chunks(2) {
        let key = pair[0].strip_prefix("--")?;
        if map.insert(key, pair[1].as_str()).is_some() {
            return None;
        }
    }
    Some(map)
}

fn usage() -> ExitCode {
    eprintln!("usage: agentcapital-match manifest --config <file> --out <file>\n       \
        agentcapital-match admit --config <file> --out <dir> [--rpc-port <port>]\n       \
        agentcapital-match play --config <file> --out <dir> --stage1 <file> --stage2 <file> --anchor-ack <file> --stage1-sha256 <digest> [--rpc-port <port>]\n       \
        agentcapital-match run --config <file> --out <dir> --stage1 <file> --stage2 <file> --anchor-ack <file> --stage1-sha256 <digest> [--rpc-port <port>] [--recovery-test yes]\n       \
        agentcapital-match export-final --bundle <dir> --report <file> --viewer-report <file> --capture <file> --expectation <file> --stage1-sha256 <digest> --out <dir>\n       \
        agentcapital-match start-node --rpc-port <port> --foundry-bin <dir> --log-dir <dir> [--proc-log <file>]");
    ExitCode::from(2)
}

fn config(flags: &std::collections::BTreeMap<&str, &str>) -> Result<match_integration::config::RunConfig, Error> {
    let path = flags.get("config").ok_or_else(|| Error::new("CONFIG", "--config is required"))?;
    let mut cfg = match_integration::run::read_config(&PathBuf::from(path))?;
    if let Some(port) = flags.get("rpc-port") {
        cfg.rpc_port = port.parse().ok().filter(|p| *p != 0).ok_or_else(|| Error::new("CONFIG", "invalid --rpc-port"))?;
    }
    Ok(cfg)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else { return usage() };
    let Some(flags) = flags(rest) else { return usage() };
    let allowed: &[&str] = match command.as_str() {
        "manifest" => &["config", "out"],
        "admit" => &["config", "out", "rpc-port"],
        "play" => &["config", "out", "rpc-port", "stage1", "stage2", "anchor-ack", "stage1-sha256"],
        "run" => &["config", "out", "rpc-port", "stage1", "stage2", "anchor-ack", "stage1-sha256", "recovery-test"],
        "export-final" => &["bundle", "report", "viewer-report", "capture", "expectation", "stage1-sha256", "out"],
        "start-node" => &["rpc-port", "foundry-bin", "log-dir", "proc-log"],
        _ => return usage(),
    };
    if flags.keys().any(|key| !allowed.contains(key)) {
        return usage();
    }
    let result = match command.as_str() {
        "manifest" => {
            let Some(out) = flags.get("out") else { return usage() };
            config(&flags).and_then(|mut cfg| {
                // The manifest is derived from the configuration alone (a configured `matchManifest` is what this
                // command produces, so it is not read here). An existing file is never overwritten.
                cfg.match_manifest = None;
                if std::path::Path::new(out).exists() {
                    return Err(Error::new("MANIFEST_EXISTS", format!("{out} already exists")));
                }
                let (manifest, _) = match_integration::run::match_manifest(&cfg)?;
                let bytes = match_integration::canon(&manifest)?;
                std::fs::write(out, &bytes)?;
                Ok(serde_json::json!({"matchManifest": out, "sha256": match_integration::sha256_hex(&bytes),
                    "bytes": bytes.len()}))
            })
        }
        "admit" => {
            let Some(out) = flags.get("out") else { return usage() };
            config(&flags).and_then(|cfg| match_integration::run::admit(&cfg, &PathBuf::from(out)))
        }
        "play" | "run" => {
            let (Some(out), Some(one), Some(two), Some(ack), Some(pin)) =
                (flags.get("out"), flags.get("stage1"), flags.get("stage2"), flags.get("anchor-ack"), flags.get("stage1-sha256"))
                else { return usage() };
            let anchor = AnchorInput { stage1: Path::new(one), stage2: Path::new(two), ack: Path::new(ack), stage1_sha256: pin };
            let recovery = match flags.get("recovery-test") {
                None => false,
                Some(&"yes") => true,
                Some(_) => return usage(),
            };
            config(&flags).and_then(|mut cfg| {
                cfg.recovery_test = recovery;
                if command == "play" { run::play(&cfg, Path::new(out), &anchor) }
                else { run::run(&cfg, Path::new(out), &anchor) }
            })
        }
        "export-final" => {
            let (Some(bundle), Some(viewer), Some(capture), Some(expectation), Some(pin), Some(out)) =
                (flags.get("bundle"), flags.get("viewer-report"), flags.get("capture"),
                    flags.get("expectation"), flags.get("stage1-sha256"), flags.get("out")) else { return usage() };
            match flags.get("report") {
                Some(report) => match_integration::export_final::export(
                    bundle.as_ref(), report.as_ref(), viewer.as_ref(), capture.as_ref(), expectation.as_ref(), pin, out.as_ref(),
                ),
                None => Err(Error::new("MISSING_REPORT", "--report is required")),
            }
        }
        "start-node" => {
            let (Some(port), Some(bin), Some(logs)) = (flags.get("rpc-port"), flags.get("foundry-bin"), flags.get("log-dir"))
                else { return usage() };
            let Some(port) = port.parse::<u16>().ok().filter(|p| *p != 0) else { return usage() };
            let log = ProcLog(flags.get("proc-log").map(PathBuf::from));
            start_detached(&PathBuf::from(bin), port, &PathBuf::from(logs).join(format!("anvil-{port}.stderr.log")), &log)
                .map(|node| serde_json::json!({"anvilPid": node.pid, "rpcPort": node.port, "host": "127.0.0.1",
                    "chainId": "31337", "detached": true, "stop": format!("Stop-Process -Id {}", node.pid)}))
        }
        _ => return usage(),
    };
    match result {
        Ok(summary) => {
            println!("{}", serde_json::to_string_pretty(&summary).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("agentcapital-match: {error}");
            ExitCode::from(match error.code {
                "ANCHOR_STAGE1_MISSING" | "ANCHOR_STAGE2_MISSING" | "ANCHOR_ACK_MISSING" => 3,
                "LEGACY_UNSIGNED" | "ANCHOR_ACK_UNSIGNED" | "ANCHOR_ACK_SIGNATURE" | "ANCHOR_SIGNER_PIN" => 4,
                "ANCHOR_EXECUTABLE" | "ANCHOR_EXECUTABLE_MISMATCH" => 5,
                "ANCHOR_GENESIS_MISMATCH" | "ANCHOR_HEAD_MISMATCH" | "ANCHOR_CHAIN_MISMATCH" |
                    "ATTEMPT_NOT_ADMITTED" | "ATTEMPT_ALREADY_SETTLING" => 6,
                code if code.starts_with("ANCHOR_") => 7,
                _ => 1,
            })
        }
    }
}
