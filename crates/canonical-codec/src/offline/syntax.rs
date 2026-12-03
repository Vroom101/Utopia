//! Closed-object and scalar syntax checks shared by the offline documents.

use serde_json::{Map, Value};

use crate::{Result, error, parse_unsigned};

pub(super) fn schema(reason: impl Into<String>) -> crate::CodecError {
    error("OFFLINE_SCHEMA", reason)
}

/// The object with exactly `fields` (no more, no fewer).
pub(super) fn closed<'a>(value: &'a Value, fields: &[&str], what: &str) -> Result<&'a Map<String, Value>> {
    let object = value.as_object().ok_or_else(|| schema(format!("{what} must be an object")))?;
    if object.len() != fields.len() || fields.iter().any(|field| !object.contains_key(*field)) {
        return Err(schema(format!("{what} must contain exactly {fields:?}")));
    }
    Ok(object)
}

pub(super) fn text<'a>(value: &'a Value, what: &str) -> Result<&'a str> {
    value.as_str().ok_or_else(|| schema(format!("{what} must be a string")))
}

pub(super) fn is_token(text: &str) -> bool {
    let bytes = text.as_bytes();
    (1..=32).contains(&bytes.len()) && bytes[0].is_ascii_lowercase()
        && bytes.iter().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_')
}

pub(super) fn token<'a>(value: &'a Value, what: &str) -> Result<&'a str> {
    let text = text(value, what)?;
    if is_token(text) { Ok(text) } else { Err(schema(format!("{what} is not a valid token"))) }
}

pub(super) fn label<'a>(value: &'a Value, what: &str) -> Result<&'a str> {
    let text = text(value, what)?;
    let ok = (1..=64).contains(&text.len()) && text.bytes().all(|byte| (0x20..=0x7e).contains(&byte) && byte != b'"' && byte != 0x5c);
    if ok { Ok(text) } else { Err(schema(format!("{what} is not a printable label"))) }
}

pub(super) fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub(super) fn digest<'a>(value: &'a Value, what: &str) -> Result<&'a str> {
    let text = text(value, what)?;
    if is_digest(text) { Ok(text) } else { Err(schema(format!("{what} must be 64 lowercase hex characters"))) }
}

pub(super) fn u32_of(value: &Value, what: &str) -> Result<u32> {
    parse_unsigned(text(value, what)?).map_err(|_| schema(format!("{what} must be a canonical u32 decimal string")))
}

pub(super) fn digest_bytes(text: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    hex::decode_to_slice(text, &mut out).expect("validated digest");
    out
}

pub(super) fn dec(value: impl ToString) -> Value {
    Value::String(value.to_string())
}
