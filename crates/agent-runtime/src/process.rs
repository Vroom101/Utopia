//! Native Agent process host.
//!
//! [`AgentProcess`] spawns one Agent executable with a cleared environment plus an allow-list,
//! speaks newline-delimited Runtime frames over its stdin/stdout, and enforces the real wall-clock
//! timeouts. Frames are classified by the same Turn state machine as the transcript replay, so a
//! real timeout, crash, malformed or oversize frame, message/byte limit or protocol violation is
//! reported with exactly the classification the Runtime already defines. The child is killed and
//! reaped on any fatal observation, on [`AgentProcess::finish`] and on drop.

use std::ffi::OsString;
use std::fmt;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use canonical_codec::parse_unsigned;
use serde_json::{Value, json};

use crate::{ByteCounters, InjectedFailure, Protocol, Replay, TurnSession, host_frame};

/// The result of one Turn: the Runtime output, delivered-Observation digest, accepted Agent
/// frames (raw bytes without framing, for the agent-inputs sidecar) and cumulative byte counters.
pub struct TurnOutcome {
    pub output: Value,
    pub observation_sha256: Option<[u8; 32]>,
    pub accepted_frames: Vec<String>,
    pub byte_counters: ByteCounters,
    pub failure_evidence: Option<FailureEvidence>,
}

/// Maximum retained payload per failure, independent of the Ruleset's frame limit.
pub const MAX_FAILURE_PAYLOAD_BYTES: usize = 64 * 1024;

/// Host observations at the point a Seat's Turn failed. Counters count transport-accepted
/// frames, including frames that cleared transport and then triggered a protocol violation.
#[derive(Clone, Debug)]
pub struct FailureEvidence {
    pub seat: u8,
    pub turn: u16,
    pub code: &'static str,
    pub id: Option<u64>,
    pub reply_to: Option<u64>,
    pub counters_before: ByteCounters,
    pub counters_after: ByteCounters,
    /// Bytes as received without the newline, absent when there was no offending frame.
    pub raw_payload: Option<Vec<u8>>,
    /// The reader stopped at the frame-size gate or the retained prefix reached the evidence cap.
    pub truncated: bool,
    pub termination: FinishReport,
}

/// What to execute: program, arguments, explicit variables and inherited variable names.
/// The child environment is empty apart from these.
#[derive(Clone, Debug)]
pub struct AgentCommand {
    program: OsString,
    args: Vec<OsString>,
    env: Vec<(String, String)>,
    inherit: Vec<String>,
}

impl AgentCommand {
    pub fn new(program: impl Into<OsString>) -> Self {
        Self { program: program.into(), args: Vec::new(), env: Vec::new(), inherit: Vec::new() }
    }

    pub fn arg(mut self, arg: impl Into<OsString>) -> Self {
        self.args.push(arg.into());
        self
    }

    /// Set a variable in the child environment.
    pub fn env(mut self, name: &str, value: &str) -> Self {
        self.env.push((name.to_owned(), value.to_owned()));
        self
    }

    /// Allow the host's value of `name` (if set) into the child environment.
    pub fn inherit_env(mut self, name: &str) -> Self {
        self.inherit.push(name.to_owned());
        self
    }

    fn build(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args).env_clear();
        for name in &self.inherit {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command.envs(self.env.iter().map(|(k, v)| (k, v)));
        command
    }
}

/// Wall-clock deadlines. `message` bounds the wait for each Agent frame; `turn` bounds a whole
/// Turn; `init` is extra startup allowance added to the first Turn's deadline only.
#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    pub init: Duration,
    pub message: Duration,
    pub turn: Duration,
}

impl Timeouts {
    /// Read `initTimeoutMs`, `messageTimeoutMs` and `turnTimeoutMs` from a Runtime configuration.
    pub fn from_runtime_configuration(configuration: &Value) -> Result<Self, ProcessError> {
        let ms = |key: &str| -> Result<Duration, ProcessError> {
            let text = configuration[key]
                .as_str()
                .ok_or_else(|| ProcessError::Config(format!("{key} must be a decimal string")))?;
            let value: u64 = parse_unsigned(text)
                .map_err(|e| ProcessError::Config(format!("{key}: {}", e.reason)))?;
            Ok(Duration::from_millis(value))
        };
        Ok(Self {
            init: ms("initTimeoutMs")?,
            message: ms("messageTimeoutMs")?,
            turn: ms("turnTimeoutMs")?,
        })
    }
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            init: Duration::from_secs(10),
            message: Duration::from_secs(5),
            turn: Duration::from_secs(30),
        }
    }
}

/// Everything needed to start one Seat's Agent.
#[derive(Clone, Debug)]
pub struct ProcessConfig {
    protocol: Protocol,
    pub command: AgentCommand,
    /// The INIT payload without frame headers (`matchIndex`, `seatId`, `tierId`, `agentSeed`,
    /// `forecastEnabled`, `limits`).
    pub init: Value,
    pub timeouts: Timeouts,
    /// Forecast fee charged by the Ruleset, and the result returned for an accepted forecast.
    pub forecast_fee_mgc: u128,
    pub mock_forecast_result: Value,
    /// How long `finish` waits for a voluntary exit after SHUTDOWN before killing the child.
    pub shutdown_grace: Duration,
    /// Test sink for exact Observation frames, notified only after the writer flushes the pipe.
    #[cfg(feature = "test-observation-capture")]
    pub observation_capture: Option<mpsc::Sender<Vec<u8>>>,
}

impl ProcessConfig {
    pub fn new(command: AgentCommand, init: Value) -> Self {
        Self {
            protocol: Protocol::Legacy,
            command,
            init,
            timeouts: Timeouts::default(),
            forecast_fee_mgc: 0,
            mock_forecast_result: Value::Null,
            shutdown_grace: Duration::from_secs(2),
            #[cfg(feature = "test-observation-capture")]
            observation_capture: None,
        }
    }
    /// Construct a process host pinned to the committed retail protocol.
    pub fn retail(command: AgentCommand, init: Value) -> Self {
        Self { protocol: Protocol::Retail, ..Self::new(command, init) }
    }
}

#[derive(Debug)]
pub enum ProcessError {
    Config(String),
    Spawn(io::Error),
    /// The host could not build or validate its own frames.
    Protocol { code: &'static str, reason: String },
}

impl fmt::Display for ProcessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(reason) => write!(f, "invalid process configuration: {reason}"),
            Self::Spawn(error) => write!(f, "cannot spawn Agent: {error}"),
            Self::Protocol { code, reason } => write!(f, "{code}: {reason}"),
        }
    }
}

impl std::error::Error for ProcessError {}

impl From<canonical_codec::CodecError> for ProcessError {
    fn from(error: canonical_codec::CodecError) -> Self {
        Self::Protocol { code: error.code, reason: error.reason }
    }
}

/// How the child ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FinishReport {
    /// Exit code reported by the OS, when available.
    pub exit_code: Option<i32>,
    /// True when the host successfully requested termination.
    pub killed: bool,
    pub reaped: bool,
}

struct Frame {
    bytes: Vec<u8>,
    truncated: bool,
}

enum Line {
    Frame(Frame),
    Eof,
    /// The request writer could not deliver a frame: the Agent closed its stdin or died.
    WriteFailed,
}

/// Longest the host waits for a helper thread to finish after the child has been killed. A thread
/// still running after this (a grandchild keeping a pipe open) is detached, never waited on forever.
const HELPER_JOIN_LIMIT: Duration = Duration::from_millis(500);
// Pipe closure can precede OS exit even when the child is already exiting on its own.
const CRASH_EXIT_GRACE: Duration = Duration::from_millis(50);

pub struct AgentProcess {
    child: Child,
    /// Request frames queued for the writer thread; `None` once stdin has been closed.
    requests: Option<mpsc::Sender<Vec<u8>>>,
    lines: Option<Receiver<Line>>,
    reader: Option<thread::JoinHandle<()>>,
    writer: Option<thread::JoinHandle<()>>,
    config: ProcessConfig,
    initialized: bool,
    last_turn: u16,
    match_bytes: u128,
    violations: u128,
    ended: Option<FinishReport>,
}

impl AgentProcess {
    /// Start the Agent. The INIT frame is sent with the first delivered Observation.
    pub fn spawn(config: ProcessConfig) -> Result<Self, ProcessError> {
        if config.protocol == Protocol::Retail {
            let mut init = config.init.clone();
            let fields = init.as_object_mut()
                .ok_or_else(|| ProcessError::Config("INIT payload must be an object".into()))?;
            for (key, value) in host_frame(config.protocol, "INIT", 1, 0).as_object().unwrap() {
                if fields.insert(key.clone(), value.clone()).is_some() {
                    return Err(ProcessError::Config("INIT payload contains a reserved frame field".into()));
                }
            }
            config.protocol.validate_init(&init)?;
        }
        let frame_cap: usize = config.init["limits"]["byteLimits"]["maxMessageBytes"]
            .as_str()
            .ok_or_else(|| ProcessError::Config("init.limits.byteLimits.maxMessageBytes".into()))
            .and_then(|text| {
                parse_unsigned::<u32>(text)
                    .map(|n| n as usize)
                    .map_err(|e| ProcessError::Config(e.reason))
            })?;
        let mut child = config
            .command
            .build()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(ProcessError::Spawn)?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        // Backpressure keeps a flood of small frames from accumulating in the host.
        let (sender, lines) = mpsc::sync_channel(1);
        let (requests, queued) = mpsc::channel();
        let events = sender.clone();
        #[cfg(feature = "test-observation-capture")]
        let capture = config.observation_capture.clone();
        let writer = Some(thread::spawn(move || write_requests(stdin, queued, events,
            #[cfg(feature = "test-observation-capture")]
            capture,
        )));
        let read_limit = config.protocol.read_limit(frame_cap);
        let reader = Some(thread::spawn(move || read_lines(stdout, read_limit, sender)));
        Ok(Self {
            child,
            requests: Some(requests),
            lines: Some(lines),
            reader,
            writer,
            config,
            initialized: false,
            last_turn: 1,
            match_bytes: 0,
            violations: 0,
            ended: None,
        })
    }

    /// Number of helper threads of this handle that are still running (test observability).
    pub fn helper_threads_running(&self) -> usize {
        [&self.reader, &self.writer].into_iter().flatten().filter(|h| !h.is_finished()).count()
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// True once the child has exited and been reaped by this handle.
    pub fn has_exited(&mut self) -> bool {
        self.ended.is_some_and(|report| report.reaped) || matches!(self.child.try_wait(), Ok(Some(_)))
    }

    /// Deliver one Turn's Observation payload and drive the Agent until WAIT or a fatal observation.
    pub fn turn(&mut self, turn: u16, observation: &Value) -> Result<TurnOutcome, ProcessError> {
        self.turn_with_signal(turn, observation, &self.config.mock_forecast_result.clone())
    }

    /// Deliver an Observation with the current resolved Forecast response.
    pub fn turn_with_signal(&mut self, turn: u16, observation: &Value, forecast_result: &Value)
        -> Result<TurnOutcome, ProcessError>
    {
        let history = json!({
            "matchBytes": self.match_bytes.to_string(),
            "protocolViolations": self.violations.to_string(),
        });
        let mut session = TurnSession::begin(
            self.config.protocol,
            self.config.init.clone(),
            &turn.to_string(),
            observation.clone(),
            !self.initialized,
            &history,
            self.config.forecast_fee_mgc,
            forecast_result.clone(),
        )?;
        let terminal_frame = if session.active {
            let startup = if self.initialized { Duration::ZERO } else { self.config.timeouts.init };
            let frame = self.drive(&mut session, startup)?;
            self.initialized = true;
            frame
        } else {
            None
        };
        self.last_turn = turn;
        let failure = session.failure;
        let Replay { output, observation_sha256, accepted_frames, byte_counters } = session.finish(false)?;
        self.match_bytes = byte_counters.match_bytes;
        self.violations += output["violationsAdded"]
            .as_str()
            .and_then(|text| text.parse::<u128>().ok())
            .unwrap_or(0);
        let failure_evidence = failure.map(|code| {
            let (frame, counters_before) = match terminal_frame {
                Some((frame, before)) => (Some(frame), before),
                None => (None, byte_counters),
            };
            let truncated = frame.as_ref().is_some_and(|frame| {
                frame.truncated || frame.bytes.len() > MAX_FAILURE_PAYLOAD_BYTES
            });
            let raw_payload = frame.map(|frame| {
                frame.bytes[..frame.bytes.len().min(MAX_FAILURE_PAYLOAD_BYTES)].to_vec()
            });
            let message = raw_payload.as_deref().filter(|_| !truncated)
                .and_then(|bytes| self.config.protocol.validate(bytes).ok());
            let correlation = |key: &str| message.as_ref()?.get(key)?.as_str()?.parse().ok();
            FailureEvidence {
                seat: self.config.init["seatId"].as_str().unwrap().parse().unwrap(),
                turn, code, id: correlation("id"), reply_to: correlation("replyTo"),
                counters_before, counters_after: byte_counters, raw_payload, truncated,
                termination: self.terminate(if code == "CRASH" { CRASH_EXIT_GRACE } else { Duration::ZERO }),
            }
        });
        Ok(TurnOutcome { output, observation_sha256, accepted_frames, byte_counters, failure_evidence })
    }

    fn drive(&mut self, session: &mut TurnSession, startup: Duration) -> Result<Option<(Frame, ByteCounters)>, ProcessError> {
        let deadline = Instant::now() + self.config.timeouts.turn + startup;
        let limit = self.config.timeouts.message;
        let mut done = if self.ended.is_some() {
            session.feed_failure(InjectedFailure::Crash)?
        } else {
            self.flush(session)?
        };
        while !done {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let wait = limit.min(remaining);
            let next = if remaining.is_zero() {
                Err(RecvTimeoutError::Timeout)
            } else {
                self.lines.as_ref().expect("live process reader").recv_timeout(wait)
            };
            done = match next {
                Ok(Line::Frame(frame)) => {
                    let before = session.byte_counters();
                    let done = session.feed_frame(&frame.bytes)?;
                    if session.failure.is_some() {
                        return Ok(Some((frame, before)));
                    }
                    done
                }
                Ok(Line::Eof | Line::WriteFailed) | Err(RecvTimeoutError::Disconnected) => {
                    session.feed_failure(InjectedFailure::Crash)?
                }
                Err(RecvTimeoutError::Timeout) => session.feed_failure(InjectedFailure::Timeout)?,
            };
            if !done {
                done = self.flush(session)?;
            }
        }
        Ok(None)
    }

    /// Queue pending host frames for the writer thread. The drive loop never blocks on the pipe, so
    /// a child that does not read cannot stall the host past the Turn deadline (the read timeouts
    /// then classify it as TIMEOUT). A dead writer or a failed write (broken pipe) is the Agent
    /// having crashed.
    fn flush(&mut self, session: &mut TurnSession) -> Result<bool, ProcessError> {
        for frame in session.take_outbox() {
            let mut bytes = serde_json::to_vec(&frame).map_err(|e| ProcessError::Protocol {
                code: "MALFORMED",
                reason: e.to_string(),
            })?;
            bytes.push(b'\n');
            let queued =
                self.requests.as_ref().is_some_and(|requests| requests.send(bytes).is_ok());
            if !queued {
                return Ok(session.feed_failure(InjectedFailure::Crash)?);
            }
        }
        Ok(false)
    }

    /// Join the helper threads of a dead child. They end on their own (pipe closed or broken); one
    /// that does not within the limit is kept (and counted) but detached, never waited on forever.
    fn reap_threads(&mut self) {
        let deadline = Instant::now() + HELPER_JOIN_LIMIT;
        for slot in [&mut self.writer, &mut self.reader] {
            let Some(handle) = slot.take() else { continue };
            while !handle.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(2));
            }
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                *slot = Some(handle);
            }
        }
    }

    fn wait_for_exit(&mut self, grace: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + grace;
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                _ => return None,
            }
        }
    }

    /// Reap the child, killing it if it is still running after the grace window. Idempotent.
    fn terminate(&mut self, grace: Duration) -> FinishReport {
        if let Some(report) = self.ended {
            self.reap_threads();
            return report;
        }
        self.requests = None;
        self.lines = None;
        let (status, killed) = match self.wait_for_exit(grace) {
            Some(status) => (Some(status), false),
            None => {
                let killed = self.child.kill().is_ok();
                (self.child.wait().ok(), killed)
            }
        };
        let report = FinishReport { exit_code: status.and_then(|status| status.code()), killed, reaped: status.is_some() };
        self.ended = Some(report);
        self.reap_threads();
        report
    }

    /// Send SHUTDOWN, give the Agent the grace period to exit, then kill and reap it.
    pub fn finish(mut self) -> FinishReport {
        if let Some(report) = self.ended {
            self.reap_threads();
            return report;
        }
        let shutdown = host_frame(self.config.protocol, "SHUTDOWN", self.last_turn, 2);
        self.lines = None;
        if let Some(requests) = self.requests.take() {
            if let Ok(mut bytes) = serde_json::to_vec(&shutdown) {
                bytes.push(b'\n');
                let _ = requests.send(bytes);
            }
            // Dropping the sender lets the writer close stdin once SHUTDOWN is delivered.
        }
        self.terminate(self.config.shutdown_grace)
    }
}

impl Drop for AgentProcess {
    fn drop(&mut self) {
        self.terminate(Duration::ZERO);
    }
}

/// Write queued request frames to the Agent's stdin in order. Runs on its own thread so a child
/// that stops reading blocks only this thread, never the Match runner; killing the child breaks
/// the pipe and ends the write. Dropping `stdin` on return closes the pipe.
fn write_requests(
    mut stdin: ChildStdin,
    requests: Receiver<Vec<u8>>,
    events: SyncSender<Line>,
    #[cfg(feature = "test-observation-capture")] capture: Option<mpsc::Sender<Vec<u8>>>,
) {
    for bytes in requests {
        if stdin.write_all(&bytes).and_then(|()| stdin.flush()).is_err() {
            let _ = events.send(Line::WriteFailed);
            return;
        }
        #[cfg(feature = "test-observation-capture")]
        if let Some(capture) = &capture
            && serde_json::from_slice::<Value>(&bytes).is_ok_and(|frame| frame["type"] == "OBSERVATION")
        {
            let _ = capture.send(bytes);
        }
    }
}

impl Protocol {
    fn read_limit(self, frame_cap: usize) -> usize {
        match self {
            Self::Legacy => frame_cap,
            // Preserve a complete normal-sized rejected payload or a prefix that
            // already exceeds the P20 Turn-byte quota. A frame-cap prefix alone
            // can hide a higher-priority cumulative byte failure.
            Self::Retail => MAX_FAILURE_PAYLOAD_BYTES,
        }
    }
}

/// Read newline-framed frames, never buffering more than `cap + 1` bytes per frame.

fn read_lines(stdout: impl Read, cap: usize, sender: SyncSender<Line>) {
    let mut reader = BufReader::new(stdout);
    loop {
        let mut buffer = Vec::new();
        let read = reader.by_ref().take(cap as u64 + 1).read_until(b'\n', &mut buffer);
        match read {
            Ok(0) | Err(_) => {
                let _ = sender.send(Line::Eof);
                return;
            }
            Ok(_) => {}
        }
        let terminated = buffer.last() == Some(&b'\n');
        if terminated {
            buffer.pop();
        }
        let oversize = !terminated && buffer.len() > cap;
        if !terminated && !oversize {
            let _ = sender.send(Line::Eof);
            return;
        }
        if sender.send(Line::Frame(Frame { bytes: buffer, truncated: oversize })).is_err() || oversize {
            return;
        }
    }
}

#[cfg(test)]
mod retail_tests {
    use super::*;

    #[test]
    fn retail_reader_preserves_turn_byte_precedence_for_large_raw_payload() {
        let raw = vec![b'x'; 20_000];
        let mut framed = raw.clone();
        framed.push(b'\n');
        let (send, receive) = mpsc::sync_channel(2);
        let bound = Protocol::Retail.read_limit(4678);
        read_lines(framed.as_slice(), bound, send);
        let Line::Frame(frame) = receive.recv().unwrap() else { panic!("missing raw frame") };
        assert_eq!(frame.bytes, raw);
        assert!(!frame.truncated);
        let transport = crate::Transport {
            messages: 0, turn_bytes: 0, match_bytes: 0, message_cap: 8,
            turn_byte_cap: 16384, match_byte_cap: 1048576, frame_byte_cap: 4678,
        };
        assert_eq!(transport.exceeded(frame.bytes.len() as u128), Some(("BYTE_LIMIT", "TURN_BYTES")));
    }
}

