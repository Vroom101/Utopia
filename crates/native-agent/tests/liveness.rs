//! Liveness tests: a misbehaving real child must never block the host. Every Turn runs under a
//! hard watchdog; each failure is classified by the Runtime rules, the child is killed and reaped
//! and the host's helper threads are gone.

use std::sync::{Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use agent_runtime::process::{
    AgentCommand, AgentProcess, MAX_FAILURE_PAYLOAD_BYTES, ProcessConfig, Timeouts, TurnOutcome,
};
use serde_json::{Value, json};

const AGENT: &str = env!("CARGO_BIN_EXE_native-agent");
const INIT_WINDOW: Duration = Duration::from_millis(500);
const TURN_WINDOW: Duration = Duration::from_millis(1500);
const MESSAGE_WINDOW: Duration = Duration::from_millis(700);
/// Overall deadline of the first Turn (init + turn) plus slack for host-side debug-build validation of the large request.
const HARD_BOUND: Duration = Duration::from_millis(500 + 1500 + 5000);

fn init(max_message_bytes: &str) -> Value {
    let mut config: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/valid/runtime-message--init.json"
    ))
    .unwrap();
    for header in ["schemaVersion", "type", "turn", "id"] {
        config.as_object_mut().unwrap().remove(header);
    }
    config["seatId"] = json!("0");
    config["limits"]["byteLimits"] = json!({
        "maxMessageBytes": max_message_bytes,
        "maxTurnBytes": "400000000",
        "maxMatchBytes": "400000000",
    });
    config
}

fn config(fault: Option<&str>, max_message_bytes: &str) -> ProcessConfig {
    let mut command = AgentCommand::new(AGENT);
    if cfg!(windows) {
        command = command.inherit_env("SystemRoot");
    }
    if let Some(fault) = fault {
        command = command.env("AGENTCAPITAL_TEST_FAULT", fault);
    }
    let mut config = ProcessConfig::new(command, init(max_message_bytes));
    config.timeouts = Timeouts { init: INIT_WINDOW, message: MESSAGE_WINDOW, turn: TURN_WINDOW };
    config
}

/// A schema-valid Observation of roughly `approx_bytes` (pending jobs are unbounded).
fn observation(approx_bytes: usize) -> Value {
    let frame: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/valid/runtime-message--observation.json"
    ))
    .unwrap();
    let mut observation = frame["observation"].clone();
    let job = json!({
        "id": "1", "owner": "0", "role": "Producer", "quantity": "1",
        "inputsConsumed": {"RAW": "0", "PART": "0"}, "gcSpentMgc": "0",
        "startTurn": "1", "completionTurn": "62",
    });
    let one = serde_json::to_vec(&job).unwrap().len() + 1;
    observation["jobs"] = Value::Array(vec![job; approx_bytes / one]);
    observation
}

fn pid_alive(pid: u32) -> bool {
    use std::process::Command;
    if cfg!(windows) {
        let out = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
    } else {
        Command::new("kill").args(["-0", &pid.to_string()]).status().unwrap().success()
    }
}

fn force_kill(pid: u32) {
    use std::process::Command;
    if cfg!(windows) {
        let _ = Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).output();
    } else {
        let _ = Command::new("kill").args(["-9", &pid.to_string()]).output();
    }
}

struct Finished {
    outcome: TurnOutcome,
    elapsed: Duration,
    pid: u32,
    exited: bool,
    helper_threads: usize,
}

/// Run one Turn on a worker thread under a watchdog so a host hang fails the test (and kills the
/// stuck child) instead of hanging the suite.
fn run_turn(config: ProcessConfig, observation: &Value) -> Finished {
    let observation = observation.clone();
    let mut agent = AgentProcess::spawn(config).unwrap();
    let pid = agent.pid();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let started = Instant::now();
        let outcome = agent.turn(1, &observation).unwrap();
        let elapsed = started.elapsed();
        let exited = agent.has_exited();
        let helper_threads = agent.helper_threads_running();
        let _ = sender.send(Finished { outcome, elapsed, pid, exited, helper_threads });
        drop(agent);
    });
    match receiver.recv_timeout(HARD_BOUND) {
        Ok(finished) => finished,
        Err(_) => {
            force_kill(pid);
            panic!("host Turn did not return within {HARD_BOUND:?}: the Match runner would hang");
        }
    }
}

fn assert_fatal(finished: &Finished, failure: &str) {
    let output = &finished.outcome.output;
    assert_eq!(output["failure"], failure, "{output}");
    assert_eq!(output["status"], "INACTIVE");
    assert_eq!(output["termination"], "FATAL");
    assert!(finished.elapsed < HARD_BOUND, "{:?}", finished.elapsed);
    assert!(finished.exited, "child must be killed and reaped");
    assert!(!pid_alive(finished.pid), "child process must be gone");
    assert_eq!(finished.helper_threads, 0, "host helper threads must be gone");
}

/// Large-request tests are CPU heavy in debug builds; serialise them so timing stays meaningful.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

const BIG_LIMIT: &str = "1000000";
const BIG: usize = 250_000;

#[test]
fn child_that_never_reads_stdin_times_out_on_a_large_request() {
    let _serial = serial();
    let finished = run_turn(config(Some("never_read"), BIG_LIMIT), &observation(BIG));
    assert_fatal(&finished, "TIMEOUT");
}

#[test]
fn child_that_stops_reading_mid_request_times_out() {
    let _serial = serial();
    let finished = run_turn(config(Some("stop_mid_read"), BIG_LIMIT), &observation(BIG));
    assert_fatal(&finished, "TIMEOUT");
}

#[test]
fn child_that_never_responds_to_a_large_request_times_out() {
    let _serial = serial();
    let finished = run_turn(config(Some("sleep"), BIG_LIMIT), &observation(BIG));
    assert_fatal(&finished, "TIMEOUT");
}

#[test]
fn incomplete_frame_followed_by_a_stall_times_out() {
    let _serial = serial();
    let finished = run_turn(config(Some("partial"), "4096"), &observation(0));
    assert_fatal(&finished, "TIMEOUT");
}

#[test]
fn crash_while_reading_a_large_request_is_a_crash() {
    let _serial = serial();
    let finished = run_turn(config(Some("exit_mid_read"), BIG_LIMIT), &observation(BIG));
    assert_fatal(&finished, "CRASH");
}

#[test]
fn crash_after_reading_the_request_is_a_crash() {
    let _serial = serial();
    let finished = run_turn(config(Some("crash"), BIG_LIMIT), &observation(BIG));
    assert_fatal(&finished, "CRASH");
}

#[test]
fn unterminated_oversize_output_is_a_message_bytes_violation_and_cannot_block() {
    let _serial = serial();
    for (limit, retained) in [("4096", 4097), ("98304", MAX_FAILURE_PAYLOAD_BYTES)] {
        let finished = run_turn(config(Some("flood"), limit), &observation(0));
        let output = &finished.outcome.output;
        assert_eq!(output["failure"], "MALFORMED", "{output}");
        assert_eq!(output["exceededLimit"], "MESSAGE_BYTES");
        let evidence = finished.outcome.failure_evidence.as_ref().unwrap();
        assert!(evidence.truncated);
        assert_eq!(evidence.raw_payload.as_deref().unwrap(), vec![b'a'; retained]);
        assert!(finished.exited);
        assert!(!pid_alive(finished.pid));
        assert_eq!(finished.helper_threads, 0);
        assert!(finished.elapsed < HARD_BOUND);
    }
}

#[test]
fn well_behaved_agent_handles_a_large_request_and_shuts_down_cleanly() {
    let _serial = serial();
    let mut agent = AgentProcess::spawn(config(None, BIG_LIMIT)).unwrap();
    let pid = agent.pid();
    let started = Instant::now();
    let outcome = agent.turn(1, &observation(BIG)).unwrap();
    assert_eq!(outcome.output["failure"], Value::Null, "{}", outcome.output);
    assert_eq!(outcome.output["status"], "ACTIVE");
    assert_eq!(outcome.output["termination"], "WAIT");
    assert!(started.elapsed() < HARD_BOUND);
    let second = agent.turn(2, &observation(1000)).unwrap();
    assert_eq!(second.output["failure"], Value::Null, "{}", second.output);
    let report = agent.finish();
    assert_eq!(report.exit_code, Some(0));
    assert!(!report.killed);
    assert!(!pid_alive(pid));
}

#[test]
fn finish_never_blocks_on_a_child_that_does_not_read_or_exit() {
    let _serial = serial();
    let mut cfg = config(Some("never_read"), "4096");
    cfg.shutdown_grace = Duration::from_millis(300);
    let agent = AgentProcess::spawn(cfg).unwrap();
    let pid = agent.pid();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let _ = sender.send(agent.finish());
    });
    let Ok(report) = receiver.recv_timeout(Duration::from_secs(5)) else {
        force_kill(pid);
        panic!("finish blocked");
    };
    assert!(report.killed);
    assert!(!pid_alive(pid));
}
