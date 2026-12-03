use std::collections::BTreeSet;

use crate::*;

pub(crate) struct Trace {
    events: Vec<Value>,
    end: Value,
    cursor: usize,
    state_digests_match: bool,
    fills: BTreeSet<(String, String)>,
    retail: bool,
}

impl Trace {
    pub fn read(bytes: &[u8], manifest: &Value) -> Result<Self> {
        if manifest["schemaVersion"] == "0.9" {
            return Self::read_retail(bytes, manifest);
        }
        let source = std::str::from_utf8(bytes).map_err(|_| "SCHEMA")?;
        let mut lines = source.lines();
        let parse = |line: &str| codec::parse_json(line.as_bytes()).map_err(|error| error.code);
        let header = parse(lines.next().ok_or("MISSING_TRACE_HEADER")?)?;
        let manifest_hash = digest(manifest, "MATCH_MANIFEST", "match-manifest")?;
        check(header == json!({"schemaVersion": "0.8", "type": "TRACE_HEADER",
            "matchManifestSha256": hex::encode(manifest_hash)}), "WRONG_MATCH_MANIFEST")?;
        let mut previous = codec::sha256_event_genesis(&manifest_hash);
        let mut events = Vec::new();
        while let Some(line) = lines.next() {
            let record = parse(line)?;
            if record["type"] == "TRACE_END" {
                check(lines.next().is_none() && record["schemaVersion"] == "0.8", "EVENT_ORDER")?;
                match string(&record["status"])? {
                    "VOIDED" => {
                        check(record.as_object().is_some_and(|fields| fields.len() == 4)
                            && matches!(record["reason"].as_str(), Some("HOST_CRASH" | "SHARED_WORKER_FAILURE"
                                | "CORRUPTED_ENGINE_STATE" | "HOST_RESOURCE_EXHAUSTION" | "EVIDENCE_STORAGE_FAILURE"))
                            && !events.iter().any(|event: &Value| event["type"] == "MATCH_END"),
                            "UNACCOUNTED_INFRASTRUCTURE_RETRY")?;
                    }
                    "COMPLETED" => (),
                    _ => return Err("SCHEMA"),
                }
                return Ok(Self { events, end: record, cursor: 0, state_digests_match: true, fills: BTreeSet::new(), retail: false });
            }
            let event = &record["event"];
            check(record["type"] == "EVENT" && record["schemaVersion"] == "0.8"
                && record.as_object().is_some_and(|fields| fields.len() == 4)
                && event["sequence"] == decimal(events.len() + 1), "EVENT_ORDER")?;
            previous = codec::sha256_event(&previous, &serde_json::to_vec(event).map_err(|_| "SCHEMA")?)
                .map_err(|error| error.code)?;
            check(hex::encode(previous) == record["eventSha256"], "WRONG_EVENT_HASH")?;
            events.push(event.clone());
        }
        Err("MISSING_TRACE_END")
    }

    fn read_retail(bytes: &[u8], manifest: &Value) -> Result<Self> {
        Self::read_retail_bound(bytes, || retail_digest(manifest, "MATCH_MANIFEST", "match-manifest"))
    }

    /// An OFFLINE calibration trace: the production 0.9 trace format whose header and event-chain genesis bind the
    /// given `OFFLINE_CAL_MATCH_MANIFEST` digest instead of a tournament `MATCH_MANIFEST` digest.
    pub fn read_offline(bytes: &[u8], manifest_hash: [u8; 32]) -> Result<Self> {
        let trace = Self::read_retail_bound(bytes, || Ok(manifest_hash))?;
        check(!trace.voided() || trace.events.is_empty(), "OFFLINE_VOID_TRACE")?;
        Ok(trace)
    }

    fn read_retail_bound(bytes: &[u8], bound_digest: impl FnOnce() -> Result<[u8; 32]>) -> Result<Self> {
        let source = std::str::from_utf8(bytes).map_err(|_| "SCHEMA")?;
        let mut lines = source.lines();
        let read = |line: &str| retail_document("match-trace", line.as_bytes());
        let header = read(lines.next().ok_or("MISSING_TRACE_HEADER")?)?;
        let manifest_hash = bound_digest()?;
        check(header["type"] == "TRACE_HEADER" && header["matchManifestSha256"] == hex::encode(manifest_hash),
            "WRONG_MATCH_MANIFEST")?;
        let mut previous = codec::sha256_event_genesis(&manifest_hash);
        let mut events = Vec::new();
        while let Some(line) = lines.next() {
            let record = read(line)?;
            if record["type"] == "TRACE_END" {
                check(lines.next().is_none(), "EVENT_ORDER")?;
                check(record["status"] != "VOIDED" || !events.iter().any(|event: &Value| event["type"] == "MATCH_END"),
                    "UNACCOUNTED_INFRASTRUCTURE_RETRY")?;
                return Ok(Self { events, end: record, cursor: 0, state_digests_match: true, fills: BTreeSet::new(), retail: true });
            }
            let event = &record["event"];
            check(record["type"] == "EVENT" && event["sequence"] == decimal(events.len() + 1), "EVENT_ORDER")?;
            previous = codec::sha256_event::retail(&previous, &serde_json::to_vec(event).map_err(|_| "SCHEMA")?, "0.9")
                .map_err(|error| error.code)?;
            check(hex::encode(previous) == record["eventSha256"], "WRONG_EVENT_HASH")?;
            events.push(event.clone());
        }
        Err("MISSING_TRACE_END")
    }

    pub fn voided(&self) -> bool {
        self.end["status"] == "VOIDED"
    }

    pub fn coverage(&self, turns: u16) -> Result<()> {
        let seen: BTreeSet<_> = self.events.iter().map(|event| number::<u16>(&event["turn"]))
            .collect::<Result<_>>()?;
        check((1..=turns).all(|turn| seen.contains(&turn)), "MISSING_TURN")
    }

    pub fn next_payload(&self, turn: u16, kind: &str) -> Option<&Value> {
        let event = self.events.get(self.cursor)?;
        (event["turn"] == decimal(turn) && event["type"] == kind).then(|| &event["payload"])
    }

    pub fn next_sequence(&self) -> usize {
        self.cursor + 1
    }

    pub fn retail_purchase(&self, turn: u16) -> Option<&Value> {
        for event in self.events.iter().skip(self.cursor).take(3) {
            if event["turn"] != decimal(turn) {
                break;
            }
            if event["type"] == "NPC_PURCHASED" {
                return Some(&event["payload"]);
            }
            if event["type"] != "LEDGER_TRANSFER"
                || !matches!(event["payload"]["reason"].as_str(), Some("NPC_PURCHASE" | "ONLINE_FULFILMENT")) {
                break;
            }
        }
        None
    }

    pub fn expect_mandatory_charge(&self, turn: u16, seat: usize, due: u128) -> Result<()> {
        let payload = self.next_payload(turn, "LEDGER_TRANSFER").ok_or("RETAIL_UPKEEP_COST")?;
        check(payload["reason"] != "BANKRUPTCY_SEIZURE", "RETAIL_BANKRUPTCY_MISMATCH")?;
        check(payload == &json!({"from": {"kind": "AGENT", "seat": decimal(seat)}, "to": {"kind": "FEE"},
            "amountMgc": decimal(due), "reason": "MANDATORY_CHARGES"}), "RETAIL_UPKEEP_COST")
    }

    pub fn begin_turn(&mut self) {
        self.fills.clear();
    }

    pub fn expect(&mut self, turn: u16, kind: &str, payload: Value, diagnostic: &'static str) -> Result<()> {
        if self.retail {
            let actual = self.events.get(self.cursor).ok_or(diagnostic)?;
            let reason = &actual["payload"]["reason"];
            let diagnostic = if payload["reason"] == "ONLINE_FULFILMENT" && reason != "ONLINE_FULFILMENT" {
                "NPC_FULFILMENT_MISSING"
            } else if reason == "ONLINE_SETUP" {
                "RETAIL_SETUP_COST"
            } else if actual["type"] == "BANKRUPTCY" || reason == "BANKRUPTCY_SEIZURE"
                || payload["reason"] == "BANKRUPTCY_SEIZURE" || payload["reason"] == "BANKRUPTCY_INVENTORY"
                || payload["reason"] == "BANKRUPTCY_WORK_IN_PROGRESS" {
                "RETAIL_BANKRUPTCY_MISMATCH"
            } else if actual["type"] == "LEDGER_TRANSFER" && actual["payload"]["to"]["kind"] == "NPC_WALLET" {
                "NPC_WALLET_FUNDING"
            } else if kind == "PROTOCOL_VIOLATION" && actual["type"] == "INFO_REQUESTED" {
                // The Ruleset disables Forecast, so a recorded answer would reveal the sealed signal.
                "WRONG_FORECAST"
            } else if kind == "TURN_STATE_DIGEST" && actual["type"] == "SALES_CONFIGURED" {
                "RETAIL_LISTING_UNAUTHORISED"
            } else if kind == "TURN_STATE_DIGEST" && actual["type"] != kind {
                "EVENT_ORDER"
            } else { diagnostic };
            check(actual["type"] == kind && actual["turn"] == decimal(turn)
                && actual["payload"] == payload, diagnostic)?;
            self.cursor += 1;
            return Ok(());
        }
        let missing = if kind == "TURN_STATE_DIGEST" { "MISSING_REQUIRED_PHASE" } else { diagnostic };
        let actual = self.events.get(self.cursor).ok_or(missing)?;
        let actual_type = string(&actual["type"])?;
        let found = &actual["payload"];
        if actual_type == "GOODS_FILLED" {
            let key = (string(&found["seat"])?.to_owned(), string(&found["intentIndex"])?.to_owned());
            check(!self.fills.contains(&key), "DUPLICATE_SALE")?;
            self.fills.insert(key);
        }
        if actual_type == "WAIT_RECEIVED" && self.cursor > 0 {
            let previous = &self.events[self.cursor - 1];
            check(previous["type"] != actual_type || previous["turn"] != actual["turn"]
                || previous["payload"] != *found, "DUPLICATE_EVENT")?;
        }
        if kind == "TURN_STATE_DIGEST" {
            check(actual_type == kind && actual["turn"] == decimal(turn), "MISSING_REQUIRED_PHASE")?;
            // Keep replaying the independently derived state so a later explicit transition can
            // identify which committed field diverged. A digest mismatch still fails verification.
            self.state_digests_match &= *found == payload;
            self.cursor += 1;
            return Ok(());
        }
        if actual_type == "BANKRUPTCY" || found["reason"] == "BANKRUPTCY_SEIZURE" {
            check(kind == actual_type && payload == *found, "WRONG_BANKRUPTCY_TRANSITION")?;
        }
        if kind == "LEDGER_TRANSFER" && payload["reason"] == "GOODS_FILL" && found["reason"] == "GOODS_FILL" {
            check(found["to"] == payload["to"], "WRONG_CLEARING_PRIORITY")?;
            check(n(&found["amountMgc"])? <= n(&payload["amountMgc"])?, "TREASURY_OVERPAYMENT")?;
        }
        if actual_type == kind {
            match kind {
                "SHOCK_APPLIED" => check(found["direction"] == payload["direction"], "WRONG_SHOCK_DIRECTION")?,
                "JOB_STARTED" => check(found["job"]["id"] == payload["job"]["id"], "WRONG_JOB_ID_PROGRESSION")?,
                "GOODS_FILLED" => {
                    check(found["seat"] == payload["seat"] && found["intentIndex"] == payload["intentIndex"],
                        "WRONG_CLEARING_PRIORITY")?;
                    check(n(&found["paidMgc"])? <= n(&payload["paidMgc"])?, "TREASURY_OVERPAYMENT")?;
                }
                _ => (),
            }
        }
        check(actual_type == kind && actual["turn"] == decimal(turn) && *found == payload, diagnostic)?;
        self.cursor += 1;
        Ok(())
    }

    pub fn finish(&self, balances: Value) -> Result<()> {
        check(self.cursor == self.events.len(), "EVENT_ORDER")?;
        check(self.state_digests_match, "WRONG_STATE_DIGEST")?;
        if self.retail {
            check(self.end["terminalBalances"]["GENESIS_PART"] == balances["GENESIS_PART"],
                "GENESIS_SINK_MISMATCH")?;
            check(self.end["terminalBalances"]["npcWallets"] == balances["npcWallets"], "NPC_WALLET_FUNDING")?;
        }
        check(self.end == json!({"schemaVersion": if self.retail { "0.9" } else { "0.8" }, "type": "TRACE_END", "status": "COMPLETED",
            "terminalBalances": balances}), "INVALID_TRANSFER")
    }
}
