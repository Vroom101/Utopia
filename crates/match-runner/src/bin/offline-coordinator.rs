use std::path::Path;

use match_runner::coordinator::Status;
use match_runner::coordinator::native::{Native, unauthorized, worker_gate};
use match_runner::{Result, RunnerError};
use serde_json::{Value, json};

fn main() {
    if let Err(err) = execute() {
        eprintln!("{err}");
        std::process::exit(1);
    }
}

fn execute() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [mode, flag, spec, root] if mode == "formal" && flag == "--dry-run" => {
            let adapter = Native::load(Path::new(spec))?;
            let resources = adapter.formal_preflight(&Path::new(root).canonicalize()?)?;
            println!("{}", serde_json::to_string(&json!({"mode": "DRY_RUN", "nativeProcessSpawns": 0,
                "resources": resources, "inventory": adapter.inventory()?}))?);
        }
        [mode, spec, root, flag, approval] if mode == "formal" && flag == "--owner-authorization" => {
            if !Path::new(approval).is_file() {
                return Err(unauthorized());
            }
            let root = Path::new(root).canonicalize()?;
            let adapter = Native::load(Path::new(spec))?.authorize_formal(&root, Path::new(approval))?;
            let (result, seal) = adapter.run_formal(&root)?;
            println!("{}", serde_json::to_string(&seal)?);
            if seal["runtimeFault"] == true {
                return Err(RunnerError::new("FORMAL_RUNTIME_FAULT", "recorded Runtime fault requires owner adjudication"));
            }
            if result.values().any(|status| !matches!(status, Status::Complete(_))) {
                return Err(RunnerError::new("COORDINATOR_INCOMPLETE", "see the sealed attempt dispositions and retained journals"));
            }
        }
        [mode, action, spec, root, flag, approval, key, reason, record]
            if mode == "formal" && action == "--reconcile" && flag == "--owner-authorization" => {
            if !Path::new(approval).is_file() {
                return Err(unauthorized());
            }
            let root = Path::new(root).canonicalize()?;
            let adapter = Native::load(Path::new(spec))?.authorize_formal(&root, Path::new(approval))?;
            adapter.reconcile_formal(&root, key, reason, record)?;
        }
        [mode, ..] if mode == "formal" => return Err(unauthorized()),
        [mode, spec] if mode == "describe" => {
            let adapter = Native::load(Path::new(spec))?;
            println!("{}", serde_json::to_string(&adapter.inventory()?)?);
        }
        [mode, spec, spec_sha, work, key, attempt] if mode == "worker" => {
            worker_gate(spec_sha, Path::new(spec))?.worker(key, worker_count(attempt)? as u8, Path::new(work))?;
        }
        [mode, spec, spec_sha, work] if mode == "verifier" => {
            worker_gate(spec_sha, Path::new(spec))?.verify_worker(Path::new(work))?;
        }
        [mode, spec, root, workers] if mode == "qualify" => {
            let adapter = Native::load(Path::new(spec))?;
            if !adapter.qualification_plan() {
                return Err(RunnerError::new("QUALIFICATION_SCOPE", "only a three-key Stage 2 correctness plan outside epoch 777001 can launch"));
            }
            let workers = worker_count(workers)?;
            let root = Path::new(root);
            std::fs::create_dir_all(root)?;
            let root = root.canonicalize()?;
            let coordinator = adapter.open(&root, workers)?;
            let resources = adapter.preflight(&root, workers)?;
            eprintln!("{}", json!({"preflight": resources, "workers": workers}));
            let result = coordinator.run(&adapter, |_, _, _| false)?;
            let statuses: Vec<Value> = result.iter().map(|(key, status)| {
                let detail = match status {
                    Status::Complete(n) => json!({"state":"COMPLETE", "acceptedAttempt":n}),
                    Status::Incomplete => json!({"state":"INCOMPLETE"}),
                    Status::Exhausted => json!({"state":"RETRIES_EXHAUSTED"}),
                    Status::Interrupted(n) => json!({"state":"INTERRUPTED", "attempt":n}),
                    Status::Rejected(code) => json!({"state":"REJECTED", "code":code}),
                };
                json!({"key": key, "status": detail})
            }).collect();
            println!("{}", json!({"status":statuses}));
            if result.values().all(|status| matches!(status, Status::Complete(_))) {
                let summary = adapter.export_qualification(&coordinator, &result, &root)?;
                if summary["records"].as_array().unwrap().iter().any(|record| record["producer"]["faults"] != json!([])) {
                    return Err(RunnerError::new("QUALIFICATION_RUNTIME_FAULT", "recorded Runtime fault requires adjudication"));
                }
            } else {
                return Err(RunnerError::new("QUALIFICATION_INCOMPLETE", "one or more keys lack an admitted completion"));
            }
        }
        [mode, spec, root, key, reason, record] if mode == "reconcile" => {
            let adapter = Native::load(Path::new(spec))?;
            if !adapter.qualification_plan() {
                return Err(unauthorized());
            }
            let root = Path::new(root).canonicalize()?;
            adapter.open(&root, 1)?.reconcile(&adapter, key, reason, record)?;
        }
        _ => return Err(RunnerError::new("ARGS", "expected formal --dry-run SPEC ROOT, formal SPEC ROOT --owner-authorization FILE, describe SPEC, qualify SPEC ROOT WORKERS, or reconcile SPEC ROOT KEY REASON RECORD")),
    }
    Ok(())
}

fn worker_count(text: &str) -> Result<usize> {
    text.parse().map_err(|_| RunnerError::new("ARGS", "invalid numeric worker or attempt value"))
}
