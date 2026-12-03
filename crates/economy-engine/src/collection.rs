use super::*;

const REGIMES: [&str; 3] = ["LOW", "NORMAL", "HIGH"];

impl Engine<'_> {
    pub(super) fn collect(&mut self, input: &Value) -> Result<()> {
        let entries = input["agentInputs"].as_array().ok_or_else(|| EngineError::invalid("expected agentInputs array"))?;
        let sizes = input["agentInputPayloadBytes"].as_array().filter(|items| items.len() == entries.len())
            .ok_or_else(|| EngineError::invalid("expected one payload size per accepted input"))?;
        let failures = input["runtimeFailureObservations"].as_array()
            .ok_or_else(|| EngineError::invalid("expected runtimeFailureObservations array"))?;
        let mut by_cursor = vec![Vec::new(); entries.len() + 1];
        for failure in failures {
            let cursor = number(&failure["beforeInput"])?;
            if cursor > entries.len() as u128 || cursor > u32::MAX as u128 {
                return Err(EngineError::invalid("Runtime failure cursor is out of range"));
            }
            let seat = self.seat_index(&failure["seatId"])?;
            let reason = string(&failure["reason"])?;
            if !matches!(reason, "MALFORMED" | "MESSAGE_LIMIT" | "BYTE_LIMIT" | "TIMEOUT" | "CRASH"
                | "MEMORY_LIMIT" | "PROTOCOL_VIOLATION")
            {
                return Err(EngineError::invalid("invalid Runtime failure reason"));
            }
            by_cursor[cursor as usize].push((seat, reason));
        }
        for (index, failures) in by_cursor.into_iter().enumerate() {
            for (seat, reason) in failures {
                self.fail_seat(seat, reason)?;
            }
            if let Some(entry) = entries.get(index) {
                let seat = self.seat_index(&entry["seatId"])?;
                self.collect_frame(seat, index, &entry["message"], number(&sizes[index])?)?;
            }
        }
        for seat in self.state["seats"].as_array().unwrap() {
            if seat["status"] == "ACTIVE" && seat["waitReceived"] != true {
                return Err(EngineError::invalid("active Seat did not terminate with WAIT"));
            }
        }
        Ok(())
    }

    fn collect_frame(&mut self, seat: usize, index: usize, message: &Value, bytes: u128) -> Result<()> {
        let row = &mut self.state["seats"][seat];
        if row["status"] != "ACTIVE" {
            return Err(EngineError::invalid("accepted input belongs to an inactive Seat"));
        }
        let caps = &self.rules["turnCaps"];
        let limits = &self.rules["runtime"]["byteLimits"];
        let counters = &mut row["turnCounters"];
        let messages = add(number(&counters["agentMessages"])?, 1)?;
        let turn_bytes = add(number(&counters["agentBytes"])?, bytes)?;
        let match_bytes = add(number(&row["matchAgentBytes"])?, bytes)?;
        if messages > number(&caps["agentMessages"])?
            || turn_bytes > number(&limits["maxTurnBytes"])?
            || match_bytes > number(&limits["maxMatchBytes"])?
            || bytes == 0 || bytes > number(&limits["maxMessageBytes"])?
        {
            return Err(EngineError::invalid("accepted frame exceeds a transport limit"));
        }
        if self.retail {
            retail::validate("runtime-message", message)?;
        } else {
            canonical_codec::validate_json("runtime-message", message.to_string().as_bytes())?;
        }
        // Accounting follows the host's Turn, never the Turn the Agent claims.
        let claimed_turn = number(&message["turn"])?;
        row["turnCounters"]["agentMessages"] = wire(messages);
        row["turnCounters"]["agentBytes"] = wire(turn_bytes);
        row["matchAgentBytes"] = wire(match_bytes);

        let kind = string(&message["type"])?;
        // Correlation: a wrong claimed Turn, or a request id repeated within the Turn, is a violation
        // (reason PHASE). The frame was already charged to the host Turn; its Action is not executed.
        let is_request = matches!(kind, "INTENT" | "INFO_REQUEST");
        let uncorrelated = claimed_turn != u128::from(self.turn)
            || (is_request && !self.seen_requests[seat].insert((kind.to_owned(), message["id"].to_string())));
        if uncorrelated || kind == "ERROR" {
            return self.violation(seat, index, "PHASE");
        }
        let class = match kind {
            "WAIT" => None,
            "INFO_REQUEST" => Some("infoRequests"),
            "INTENT" => Some("economicIntents"),
            _ => return Err(EngineError::invalid("expected an Agent-originated message")),
        };
        let wrong_phase = row["waitReceived"] == true || (kind == "INFO_REQUEST"
            && (self.rules["forecastEnabled"] == false || !self.pending[seat].is_empty()));
        let exceeds_cap = if let Some(class) = class {
            number(&row["turnCounters"][class])? >= number(&caps[class])?
        } else {
            false
        };
        if wrong_phase || exceeds_cap {
            let reason = if wrong_phase { "PHASE" } else { "TURN_CAP" };
            return self.violation(seat, index, reason);
        }
        let Some(class) = class else {
            row["waitReceived"] = json!(true);
            return self.emit("WAIT_RECEIVED", json!({"seat": wire(seat)}));
        };
        let used = number(&row["attemptsUsed"])?;
        if used >= self.budget {
            self.collection_rejection(seat, index, "BUDGET_EXHAUSTED");
            return Ok(());
        }
        let used = add(used, 1)?;
        row["attemptsUsed"] = wire(used);
        self.accounting[seat]["usedAfter"] = wire(used);
        increment(&mut row["turnCounters"][class], 1)?;

        if kind == "INFO_REQUEST" {
            return self.forecast(seat, used);
        }
        let intent_index = self.pending[seat].len();
        let intent = message["intent"].clone();
        self.emit("INTENT_COLLECTED", json!({
            "seat": wire(seat), "intentIndex": wire(intent_index), "intent": intent,
            "attemptsUsed": wire(used), "attemptsRemaining": wire(sub(self.budget, used)?),
        }))?;
        self.pending[seat].push(intent);
        Ok(())
    }

    fn collection_rejection(&mut self, seat: usize, index: usize, code: &str) {
        self.accounting[seat]["collectionRejections"].as_array_mut().unwrap()
            .push(json!({"inputIndex": wire(index), "code": code}));
    }

    fn violation(&mut self, seat: usize, index: usize, reason: &str) -> Result<()> {
        self.collection_rejection(seat, index, "PROTOCOL_VIOLATION");
        let count = &mut self.state["seats"][seat]["protocolViolations"];
        increment(count, 1)?;
        let count = number(count)?;
        self.emit("PROTOCOL_VIOLATION", json!({"seat": wire(seat), "reason": reason, "violations": wire(count)}))?;
        if count >= 3 {
            self.fail_seat(seat, "PROTOCOL_VIOLATION")?;
        }
        Ok(())
    }

    fn fail_seat(&mut self, seat: usize, reason: &str) -> Result<()> {
        if self.state["seats"][seat]["status"] != "ACTIVE" {
            return Err(EngineError::invalid("Runtime failure belongs to an inactive Seat"));
        }
        self.state["seats"][seat]["status"] = json!("INACTIVE");
        self.emit("RUNTIME_FAILURE", json!({"seat": wire(seat), "reason": reason}))?;
        let discarded = std::mem::take(&mut self.pending[seat]);
        for index in 0..discarded.len() {
            self.emit("INTENT_DISCARDED", json!({"seat": wire(seat), "intentIndex": wire(index), "reason": reason}))?;
        }
        Ok(())
    }

    fn forecast(&mut self, seat: usize, used: u128) -> Result<()> {
        self.emit("INFO_REQUESTED", json!({"seat": wire(seat), "tool": "forecast"}))?;
        let fee = number(&self.rules["forecast"]["feeMgc"])?;
        let result = if number(&self.state["seats"][seat]["cashMgc"])? < fee {
            json!({"status": "REJECTED", "code": "NO_FEE_CASH"})
        } else {
            let signal = string(&self.context["forecastSignal"])?;
            let projections = self.forecast_projections(signal)?;
            self.transfer(Account::Seat(seat), Account::Sink("FEE"), fee, "FORECAST_FEE")?;
            json!({"status": "ACCEPTED", "signal": signal, "projections": projections})
        };
        self.emit("INFO_RESPONDED", json!({
            "seat": wire(seat), "tool": "forecast", "result": result,
            "attemptsUsed": wire(used), "attemptsRemaining": wire(sub(self.budget, used)?),
        }))
    }

    fn forecast_projections(&self, signal: &str) -> Result<Vec<Value>> {
        if !REGIMES.contains(&signal) {
            return Err(EngineError::invalid("expected a forecast regime signal"));
        }
        // Project from the public signal, including only the disclosed transition matrix.
        let mut weights = REGIMES.map(|regime| u128::from(regime == signal));
        let mut denominator = 1;
        let mut projections = Vec::new();
        for _ in 0..number(&self.rules["forecast"]["projectionTurns"])? {
            let mut next = [0; 3];
            for (from, weight) in REGIMES.into_iter().zip(weights) {
                for (to, target) in REGIMES.into_iter().zip(&mut next) {
                    let chance = number(&self.rules["npc"]["transitionWeights"][from][to])?;
                    *target = add(*target, mul(weight, chance)?)?;
                }
            }
            denominator = mul(denominator, 100)?;
            weights = next;
            projections.push(json!({
                "LOW": wire(weights[0]), "NORMAL": wire(weights[1]), "HIGH": wire(weights[2]),
                "denominator": wire(denominator),
            }));
        }
        Ok(projections)
    }

    fn seat_index(&self, value: &Value) -> Result<usize> {
        let seat = number(value)?;
        if seat >= self.seats as u128 {
            return Err(EngineError::invalid("Seat is out of range"));
        }
        Ok(seat as usize)
    }
}
