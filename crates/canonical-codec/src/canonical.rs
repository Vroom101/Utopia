use std::fmt::{self, Write};

use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

use crate::{Result, error};

pub fn canonicalize_json(input: &[u8]) -> Result<Vec<u8>> {
    Ok(encode(&parse_json(input)?))
}

/// Parse UTF-8 JSON and reject duplicate keys before projecting to a JSON value.
pub fn parse_json(input: &[u8]) -> Result<Value> {
    let text = std::str::from_utf8(input).map_err(|e| error("UTF8", e.to_string()))?;
    serde_json::from_str::<UniqueValue>(text)
        .map(|value| value.0)
        .map_err(|e| {
            let message = e.to_string();
            let code = if message.starts_with("duplicate JSON key ") {
                "DUPLICATE_KEY"
            } else if message.starts_with("number out of range") {
                "NUMBER_RANGE"
            } else {
                "JSON"
            };
            error(code, message)
        })
}

struct UniqueValue(Value);

impl<'de> Deserialize<'de> for UniqueValue {
    fn deserialize<D: Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
        de.deserialize_any(UniqueVisitor).map(Self)
    }
}

struct UniqueVisitor;

impl<'de> Visitor<'de> for UniqueVisitor {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON without duplicate object keys")
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> std::result::Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> std::result::Result<Value, E> {
        Ok(Value::String(value.to_owned()))
    }

    fn visit_unit<E: de::Error>(self) -> std::result::Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> std::result::Result<Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> std::result::Result<Value, E> {
        Ok(value.into())
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> std::result::Result<Value, E> {
        Ok(value.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(UniqueValue(value)) = seq.next_element()? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Value, A::Error> {
        let mut fields = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if fields.contains_key(&key) {
                return Err(de::Error::custom(format!("duplicate JSON key {key:?}")));
            }
            let UniqueValue(value) = map.next_value()?;
            fields.insert(key, value);
        }
        Ok(Value::Object(fields))
    }
}

pub(crate) fn encode(value: &Value) -> Vec<u8> {
    let mut output = String::new();
    write_value(value, &mut output);
    output.into_bytes()
}

fn write_value(value: &Value, output: &mut String) {
    match value {
        Value::Object(fields) => {
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_unstable_by(|(left, _), (right, _)| left.encode_utf16().cmp(right.encode_utf16()));
            output.push('{');
            for (index, (key, value)) in fields.into_iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                output.push_str(&serde_json::to_string(key).expect("string serialization"));
                output.push(':');
                write_value(value, output);
            }
            output.push('}');
        }
        Value::Array(values) => {
            output.push('[');
            for (index, value) in values.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                write_value(value, output);
            }
            output.push(']');
        }
        Value::Number(number) => write_number(number.as_f64().expect("finite JSON number"), output),
        _ => output.push_str(&value.to_string()),
    }
}

// zmij supplies the shortest correctly rounded binary64 significand. Apply the
// ECMAScript decimal-point and exponent conventions required by RFC 8785.
fn write_number(value: f64, output: &mut String) {
    if value == 0.0 {
        output.push('0');
        return;
    }
    if value.is_sign_negative() {
        output.push('-');
    }
    let mut buffer = zmij::Buffer::new();
    let decimal = buffer.format_finite(value.abs());
    let (mantissa, exponent) = decimal.split_once('e').unwrap_or((decimal, "0"));
    let exponent: i32 = exponent.parse().expect("formatter exponent");
    let point = mantissa.find('.').unwrap_or(mantissa.len()) as i32 + exponent;
    let digits = mantissa.replace('.', "");
    let significant = digits.trim_start_matches('0');
    let point = point - (digits.len() - significant.len()) as i32;
    let significant = significant.trim_end_matches('0');
    match point {
        1..=21 => {
            let point = point as usize;
            if point >= significant.len() {
                output.push_str(significant);
                output.extend(std::iter::repeat_n('0', point - significant.len()));
            } else {
                output.push_str(&significant[..point]);
                output.push('.');
                output.push_str(&significant[point..]);
            }
        }
        -5..=0 => {
            output.push_str("0.");
            output.extend(std::iter::repeat_n('0', (-point) as usize));
            output.push_str(significant);
        }
        _ => {
            output.push_str(&significant[..1]);
            if significant.len() > 1 {
                output.push('.');
                output.push_str(&significant[1..]);
            }
            write!(output, "e{:+}", point - 1).expect("string write");
        }
    }
}
