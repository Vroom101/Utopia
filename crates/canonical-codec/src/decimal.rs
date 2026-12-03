use std::cmp::Ordering;

use crate::{Result, error};

pub(crate) fn decimal_digits(text: &str) -> Result<(bool, &str)> {
    let (negative, digits) = text.strip_prefix('-').map_or((false, text), |digits| (true, digits));
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.starts_with('0') && (digits.len() > 1 || negative))
    {
        return Err(error("INTEGER_SYNTAX", "expected a canonical decimal integer string"));
    }
    Ok((negative, digits))
}

pub fn parse_unsigned<T: std::str::FromStr>(text: &str) -> Result<T> {
    let (negative, _) = decimal_digits(text)?;
    if negative {
        return Err(error("INTEGER_RANGE", "unsigned integer cannot be negative"));
    }
    text.parse().map_err(|_| error("INTEGER_RANGE", "integer is outside its ABI width"))
}

/// Check canonical signed decimal syntax and inclusive bounds at any width.
pub fn parse_decimal_integer<'a>(input: &'a str, min: &str, max: &str) -> Result<&'a str> {
    let value = decimal_digits(input)?;
    let minimum = decimal_digits(min)?;
    let maximum = decimal_digits(max)?;
    if compare(value, minimum).is_lt() || compare(value, maximum).is_gt() {
        return Err(error("INTEGER_RANGE", "integer is outside the inclusive bounds"));
    }
    Ok(input)
}

fn compare(left: (bool, &str), right: (bool, &str)) -> Ordering {
    let (left_negative, left) = left;
    let (right_negative, right) = right;
    let magnitude = || left.len().cmp(&right.len()).then_with(|| left.cmp(right));
    match (left_negative, right_negative) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (true, true) => magnitude().reverse(),
        (false, false) => magnitude(),
    }
}
