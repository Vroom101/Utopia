use super::*;
use super::settlement::{Account, FEE};

pub(super) struct Protocol<'a> {
    inputs: &'a [Value],
    observations: &'a [Value],
    frames: &'a [Value],
    input: usize,
    observation: usize,
    frame: usize,
    retail: bool,
}

impl<'a> Protocol<'a> {
    pub fn new(inputs: &'a Value, observations: &'a Value, frames: &'a Value, retail: bool) -> Result<Self> {
        for document in [inputs, observations, frames] {
            check(document["schemaVersion"] == if retail { "0.9" } else { "0.8" }
                && document.as_object().is_some_and(|object| object.len() == 2), "SCHEMA")?;
        }
        Ok(Self { inputs: rows(&inputs["inputs"])?, observations: rows(&observations["observations"])?,
            frames: rows(&frames["frames"])?, input: 0, observation: 0, frame: 0, retail })
    }

    pub fn observation(&mut self, turn: u16, seat: usize, observation: &Value) -> Result<()> {
        let diagnostic = if self.retail { "OBSERVATION_MISMATCH" } else { "WRONG_OBSERVATION" };
        let row = self.observations.get(self.observation).ok_or(diagnostic)?;
        check(*row == json!({"turn": decimal(turn), "seatId": decimal(seat), "observation": observation}), diagnostic)?;
        self.observation += 1;
        Ok(())
    }

    pub fn finish(&self) -> Result<()> {
        check(self.input == self.inputs.len() && self.observation == self.observations.len()
            && self.frame == self.frames.len(), "EXTRA_PROTOCOL_EVIDENCE")
    }
}

impl Match<'_> {
    pub(super) fn collect(&mut self, protocol: &mut Protocol<'_>) -> Result<()> {
        let mut collecting_actions = false;
        loop {
            if let Some(failure) = self.trace.next_payload(self.turn, "RUNTIME_FAILURE") {
                let reason = string(&failure["reason"])?.to_owned();
                if matches!(reason.as_str(), "TIMEOUT" | "CRASH" | "MEMORY_LIMIT") {
                    let seat = number(&failure["seat"])?;
                    self.fail(seat, &reason)?;
                    continue;
                }
            }
            let Some(frame) = protocol.frames.get(protocol.frame) else { break };
            let turn: u16 = number(&frame["turn"])?;
            if turn > self.turn {
                break;
            }
            check(turn == self.turn && frame["beforeInput"] == decimal(protocol.input)
                && frame.as_object().is_some_and(|row| row.len() == 7), "BYTE_COUNTER_MISMATCH")?;
            let seat: usize = number(&frame["seatId"])?;
            let state = self.seats.get_mut(seat).ok_or("SCHEMA")?;
            check(state.status == Status::Active && !state.waited, "EVENT_ORDER")?;
            let raw_hex = string(&frame["rawPayloadHex"])?;
            let bytes = hex::decode(raw_hex).map_err(|_| "BYTE_COUNTER_MISMATCH")?;
            check(hex::encode(&bytes) == raw_hex, "BYTE_COUNTER_MISMATCH")?;
            check(frame["countersBefore"] == frame_counters(state), "BYTE_COUNTER_MISMATCH")?;
            let caps = &self.rules["runtime"]["byteLimits"];
            let mut parsed = None;
            let reason = if state.counters.messages >= number(&self.rules["turnCaps"]["agentMessages"])? {
                Some("MESSAGE_LIMIT")
            } else if state.counters.bytes + bytes.len() > number(&caps["maxTurnBytes"])?
                || state.match_bytes + bytes.len() > number(&caps["maxMatchBytes"])? {
                Some("BYTE_LIMIT")
            } else if bytes.len() > number(&caps["maxMessageBytes"])? {
                Some("MALFORMED")
            } else {
                parsed = if protocol.retail {
                    retail_document("runtime-message", &bytes).ok()
                } else {
                    codec::validate_json("runtime-message", &bytes).ok()
                }.filter(|message| matches!(message["type"].as_str(), Some("WAIT" | "INTENT" | "INFO_REQUEST" | "ERROR")));
                parsed.is_none().then_some("MALFORMED")
            };
            protocol.frame += 1;
            check(frame["failure"] == json!(reason), "BYTE_COUNTER_MISMATCH")?;
            if let Some(reason) = reason {
                check(frame["countersAfter"] == frame_counters(state), "BYTE_COUNTER_MISMATCH")?;
                self.fail(seat, &reason)?;
                continue;
            }
            let message = parsed.ok_or("SCHEMA")?;
            let input = protocol.inputs.get(protocol.input).ok_or("MISSING_AGENT_INPUT")?;
            check(*input == json!({"seatId": decimal(seat), "message": message}), "AGENT_INPUT_MISMATCH")?;
            protocol.input += 1;
            state.counters.messages += 1;
            state.counters.bytes += bytes.len();
            state.match_bytes += bytes.len();
            check(frame["countersAfter"] == frame_counters(state), "BYTE_COUNTER_MISMATCH")?;
            // Charge the host Turn before checking the Agent's claim or handling a protocol error.
            let kind = string(&message["type"])?;
            let is_request = matches!(kind, "INTENT" | "INFO_REQUEST");
            let uncorrelated = message["turn"] != decimal(self.turn)
                || (is_request && !state.seen_requests.insert((kind.to_owned(), message["id"].to_string())));
            if uncorrelated || kind == "ERROR" {
                self.violation(seat, "PHASE")?;
                continue;
            }
            match kind {
                "WAIT" => {
                    collecting_actions = true;
                    state.waited = true;
                    self.emit("WAIT_RECEIVED", json!({"seat": decimal(seat)}), "EVENT_ORDER")?;
                }
                "INTENT" => {
                    collecting_actions = true;
                    self.collect_intent(seat, &message["intent"])?;
                }
                "INFO_REQUEST" => self.forecast(seat, collecting_actions)?,
                _ => return Err("SCHEMA"),
            }
        }
        check(self.seats.iter().all(|seat| seat.status != Status::Active || seat.waited), "MISSING_WAIT")
    }

    fn collect_intent(&mut self, seat: usize, intent: &Value) -> Result<()> {
        let state = &mut self.seats[seat];
        if state.counters.economic >= number(&self.rules["turnCaps"]["economicIntents"])? {
            return self.violation(seat, "TURN_CAP");
        }
        if state.attempts == self.budget {
            return check(!self.trace.next_payload(self.turn, "INTENT_COLLECTED")
                .is_some_and(|payload| payload["seat"] == decimal(seat)), "TOOL_BUDGET_VIOLATION");
        }
        state.attempts += 1;
        state.counters.economic += 1;
        let index = state.intents.len();
        state.intents.push(intent.clone());
        let payload = json!({"seat": decimal(seat), "intentIndex": decimal(index), "intent": intent,
            "attemptsUsed": decimal(state.attempts), "attemptsRemaining": decimal(self.budget - state.attempts)});
        self.emit("INTENT_COLLECTED", payload, "TOOL_BUDGET_VIOLATION")
    }

    fn violation(&mut self, seat: usize, reason: &str) -> Result<()> {
        self.seats[seat].violations += 1;
        let violations = self.seats[seat].violations;
        self.emit("PROTOCOL_VIOLATION", json!({"seat": decimal(seat), "reason": reason,
            "violations": decimal(violations)}), "TOOL_BUDGET_VIOLATION")?;
        if violations == 3 {
            self.fail(seat, "PROTOCOL_VIOLATION")?;
        }
        Ok(())
    }

    fn fail(&mut self, seat: usize, reason: &str) -> Result<()> {
        let state = self.seats.get_mut(seat).ok_or("SCHEMA")?;
        check(state.status == Status::Active && !state.waited, "EVENT_ORDER")?;
        state.status = Status::Inactive;
        let intents = std::mem::take(&mut state.intents);
        self.emit("RUNTIME_FAILURE", json!({"seat": decimal(seat), "reason": reason}), "WRONG_RUNTIME_FAILURE")?;
        for index in 0..intents.len() {
            self.emit("INTENT_DISCARDED", json!({"seat": decimal(seat), "intentIndex": decimal(index),
                "reason": reason}), "WRONG_RUNTIME_FAILURE")?;
        }
        Ok(())
    }

    fn forecast(&mut self, seat: usize, collecting_actions: bool) -> Result<()> {
        if collecting_actions || self.rules["forecastEnabled"] != true {
            return self.violation(seat, "PHASE");
        }
        if self.seats[seat].counters.info >= number(&self.rules["turnCaps"]["infoRequests"])? {
            return self.violation(seat, "TURN_CAP");
        }
        self.emit("INFO_REQUESTED", json!({"seat": decimal(seat), "tool": "forecast"}), "WRONG_FORECAST")?;
        let fee = n(&self.rules["forecast"]["feeMgc"])?;
        let result = if self.seats[seat].attempts == self.budget {
            json!({"status": "REJECTED", "code": "BUDGET_EXHAUSTED"})
        } else {
            self.seats[seat].attempts += 1;
            self.seats[seat].counters.info += 1;
            if self.seats[seat].cash < fee {
                json!({"status": "REJECTED", "code": "NO_FEE_CASH"})
            } else {
                self.transfer(Account::Agent(seat), Account::Sink(FEE), fee, "FORECAST_FEE")?;
                self.forecast_result()?
            }
        };
        let used = self.seats[seat].attempts;
        self.emit("INFO_RESPONDED", json!({"seat": decimal(seat), "tool": "forecast", "result": result,
            "attemptsUsed": decimal(used), "attemptsRemaining": decimal(self.budget - used)}), "WRONG_FORECAST")
    }

    fn forecast_result(&self) -> Result<Value> {
        let signal = if let Some(retail) = &self.retail {
            retail.forecast_signal()?
        } else {
            let actual = self.regime.ok_or("WRONG_FORECAST")?;
            let accuracy = n(&self.rules["forecast"]["accuracyPct"])?;
            let draw = self.uniform(7, 0, 99)?;
            if draw < accuracy { actual } else {
                let wrong = usize::from(draw - accuracy >= (100 - accuracy) / 2);
                (0..3).filter(|index| *index != actual).nth(wrong).ok_or("WRONG_FORECAST")?
            }
        };
        let matrix = &self.rules["npc"]["transitionWeights"];
        let mut distribution = [0; 3];
        distribution[signal] = 1;
        let mut denominator = 1;
        let mut projections = Vec::new();
        for _ in 0..number::<usize>(&self.rules["forecast"]["projectionTurns"])? {
            let mut next = [0; 3];
            for (source, probability) in distribution.into_iter().enumerate() {
                for (destination, regime) in REGIMES.into_iter().enumerate() {
                    next[destination] = add(next[destination], mul(probability, n(&matrix[REGIMES[source]][regime])?)?)?;
                }
            }
            denominator = mul(denominator, 100)?;
            let mut row = map(REGIMES, next);
            row["denominator"] = decimal(denominator);
            projections.push(row);
            distribution = next;
        }
        Ok(json!({"status": "ACCEPTED", "signal": REGIMES[signal], "projections": projections}))
    }
}

fn frame_counters(seat: &Seat) -> Value {
    json!({"turnMessages": decimal(seat.counters.messages), "turnBytes": decimal(seat.counters.bytes),
        "matchBytes": decimal(seat.match_bytes)})
}
