//! Error type and small JSON/hash helpers shared by the Runner modules.

use std::fmt;

use canonical_codec as codec;
use serde_json::Value;

#[derive(Debug)]
pub struct RunnerError {
    pub code: &'static str,
    pub reason: String,
}

impl RunnerError {
    pub fn new(code: &'static str, reason: impl Into<String>) -> Self {
        Self { code, reason: reason.into() }
    }
}

impl fmt::Display for RunnerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.reason)
    }
}

impl std::error::Error for RunnerError {}

pub type Result<T> = std::result::Result<T, RunnerError>;

impl From<codec::CodecError> for RunnerError {
    fn from(error: codec::CodecError) -> Self {
        Self { code: error.code, reason: error.reason }
    }
}

impl From<economy_engine::EngineError> for RunnerError {
    fn from(error: economy_engine::EngineError) -> Self {
        Self { code: error.code, reason: error.reason }
    }
}

impl From<agent_runtime::process::ProcessError> for RunnerError {
    fn from(error: agent_runtime::process::ProcessError) -> Self {
        match error {
            agent_runtime::process::ProcessError::Protocol { code: "PRODUCER_CONTRACT", reason } =>
                Self::new("PRODUCER_CONTRACT", reason),
            _ => Self::new("PROCESS", error.to_string()),
        }
    }
}

impl From<std::io::Error> for RunnerError {
    fn from(error: std::io::Error) -> Self {
        Self::new("IO", error.to_string())
    }
}

impl From<serde_json::Error> for RunnerError {
    fn from(error: serde_json::Error) -> Self {
        Self::new("JSON", error.to_string())
    }
}

pub fn dec(value: impl ToString) -> Value {
    Value::String(value.to_string())
}

pub fn num(value: &Value) -> Result<u128> {
    let text = value.as_str().ok_or_else(|| RunnerError::new("SCHEMA", "expected a decimal string"))?;
    Ok(codec::parse_unsigned(text)?)
}

/// Canonical (RFC 8785) bytes of a JSON value: the on-disk form of every evidence document.
pub fn canon(value: &Value) -> Result<Vec<u8>> {
    Ok(codec::canonicalize_json(&serde_json::to_vec(value)?)?)
}

/// Typed SHA-256 (lowercase hex) of a schema-validated document.
pub fn typed(schema: &str, domain: &str, value: &Value) -> Result<String> {
    Ok(hex::encode(codec::sha256_json(domain, schema, &serde_json::to_vec(value)?)?))
}

/// Raw SHA-256 (lowercase hex) of exact bytes.
pub fn raw_sha(bytes: &[u8]) -> String {
    hex::encode(codec::sha256_raw(bytes))
}

pub fn validated(schema: &str, value: &Value) -> Result<Value> {
    Ok(codec::validate_json(schema, &serde_json::to_vec(value)?)?)
}

/// Version-selected validation: `retail` anchors the 0.9 economy; otherwise the frozen 0.8 path.
pub fn validated_for(retail: bool, schema: &str, value: &Value) -> Result<Value> {
    if retail {
        Ok(codec::validate_json::retail_anchored(schema, &serde_json::to_vec(value)?, "0.9")?)
    } else {
        validated(schema, value)
    }
}

/// Version-selected typed digest (lowercase hex) of a document.
pub fn typed_for(retail: bool, schema: &str, domain: &str, value: &Value) -> Result<String> {
    if retail {
        Ok(hex::encode(codec::sha256_json::retail(domain, schema, &serde_json::to_vec(value)?, "0.9")?))
    } else {
        typed(schema, domain, value)
    }
}
