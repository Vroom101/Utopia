pub mod process;

use std::collections::HashSet;

use canonical_codec::{CodecError, Result, parse_unsigned, sha256_json, validate_json};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protocol {
    Legacy,
    Retail,
}

impl Protocol {
    fn version(self) -> &'static str {
        match self {
            Self::Legacy => "0.8",
            Self::Retail => "0.9",
        }
    }

    fn validate(self, bytes: &[u8]) -> Result<Value> {
        match self {
            Self::Legacy => validate_json("runtime-message", bytes),
            Self::Retail => validate_json::retail_anchored("runtime-message", bytes, self.version()),
        }
    }

    fn validate_init(self, init: &Value) -> Result<()> {
        self.validate(&json_bytes(init)?)?;
        if self == Self::Retail {
            let bytes = &init["limits"]["byteLimits"];
            if bytes["maxMessageBytes"] != "4678" || bytes["maxTurnBytes"] != "16384"
                || bytes["maxMatchBytes"] != "1048576"
            {
                return Err(producer_error("retail INIT requires committed P20 byte limits"));
            }
        }
        Ok(())
    }

    fn observation_digest(self, delivered: &Value) -> Result<[u8; 32]> {
        let bytes = json_bytes(delivered)?;
        match self {
            Self::Legacy => sha256_json("OBSERVATION", "observation", &bytes),
            Self::Retail => sha256_json::retail("OBSERVATION", "observation", &bytes, self.version()),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Transcript {
    schema_version: String,
    ruleset_version: String,
    config: Value,
    initialize: bool,
    shutdown: bool,
    turn: String,
    snapshot: Value,
    history: Value,
    mock_forecast_result: Value,
    agent: Vec<AgentInput>,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum AgentInput {
    Frame { frame: String },
    Failure { failure: InjectedFailure },
}

#[derive(Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum InjectedFailure {
    Timeout,
    Crash,
}

impl InjectedFailure {
    fn code(self) -> &'static str {
        match self {
            Self::Timeout => "TIMEOUT",
            Self::Crash => "CRASH",
        }
    }
}

pub struct Replay {
    pub output: Value,
    /// The typed digest of the Observation sent to the Seat, when one was delivered.
    pub observation_sha256: Option<[u8; 32]>,
    pub accepted_frames: Vec<String>,
    pub byte_counters: ByteCounters,
}

/// Cumulative accepted Agent payload counters after a Turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ByteCounters {
    pub turn_messages: u128,
    pub turn_bytes: u128,
    pub match_bytes: u128,
}

struct Transport {
    pub(crate) messages: u128,
    turn_bytes: u128,
    match_bytes: u128,
    message_cap: u128,
    turn_byte_cap: u128,
    match_byte_cap: u128,
    frame_byte_cap: u128,
}

impl Transport {
    fn new(limits: &Value, history: &Value) -> Result<Self> {
        let bytes = &limits["byteLimits"];
        Ok(Self {
            messages: prior(history, "agentMessages")?,
            turn_bytes: prior(history, "turnBytes")?,
            match_bytes: prior(history, "matchBytes")?,
            message_cap: decimal(&limits["turnCaps"]["agentMessages"])?,
            turn_byte_cap: decimal(&bytes["maxTurnBytes"])?,
            match_byte_cap: decimal(&bytes["maxMatchBytes"])?,
            frame_byte_cap: decimal(&bytes["maxMessageBytes"])?,
        })
    }

    fn exceeded(&self, bytes: u128) -> Option<(&'static str, &'static str)> {
        if self.messages >= self.message_cap {
            Some(("MESSAGE_LIMIT", "AGENT_MESSAGES"))
        } else if self.turn_bytes > self.turn_byte_cap
            || bytes > self.turn_byte_cap - self.turn_bytes
        {
            Some(("BYTE_LIMIT", "TURN_BYTES"))
        } else if self.match_bytes > self.match_byte_cap
            || bytes > self.match_byte_cap - self.match_bytes
        {
            Some(("BYTE_LIMIT", "MATCH_BYTES"))
        } else if bytes > self.frame_byte_cap {
            Some(("MALFORMED", "MESSAGE_BYTES"))
        } else {
            None
        }
    }

    fn accept(&mut self, bytes: u128) {
        self.messages += 1;
        self.turn_bytes += bytes;
        self.match_bytes += bytes;
    }

    fn at_limit(&self, last_size: u128) -> bool {
        self.messages == self.message_cap
            || self.turn_bytes == self.turn_byte_cap
            || self.match_bytes == self.match_byte_cap
            || last_size == self.frame_byte_cap
    }

    fn counters(&self) -> Value {
        json!({
            "turnMessages": self.messages.to_string(),
            "turnBytes": self.turn_bytes.to_string(),
            "matchBytes": self.match_bytes.to_string(),
        })
    }
}

/// Replay one Seat's Turn using injected Agent outputs and the supplied Ruleset forecast fee.
pub fn replay_transcript(input: Value, forecast_fee_mgc: u128) -> Result<Replay> {
    replay(input, forecast_fee_mgc, Protocol::Legacy)
}

/// Replay a Turn under the host-selected retail protocol.
pub fn replay_transcript_retail(input: Value, forecast_fee_mgc: u128) -> Result<Replay> {
    replay(input, forecast_fee_mgc, Protocol::Retail)
}

fn replay(input: Value, forecast_fee_mgc: u128, protocol: Protocol) -> Result<Replay> {
    let input: Transcript = serde_json::from_value(input).map_err(|e| malformed(e.to_string()))?;
    if input.schema_version != protocol.version() || input.ruleset_version != protocol.version() {
        return Err(malformed(format!("expected version {}", protocol.version())));
    }
    if !input.history.is_object() {
        return Err(malformed("history must be an object"));
    }
    let mut session = TurnSession::begin(
        protocol,
        input.config,
        &input.turn,
        input.snapshot,
        input.initialize,
        &input.history,
        forecast_fee_mgc,
        input.mock_forecast_result,
    )?;
    if session.active {
        for entry in input.agent {
            if session.feed(entry)? {
                break;
            }
        }
        if !session.waited && session.failure.is_none() {
            return Err(malformed("transcript ended before WAIT"));
        }
    }
    session.finish(input.shutdown)
}

/// One Seat's Turn as a state machine. The transcript replay and the process host both
/// drive it, so Agent frames are classified by one implementation.
pub(crate) struct TurnSession {
    protocol: Protocol,
    turn: String,
    init: Value,
    message_limit: usize,
    snapshot: Value,
    starting_status: String,
    pub(crate) active: bool,
    frames: Vec<Value>,
    sent: usize,
    attempts: u128,
    cash: u128,
    fees: u128,
    forecast_fee_mgc: u128,
    mock_forecast_result: Value,
    pending: Vec<Value>,
    messages_read: u64,
    pub(crate) waited: bool,
    pub(crate) failure: Option<&'static str>,
    exceeded_limit: Option<&'static str>,
    pub(crate) violations: u128,
    seen_requests: HashSet<(String, String)>,
    info_requests: usize,
    intent_cap: usize,
    info_cap: usize,
    prior_violations: u128,
    transport: Transport,
    limit_reached: bool,
    accepted: Vec<String>,
    observation_sha256: Option<[u8; 32]>,
}

impl TurnSession {
    fn begin(
        protocol: Protocol,
        config: Value,
        turn: &str,
        snapshot: Value,
        initialize: bool,
        history: &Value,
        forecast_fee_mgc: u128,
        mock_forecast_result: Value,
    ) -> Result<Self> {
        let turn_number: u16 = parse_unsigned(turn)?;
        let Value::Object(mut init) = config else {
            return Err(malformed("config must be an object"));
        };
        for (key, value) in host_frame(protocol, "INIT", 1, 0).as_object().unwrap() {
            if init.insert(key.clone(), value.clone()).is_some() {
                return Err(malformed("config contains a reserved frame field"));
            }
        }
        let init = Value::Object(init);
        protocol.validate_init(&init)?;
        let message_limit =
            decimal::<u32>(&init["limits"]["byteLimits"]["maxMessageBytes"])? as usize;

        let mut observation = host_frame(protocol, "OBSERVATION", turn_number, 1);
        observation["observation"] = snapshot;
        let observation = protocol.validate(&json_bytes(&observation)?)?;
        let snapshot = observation["observation"].clone();
        let seat: usize = decimal(&init["seatId"])?;
        let starting_status = snapshot["seatStatuses"][seat]
            .as_str()
            .expect("validated Seat status")
            .to_owned();
        let active = starting_status == "ACTIVE";
        let mut frames = Vec::new();
        if active && initialize {
            send(protocol, &mut frames, init.clone(), message_limit)?;
        }
        if active {
            send(protocol, &mut frames, observation.clone(), message_limit)?;
        }
        let observation_sha256 = active.then(|| protocol.observation_digest(&snapshot)).transpose()?;
        let turn_caps = &init["limits"]["turnCaps"];
        Ok(Self {
            protocol,
            turn: turn.to_owned(),
            message_limit,
            attempts: decimal(&snapshot["remainingAttempts"])?,
            cash: decimal(&snapshot["cashMgc"])?,
            intent_cap: decimal(&turn_caps["economicIntents"])?,
            info_cap: decimal(&turn_caps["infoRequests"])?,
            prior_violations: prior(history, "protocolViolations")?,
            transport: Transport::new(&init["limits"], history)?,
            init,
            snapshot,
            starting_status,
            active,
            frames,
            sent: 0,
            fees: 0,
            forecast_fee_mgc,
            mock_forecast_result,
            pending: Vec::new(),
            messages_read: 0,
            waited: false,
            failure: None,
            exceeded_limit: None,
            violations: 0,
            seen_requests: HashSet::new(),
            info_requests: 0,
            limit_reached: false,
            accepted: Vec::new(),
            observation_sha256,
        })
    }

    /// Host frames produced since the previous call, in send order.
    pub(crate) fn take_outbox(&mut self) -> Vec<Value> {
        let out = self.frames[self.sent..].to_vec();
        self.sent = self.frames.len();
        out
    }

    /// Feed one observed Agent input. Returns true when the Turn has ended.
    fn feed(&mut self, entry: AgentInput) -> Result<bool> {
        match entry {
            AgentInput::Frame { frame } => self.feed_frame(frame.as_bytes()),
            AgentInput::Failure { failure } => self.feed_failure(failure),
        }
    }

    pub(crate) fn feed_frame(&mut self, raw_frame: &[u8]) -> Result<bool> {
        self.messages_read += 1;
        let size = raw_frame.len() as u128;
        if let Some((code, limit)) = self.transport.exceeded(size) {
            self.failure = Some(code);
            self.exceeded_limit = Some(limit);
            return Ok(true);
        }
        let Ok(frame) = transport_message(self.protocol, raw_frame) else {
            self.failure = Some("MALFORMED");
            return Ok(true);
        };
        let kind = frame["type"].as_str().expect("validated Agent frame type");
        self.transport.accept(size);
        self.accepted.push(std::str::from_utf8(raw_frame).expect("validated UTF-8").to_owned());
        self.limit_reached |= self.transport.at_limit(size);
        let id = &frame["id"];
        let is_request = matches!(kind, "INTENT" | "INFO_REQUEST");
        let uncorrelated = frame["turn"] != self.turn
            || (is_request && !self.seen_requests.insert((kind.to_owned(), id.to_string())));
        let phase_violation = match kind {
            "INTENT" => self.pending.len() >= self.intent_cap,
            "INFO_REQUEST" => {
                self.init["forecastEnabled"] != true
                    || !self.pending.is_empty()
                    || self.info_requests >= self.info_cap
            }
            "ERROR" => true,
            "WAIT" => false,
            _ => unreachable!("validated Agent frame type"),
        };
        if uncorrelated || phase_violation {
            self.violations += 1;
            if self.prior_violations.saturating_add(self.violations) >= 3 {
                self.failure = Some("PROTOCOL_VIOLATION");
                return Ok(true);
            }
            if is_request && !uncorrelated {
                let response = tool_reply(self.protocol, kind, &self.turn, id, rejected("PROTOCOL_VIOLATION"));
                send(self.protocol, &mut self.frames, response, self.message_limit)?;
            }
            return Ok(false);
        }
        if kind == "WAIT" {
            self.waited = true;
            return Ok(true);
        }
        let result = if self.attempts == 0 {
            rejected("BUDGET_EXHAUSTED")
        } else {
            self.attempts -= 1;
            if kind == "INTENT" {
                self.pending.push(json!({"id": id, "intent": frame["intent"]}));
                json!({"status": "ACCEPTED"})
            } else {
                self.info_requests += 1;
                if self.cash >= self.forecast_fee_mgc {
                    self.cash -= self.forecast_fee_mgc;
                    self.fees += self.forecast_fee_mgc;
                    self.mock_forecast_result.clone()
                } else {
                    rejected("NO_FEE_CASH")
                }
            }
        };
        send(
            self.protocol,
            &mut self.frames,
            tool_reply(self.protocol, kind, &self.turn, id, result),
            self.message_limit,
        )?;
        Ok(false)
    }

    pub(crate) fn feed_failure(&mut self, failure: InjectedFailure) -> Result<bool> {
        self.failure = Some(failure.code());
        Ok(true)
    }

    pub(crate) fn byte_counters(&self) -> ByteCounters {
        ByteCounters {
            turn_messages: self.transport.messages,
            turn_bytes: self.transport.turn_bytes,
            match_bytes: self.transport.match_bytes,
        }
    }

    pub(crate) fn finish(mut self, shutdown: bool) -> Result<Replay> {
        let byte_counters = self.byte_counters();
        let turn: u16 = parse_unsigned(&self.turn)?;
        if shutdown && self.waited {
            send(self.protocol, &mut self.frames, host_frame(self.protocol, "SHUTDOWN", turn, 2), self.message_limit)?;
        }
        let failure = self.failure;
        let discarded: Vec<_> = failure.map_or_else(Vec::new, |reason| {
            self.pending
                .drain(..)
                .map(|intent| json!({"id": intent["id"], "reason": reason}))
                .collect()
        });
        let delivered = self.active.then_some(&self.snapshot);
        let (status, termination) = if !self.active {
            (self.starting_status.as_str(), "SKIPPED")
        } else if failure.is_some() {
            ("INACTIVE", "FATAL")
        } else {
            ("ACTIVE", "WAIT")
        };
        let mut output = json!({
            "hostFrames": self.frames,
            "decodedObservation": delivered,
            "status": status,
            "termination": termination,
            "failure": failure,
            "exceededLimit": self.exceeded_limit,
            "retryMatch": false,
            "messagesRead": self.messages_read,
            "remainingAttempts": self.attempts.to_string(),
            "violationsAdded": self.violations.to_string(),
            "forecastFeesMgc": self.fees.to_string(),
            "actionFeesMgc": "0",
            "pendingIntents": self.pending,
            "discardedIntents": discarded,
            "mandatoryChargesEligible": status != "BANKRUPT",
            "committedCashMgc": self.cash.to_string(),
            "activeFacilities": self.snapshot["activeFacilities"],
        });
        // The CLI includes counters for transcript outcomes that exercise a transport limit.
        if self.limit_reached || self.exceeded_limit.is_some() {
            output["acceptedCounters"] = self.transport.counters();
        }
        Ok(Replay {
            output,
            observation_sha256: self.observation_sha256,
            accepted_frames: self.accepted,
            byte_counters,
        })
    }
}

/// Decode a raw frame that has already cleared the host's quota gates.
pub fn retail_agent_message(raw: &[u8]) -> Result<Value> {
    transport_message(Protocol::Retail, raw)
}

fn transport_message(protocol: Protocol, raw: &[u8]) -> Result<Value> {
    let message = protocol.validate(raw)?;
    if !matches!(message["type"].as_str(), Some("INTENT" | "INFO_REQUEST" | "WAIT" | "ERROR")) {
        return Err(malformed("expected an Agent frame"));
    }
    Ok(message)
}

fn host_frame(protocol: Protocol, kind: &str, turn: u16, type_code: u32) -> Value {
    json!({
        "schemaVersion": protocol.version(),
        "type": kind,
        "turn": turn.to_string(),
        "id": (4 * u32::from(turn) + type_code).to_string(),
    })
}

fn tool_reply(protocol: Protocol, request: &str, turn: &str, id: &Value, result: Value) -> Value {
    let kind = if request == "INTENT" {
        "INTENT_ACK"
    } else {
        "INFO_RESPONSE"
    };
    let mut reply = json!({
        "schemaVersion": protocol.version(),
        "type": kind,
        "turn": turn,
        "id": id,
        "replyTo": id,
        "result": result,
    });
    if request == "INFO_REQUEST" {
        reply["tool"] = json!("forecast");
    }
    reply
}

fn rejected(code: &str) -> Value {
    json!({"status": "REJECTED", "code": code})
}

fn send(protocol: Protocol, frames: &mut Vec<Value>, frame: Value, message_limit: usize) -> Result<()> {
    let bytes = json_bytes(&frame)?;
    if bytes.len() > message_limit {
        let reason = "host frame exceeds the individual byte limit";
        return Err(match protocol {
            Protocol::Legacy => malformed(reason),
            Protocol::Retail => producer_error(reason),
        });
    }
    protocol.validate(&bytes)?;
    frames.push(frame);
    Ok(())
}

fn decimal<T: std::str::FromStr>(value: &Value) -> Result<T> {
    parse_unsigned(value.as_str().ok_or_else(|| malformed("expected a decimal string"))?)
}

fn prior(history: &Value, key: &str) -> Result<u128> {
    history.get(key).map_or(Ok(0), decimal)
}

fn json_bytes(value: &Value) -> Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(|e| malformed(e.to_string()))
}

fn producer_error(reason: impl Into<String>) -> CodecError {
    CodecError { code: "PRODUCER_CONTRACT", reason: reason.into() }
}

fn malformed(reason: impl Into<String>) -> CodecError {
    CodecError {
        code: "MALFORMED",
        reason: reason.into(),
    }
}
