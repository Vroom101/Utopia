use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex},
};

use regex_syntax::hir::{Class, Hir, HirKind, Look};
use serde_json::Value;

use crate::{Result, canonical, error};

macro_rules! schemas {
    ($($name:literal),+ $(,)?) => {
        static SCHEMAS: LazyLock<Vec<(&'static str, Value)>> = LazyLock::new(|| vec![
            $(($name, serde_json::from_str(include_str!(concat!(
                "../../../schemas/", $name, ".schema.json"
            ))).expect("frozen JSON schema"))),+
        ]);
    };
}

schemas!(
    "baseline-set", "byte-counter-sidecar", "calibration-report", "calibration-seed-set",
    "chain-evidence", "common", "event",
    "evidence-manifest", "final-matrix", "final-roster", "game-state", "match-manifest",
    "native-build-provenance", "observation-sidecar", "publication-manifest", "receipts",
    "replay-viewer-input", "result-manifest", "roster", "ruleset",
    "runtime-configuration", "runtime-message", "schedule-manifest", "schedule-policy",
    "season-manifest", "stage-result", "verification-report",
    "retail/common", "retail/ruleset", "retail/runtime-configuration",
    "retail/runtime-message", "retail/observation-sidecar", "retail/agent-inputs",
    "retail/byte-counter-sidecar",
    "retail/event", "retail/match-trace", "retail/game-state", "retail/calibration-report",
    "retail/match-manifest", "retail/season-manifest", "retail/result-manifest",
    "retail/evidence-manifest", "retail/verification-report", "retail/replay-viewer-input",
    "retail/scenario-genesis", "retail/scenario-turn", "retail/retail-scenario-context",
);

fn root(name: &str) -> Option<&'static Value> {
    SCHEMAS.iter().find(|(key, _)| *key == name).map(|(_, value)| value)
}

pub fn validate_json(schema: &str, input: &[u8]) -> Result<Value> {
    let value = canonical::parse_json(input)?;
    validate(schema, &value)?;
    Ok(value)
}

fn schema_location(name: &str) -> (&str, &str) {
    if name == "observation" {
        ("runtime-message", "/$defs/observation")
    } else {
        (name, "")
    }
}

pub(crate) fn validate(name: &str, value: &Value) -> Result<()> {
    let (schema, fragment) = schema_location(name);
    let document = root(schema).filter(|_| !schema.contains('/'))
        .ok_or_else(|| error("SCHEMA", format!("unknown schema {name}")))?;
    if name == "baseline-set" {
        check_baseline_artifacts(value)?;
    }
    validate_document(name, document, fragment, value)?;
    match name {
        "baseline-set" => check_baseline_order(value),
        "calibration-seed-set" => check_seed_order(value),
        _ => Ok(()),
    }
}

fn validate_document(name: &str, document: &Value, fragment: &str, value: &Value) -> Result<()> {
    let definition = document.pointer(fragment).expect("embedded schema definition");
    matches(definition, document, value).map_err(|reason| error("SCHEMA", format!("{name}: {reason}")))
}

/// Retail operations exported alongside the legacy validation function.
pub mod validate_json {
    use super::*;

    /// Validate a document using the closed 0.9 schema selected by its name.
    pub fn retail(name: &str, input: &[u8]) -> Result<Value> {
        validate_retail(name, input, None)
    }

    /// Validate a 0.9 document bound to an economy version supplied by the caller.
    pub fn retail_anchored(name: &str, input: &[u8], expected_version: &str) -> Result<Value> {
        validate_retail(name, input, Some(expected_version))
    }

    fn validate_retail(name: &str, input: &[u8], expected_version: Option<&str>) -> Result<Value> {
        let value = canonical::parse_json(input)?;
        let (schema, fragment) = schema_location(name);
        let document = root(&format!("retail/{schema}")).filter(|_| schema != "common")
            .ok_or_else(|| error("SCHEMA", format!("unknown retail schema {name}")))?;
        if let Some(expected) = expected_version {
            match expected {
                "0.9" => {}
                "0.8" => return Err(error("ECONOMY_VERSION_MISMATCH", format!("{name}: retail requires a 0.9 anchor, got {expected}"))),
                _ => return Err(error("SCHEMA", format!("{name}: unknown anchor {expected}"))),
            }
            let version = match value.get("schemaVersion") {
                None if name == "observation" => Some("0.8"),
                tag => tag.and_then(Value::as_str),
            };
            if version == Some("0.8") {
                return Err(error("ECONOMY_VERSION_MISMATCH", format!("{name}: expected {expected}, got 0.8")));
            }
            if version != Some(expected) {
                return Err(error("SCHEMA", format!("{name}: missing or unknown version")));
            }
            for (field, nested) in versioned_children(name, &value) {
                if nested["schemaVersion"] == "0.8" {
                    return Err(error("ECONOMY_VERSION_MISMATCH", format!("{name}.{field}: expected {expected}, got 0.8")));
                }
            }
        }
        validate_document(name, document, fragment, &value)?;
        if name == "replay-viewer-input" {
            check_retail_replay(&value)?;
        }
        Ok(value)
    }
}

fn versioned_children<'a>(name: &str, value: &'a Value) -> Vec<(&'static str, &'a Value)> {
    let fields: &[&str] = match name {
        "ruleset" => &["runtime"],
        "runtime-message" => &["observation"],
        "match-trace" => &["event"],
        "season-manifest" => &["config"],
        "calibration-report" => &["runtimeConfiguration"],
        "replay-viewer-input" => &["matchManifest", "initialState", "verification"],
        _ => &[],
    };
    let mut children: Vec<_> = fields.iter().map(|&field| (field, &value[field])).collect();
    let (array, field) = match name {
        "replay-viewer-input" => ("events", "event"),
        "observation-sidecar" => ("observations", "observation"),
        "agent-inputs" => ("inputs", "message"),
        _ => return children,
    };
    children.extend(list(value, array).iter().map(|row| {
        (field, if array == "events" { row } else { &row[field] })
    }));
    children
}

fn check_retail_replay(value: &Value) -> Result<()> {
    let manifest = &value["matchManifest"];
    let state = &value["initialState"];
    if value["seatOwnership"] != manifest["seats"] {
        return Err(error("SCHEMA", "retail replay seatOwnership must equal matchManifest.seats"));
    }
    if ["rulesetSha256", "scenarioSeed", "tierId"].iter().any(|&key| state[key] != manifest[key]) {
        return Err(error("SCENARIO_BINDING_MISMATCH", "retail replay genesis and Match manifest have different bindings"));
    }
    if state["priorityBaseSeat"] != manifest["priorityBaseSeat"] {
        return Err(error("PRIORITY_BASE_MISMATCH", "retail replay genesis and Match manifest have different priority"));
    }
    let digest = crate::sha256_domain("AGENTCAPITAL_STATE_V1", &[&canonical::encode(state)]);
    let genesis = hex::encode(digest);
    let first = &value["events"][0];
    if manifest["genesisStateSha256"] != genesis || first["type"] != "MATCH_START"
        || first["sequence"] != "1" || first["payload"]["genesisStateSha256"] != genesis
    {
        return Err(error("SCENARIO_BINDING_MISMATCH", "retail replay genesis digest differs from the Match manifest or MATCH_START"));
    }
    Ok(())
}

fn matches(rule: &Value, document: &Value, value: &Value) -> std::result::Result<(), String> {
    if let Some(reference) = rule["$ref"].as_str() {
        let (file, pointer) = reference.split_once('#').unwrap_or((reference, ""));
        let target = referenced_document(document, file);
        matches(target.pointer(pointer).expect("embedded schema reference"), target, value)?;
    }
    if let Some(kind) = rule["type"].as_str() {
        let valid = match kind {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "null" => value.is_null(),
            "boolean" => value.is_boolean(),
            _ => unreachable!("unsupported frozen schema type {kind}"),
        };
        if !valid {
            return Err(format!("expected {kind}"));
        }
    }
    if let Some(constant) = rule.get("const") && constant != value {
        return Err(format!("expected {constant}"));
    }
    if let Some(values) = rule["enum"].as_array() && !values.contains(value) {
        return Err("value is outside the enum".into());
    }
    if let Some(object) = value.as_object() {
        for key in list(rule, "required").iter().map(key_string) {
            if !object.contains_key(key) {
                return Err(format!("missing required property {key}"));
            }
        }
        for (key, child) in object {
            if let Some(property) = rule["properties"].get(key) {
                matches(property, document, child).map_err(|reason| format!("{key}: {reason}"))?;
            } else if rule["additionalProperties"] == false {
                return Err(format!("unknown property {key}"));
            }
        }
    }
    if let Some(values) = value.as_array() {
        if !within(rule, values.len(), "minItems", "maxItems", 0) {
            return Err("array length is outside the allowed range".into());
        }
        if rule["uniqueItems"] == true {
            let mut seen = HashSet::new();
            for item in values {
                if !seen.insert(item) {
                    return Err("duplicate array item".into());
                }
            }
        }
        if let Some(items) = rule.get("items") {
            for (index, item) in values.iter().enumerate() {
                matches(items, document, item).map_err(|reason| format!("[{index}]: {reason}"))?;
            }
        }
        if let Some(contains) = rule.get("contains") {
            let count = values.iter().filter(|item| matches(contains, document, item).is_ok()).count();
            if !within(rule, count, "minContains", "maxContains", 1) {
                return Err("array contains an invalid number of matching items".into());
            }
        }
    }
    if let Some(text) = value.as_str() {
        if !within(rule, text.chars().count(), "minLength", "maxLength", 0) {
            return Err("string length is outside the allowed range".into());
        }
        if let Some(pattern) = rule["pattern"].as_str() && !pattern_matches(pattern, text) {
            return Err("string fails the schema pattern".into());
        }
    }
    for subrule in list(rule, "allOf") {
        matches(subrule, document, value)?;
    }
    for (keyword, minimum, maximum) in [("oneOf", 1, 1), ("anyOf", 1, usize::MAX)] {
        if let Some(choices) = rule[keyword].as_array() {
            let count = choices.iter().filter(|choice| matches(choice, document, value).is_ok()).count();
            if !(minimum..=maximum).contains(&count) {
                return Err(format!("value fails {keyword}"));
            }
        }
    }
    if let Some(negated) = rule.get("not") && matches(negated, document, value).is_ok() {
        return Err("value matches an excluded form".into());
    }
    if let Some(condition) = rule.get("if") {
        let branch = if matches(condition, document, value).is_ok() { "then" } else { "else" };
        if let Some(branch) = rule.get(branch) {
            matches(branch, document, value)?;
        }
    }
    Ok(())
}

fn referenced_document<'a>(document: &'a Value, file: &str) -> &'a Value {
    const BASE: &str = "https://agentcapital.invalid/schemas/";
    const RETAIL_BASE: &str = "https://agentcapital.invalid/schemas/retail/";
    if file.is_empty() {
        return document;
    }
    let file = file.strip_suffix(".schema.json").expect("schema URI suffix");
    let name = if let Some(absolute) = file.strip_prefix(BASE) {
        absolute.to_owned()
    } else if let Some(parent) = file.strip_prefix("../") {
        parent.to_owned()
    } else if document["$id"].as_str().is_some_and(|id| id.starts_with(RETAIL_BASE)) {
        format!("retail/{file}")
    } else {
        file.to_owned()
    };
    root(&name).expect("embedded referenced schema")
}

fn list<'a>(rule: &'a Value, key: &str) -> &'a [Value] {
    rule[key].as_array().map_or(&[], Vec::as_slice)
}

fn key_string(value: &Value) -> &str {
    value.as_str().expect("schema property name")
}

fn within(rule: &Value, count: usize, min: &str, max: &str, default_min: u64) -> bool {
    (rule[min].as_u64().unwrap_or(default_min)..=rule[max].as_u64().unwrap_or(u64::MAX))
        .contains(&(count as u64))
}

fn check_baseline_artifacts(value: &Value) -> Result<()> {
    let mut seen = HashSet::new();
    for row in list(value, "baselines") {
        if let Some(digest) = row["artifactSha256"].as_str() && !seen.insert(digest) {
            return Err(error("DUPLICATE_BASELINE_ARTIFACT", "Baseline Artifacts must be distinct"));
        }
    }
    Ok(())
}

pub(crate) fn baseline_rank(id: &str) -> usize {
    ["Producer", "Manufacturer", "Trader", "Adaptive", "BuyAndHold"].iter()
        .position(|&name| name == id).expect("validated ranked Baseline identifier")
}

fn check_baseline_order(value: &Value) -> Result<()> {
    let mut previous = None;
    for row in list(value, "baselines") {
        let rank = baseline_rank(key_string(&row["baselineId"]));
        if previous.is_some_and(|previous| previous >= rank) {
            return Err(error("BASELINE_SET_ORDER", "Baseline IDs must be distinct and in declared order"));
        }
        previous = Some(rank);
    }
    Ok(())
}

pub(crate) fn check_baseline_identity(set: &Value, id: &str, artifact: &str) -> Result<()> {
    if list(set, "baselines").iter().any(|row| row["baselineId"] == id && row["artifactSha256"] == artifact) {
        return Ok(());
    }
    Err(error("BASELINE_IDENTITY_MISMATCH", format!("Baseline {id} and Artifact are absent from the frozen set")))
}

/// Seed-derivation identity check: separates unknown ID, foreign Artifact and unknown Artifact.
pub(crate) fn check_baseline_seed_identity(set: &Value, id: &str, artifact: &str) -> Result<()> {
    let rows = list(set, "baselines");
    let Some(row) = rows.iter().find(|row| row["baselineId"] == id) else {
        return Err(error("BASELINE_ID_UNKNOWN", format!("Baseline {id} is absent from the frozen set")));
    };
    if row["artifactSha256"] == artifact {
        return Ok(());
    }
    if rows.iter().any(|row| row["artifactSha256"] == artifact) {
        return Err(error("BASELINE_IDENTITY_MISMATCH", format!("Artifact does not belong to Baseline {id}")));
    }
    Err(error("BASELINE_ARTIFACT_UNKNOWN", "Artifact is absent from the frozen set"))
}

fn check_seed_order(value: &Value) -> Result<()> {
    let mut previous = None;
    for row in list(value, "scenarios") {
        let index: u32 = key_string(&row["scenarioIndex"]).parse().expect("validated uint32");
        if previous.is_some_and(|previous| previous >= index) {
            return Err(error("SEED_SET_ORDER", "Scenario indices must strictly increase"));
        }
        previous = Some(index);
    }
    Ok(())
}

const END: &str = r"(?![\s\S])";
const BUNDLE_PATH: &str =
    r"^(?:(?!/)(?![A-Za-z]:)(?!(?:[^/]+/)*\.{1,2}(?:/|$))[^/\\\u0000]+(?:/[^/\\\u0000]+)*)(?![\s\S])";

enum Pattern {
    BundlePath,
    Anchored(Hir),
    Excluding { excluded: Hir, accepted: Hir },
}

fn pattern_matches(pattern: &str, text: &str) -> bool {
    // A sidecar may carry a long bounded prefix of a rejected frame. This pattern
    // needs no regex state or allocation per byte, even when the frame is empty.
    if pattern == r"^(?:[0-9a-f]{2})*(?![\s\S])" {
        return text.len() % 2 == 0
            && text.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    }
    static PATTERNS: LazyLock<Mutex<HashMap<String, Pattern>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
    let mut cache = PATTERNS.lock().expect("pattern cache");
    match cache.entry(pattern.to_owned()).or_insert_with(|| compile_pattern(pattern)) {
        Pattern::BundlePath => {
            let bytes = text.as_bytes();
            !text.contains(['\\', '\0'])
                && !(bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.get(1) == Some(&b':'))
                && text.split('/').all(|part| !matches!(part, "" | "." | ".."))
        }
        Pattern::Anchored(hir) => ends(hir, text, 0).contains(&text.len()),
        Pattern::Excluding { excluded, accepted } => {
            ends(accepted, text, 0).contains(&text.len())
                && !text.char_indices().any(|(offset, _)| !ends(excluded, text, offset).is_empty())
        }
    }
}

// The frozen patterns are anchored. The only search lookaheads outside bundle
// paths exclude substrings in build provenance. The final guard is a strict EOF.
fn compile_pattern(pattern: &str) -> Pattern {
    fn parse(expression: &str) -> Hir {
        // The provenance pattern uses ECMAScript's whitespace class.
        let expression = expression.replace(r"\s", r"\x{0009}-\x{000d}\x{0020}\x{00a0}\x{1680}\x{2000}-\x{200a}\x{2028}\x{2029}\x{202f}\x{205f}\x{3000}\x{feff}");
        regex_syntax::Parser::new().parse(&expression).expect("supported frozen regex")
    }

    if pattern == BUNDLE_PATH {
        return Pattern::BundlePath;
    }
    let body = pattern.strip_suffix(END).expect("strict end guard");
    if let Some(body) = body.strip_prefix(r"^(?![\s\S]*") {
        let (excluded, accepted) = body.rsplit_once("))[").expect("provenance lookahead");
        Pattern::Excluding {
            excluded: parse(&format!("{excluded})")),
            accepted: parse(&format!("^[{accepted}")),
        }
    } else {
        Pattern::Anchored(parse(body))
    }
}

// Evaluate only the regex constructs present in the frozen patterns. Carry
// input positions through alternatives and repeats without recursive backtracking.
fn ends(hir: &Hir, text: &str, start: usize) -> Vec<usize> {
    match hir.kind() {
        HirKind::Empty => vec![start],
        HirKind::Literal(literal) if text.as_bytes()[start..].starts_with(&literal.0) => {
            vec![start + literal.0.len()]
        }
        HirKind::Class(Class::Unicode(class)) => text[start..].chars().next()
            .filter(|ch| class.iter().any(|range| (range.start()..=range.end()).contains(ch)))
            .map(|ch| start + ch.len_utf8()).into_iter().collect(),
        HirKind::Look(Look::Start) if start == 0 => vec![start],
        HirKind::Capture(capture) => ends(&capture.sub, text, start),
        HirKind::Concat(parts) => parts.iter().fold(vec![start], |positions, part| {
            advance(part, text, &positions)
        }),
        HirKind::Alternation(parts) => {
            let mut positions: Vec<_> = parts.iter().flat_map(|part| ends(part, text, start)).collect();
            positions.sort_unstable();
            positions.dedup();
            positions
        }
        HirKind::Repetition(repeat) => {
            let mut positions = vec![start];
            let mut accepted = Vec::new();
            let maximum = repeat.max.map_or(text.len() + 1, |limit| limit as usize);
            for count in 0..=maximum {
                if count >= repeat.min as usize {
                    accepted.extend_from_slice(&positions);
                }
                let next = advance(&repeat.sub, text, &positions);
                if next.is_empty() || (next == positions && count >= repeat.min as usize) {
                    break;
                }
                positions = next;
            }
            accepted.sort_unstable();
            accepted.dedup();
            accepted
        }
        HirKind::Literal(_) | HirKind::Look(Look::Start) => Vec::new(),
        other => unreachable!("unsupported frozen regex instruction {other:?}"),
    }
}

fn advance(hir: &Hir, text: &str, from: &[usize]) -> Vec<usize> {
    let mut positions: Vec<_> = from.iter().flat_map(|&position| ends(hir, text, position)).collect();
    positions.sort_unstable();
    positions.dedup();
    positions
}
