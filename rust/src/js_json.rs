//! Serialize JSON values exactly like JavaScript's `JSON.stringify`.
//!
//! Content names such as `menu-item-<hash>` hash the JSON text of an item, and
//! every client must derive the same name for the same item. `serde_json`
//! writes the same text for strings, `true`, `false`, `null` and integers up to
//! 2^53, but differs from `JSON.stringify` in two ways that change the hash:
//!
//! - JavaScript lists the keys that are array indices (`"1"`, `"10"`, but not
//!   `"01"` or `"4294967295"`) first, in ascending order, and the other keys
//!   after them in insertion order;
//! - JavaScript writes numbers with `Number.prototype.toString`, where
//!   `serde_json` writes `1.0`, `1e21`, `1e20` and `-0.0`, JavaScript writes
//!   `1`, `1e+21`, `100000000000000000000` and `0`, and integers above 2^53 are
//!   the nearest double (`2^60` is `1152921504606847000`).
//!
//! A Rust `String` cannot hold lone surrogates, and a `serde_json::Value`
//! cannot hold NaN, the infinities or a cycle, so the remaining differences of
//! `JSON.stringify` never occur here.

use std::fmt::Write as _;

use serde_json::{Map, Number, Value};

/// JavaScript orders the keys that are array indices (0 ..= 2^32 - 2) first.
const ARRAY_INDEX_LIMIT: u64 = u32::MAX as u64;
/// Integers above this are doubles in JavaScript.
const MAX_SAFE_INTEGER: u64 = 1 << 53;

/// Return the text `JSON.stringify(value)` produces for the same data.
pub fn stringify(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) => write_number(number, out),
        Value::String(text) => write_string(text, out),
        Value::Array(items) => {
            out.push('[');
            for (position, item) in items.iter().enumerate() {
                if position > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => write_object(map, out),
    }
}

fn write_object(map: &Map<String, Value>, out: &mut String) {
    let (mut indices, others): (Vec<_>, Vec<_>) =
        map.iter().partition(|(key, _)| array_index(key).is_some());
    indices.sort_by_key(|(key, _)| array_index(key));
    out.push('{');
    for (position, (key, item)) in indices.into_iter().chain(others).enumerate() {
        if position > 0 {
            out.push(',');
        }
        write_string(key, out);
        out.push(':');
        write_value(item, out);
    }
    out.push('}');
}

/// The index a key stands for when JavaScript treats it as an array index:
/// canonical decimal digits (no leading zero) below 2^32 - 1.
fn array_index(key: &str) -> Option<u64> {
    if key.is_empty() || !key.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if key.len() > 1 && key.starts_with('0') {
        return None;
    }
    key.parse::<u64>()
        .ok()
        .filter(|index| *index < ARRAY_INDEX_LIMIT)
}

fn write_number(number: &Number, out: &mut String) {
    if let Some(integer) = number.as_u64().filter(|n| *n <= MAX_SAFE_INTEGER) {
        let _ = write!(out, "{integer}");
    } else if let Some(integer) = number
        .as_i64()
        .filter(|n| n.unsigned_abs() <= MAX_SAFE_INTEGER)
    {
        let _ = write!(out, "{integer}");
    } else {
        // Larger integers are doubles in JavaScript; as_f64 rounds them the same way
        write_double(number.as_f64().unwrap_or(f64::NAN), out);
    }
}

/// Write a double like ECMAScript `Number::toString` (radix 10).
fn write_double(value: f64, out: &mut String) {
    if !value.is_finite() {
        out.push_str("null");
        return;
    }
    if value == 0.0 {
        // Both 0 and -0
        out.push('0');
        return;
    }
    if value < 0.0 {
        out.push('-');
    }
    // `{:e}` writes the shortest digits that read back as the same double, as
    // JavaScript does: d[.ddd]e<exponent>
    let text = format!("{:e}", value.abs());
    let (mantissa, exponent) = text
        .split_once('e')
        .expect("LowerExp always writes an exponent");
    let exponent: i32 = exponent
        .parse()
        .expect("LowerExp writes a decimal exponent");
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let k = i32::try_from(digits.len()).expect("a double has at most 17 digits");
    // value == 0.<digits> * 10^n
    let n = exponent + 1;
    let zeros = |count: i32| "0".repeat(usize::try_from(count).unwrap_or(0));
    if k <= n && n <= 21 {
        out.push_str(digits);
        out.push_str(&zeros(n - k));
    } else if 0 < n && n <= 21 {
        let (whole, fraction) = digits.split_at(usize::try_from(n).unwrap_or(0));
        let _ = write!(out, "{whole}.{fraction}");
    } else if -6 < n && n <= 0 {
        let _ = write!(out, "0.{}{digits}", zeros(-n));
    } else {
        let (first, rest) = digits.split_at(1);
        out.push_str(first);
        if !rest.is_empty() {
            let _ = write!(out, ".{rest}");
        }
        let power = n - 1;
        let sign = if power >= 0 { '+' } else { '-' };
        let _ = write!(out, "e{sign}{}", power.abs());
    }
}

/// Write a string the way `JSON.stringify` does: only `"`, `\` and the
/// control characters below U+0020 are escaped; everything else, U+007F and
/// non-ASCII included, is written as it is.
fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if control < ' ' => {
                let _ = write!(out, "\\u{:04x}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::stringify;
    use crate::services::link_db_service::content_name;

    /// The expected texts and names were produced by `JSON.stringify` and
    /// `contentName` in js/src/services/link-db-service.js; the JavaScript and
    /// Python tests check the same vectors.
    #[test]
    fn serializes_and_names_content_like_the_javascript_client() {
        let vectors = [
            (
                json!({"label": "Home", "to": "/"}),
                r#"{"label":"Home","to":"/"}"#,
                "menu-item-d6f506b022f3",
            ),
            (
                json!({"label": "x", "1": "y"}),
                r#"{"1":"y","label":"x"}"#,
                "menu-item-aa1e96a3e9e6",
            ),
            (
                json!({"label": "x", "order": 1.0}),
                r#"{"label":"x","order":1}"#,
                "menu-item-c5fc2d52db8f",
            ),
            (
                json!({"10": 1, "2": 2, "02": 3, "a": 4, "4294967295": 5, "4294967294": 6}),
                r#"{"2":2,"10":1,"4294967294":6,"02":3,"a":4,"4294967295":5}"#,
                "menu-item-6581b089ae24",
            ),
            (
                json!({
                    "n": 1e-7, "m": 1e21, "k": 123.456, "z": -0.0,
                    "big": 1_u64 << 60, "small": 5e-324, "half": 0.5, "e20": 1e20
                }),
                concat!(
                    r#"{"n":1e-7,"m":1e+21,"k":123.456,"z":0,"big":1152921504606847000,"#,
                    r#""small":5e-324,"half":0.5,"e20":100000000000000000000}"#
                ),
                "menu-item-2dce9cd1de18",
            ),
            (
                json!({"s": "it's \"q\" \n\t\u{1}\u{7f} Главное 😀 \\"}),
                "{\"s\":\"it's \\\"q\\\" \\n\\t\\u0001\u{7f} Главное 😀 \\\\\"}",
                "menu-item-78b59864a873",
            ),
            (
                json!({"label": "Group", "items": [], "nested": {"b": [1, 2.5, null, true, false], "a": {}}}),
                r#"{"label":"Group","items":[],"nested":{"b":[1,2.5,null,true,false],"a":{}}}"#,
                "menu-item-c322a5b906cc",
            ),
        ];
        for (value, text, name) in vectors {
            assert_eq!(stringify(&value), text);
            assert_eq!(content_name("menu-item", &value), name, "{text}");
        }
    }

    #[test]
    fn writes_numbers_like_javascript() {
        let numbers = json!([
            1.0,
            -0.0,
            1e-7,
            1e-6,
            0.000_001_234,
            1.5e300,
            -2.5,
            1e21,
            1_u64 << 53,
            (1_u64 << 53) + 1,
            u64::MAX,
            i64::MIN,
            -(1_i64 << 53),
            123_456_789_012_345_680_000.0,
        ]);
        assert_eq!(
            stringify(&numbers),
            concat!(
                "[1,0,1e-7,0.000001,0.000001234,1.5e+300,-2.5,1e+21,",
                "9007199254740992,9007199254740992,18446744073709552000,",
                "-9223372036854776000,-9007199254740992,123456789012345680000]"
            )
        );
    }

    #[test]
    fn writes_control_characters_with_lowercase_hex_and_keeps_the_rest() {
        assert_eq!(
            stringify(&json!("\u{0}\u{8}\u{c}\u{1f} \u{7f}\u{a0}\u{2028}")),
            "\"\\u0000\\b\\f\\u001f \u{7f}\u{a0}\u{2028}\""
        );
    }

    #[test]
    fn keeps_insertion_order_for_other_keys_and_nests_the_index_order() {
        let value: serde_json::Value =
            serde_json::from_str(r#"{"b":{"1":1,"0":0,"x":2},"a":[{"9":9,"8":8}],"0":"zero"}"#)
                .unwrap();
        assert_eq!(
            stringify(&value),
            r#"{"0":"zero","b":{"0":0,"1":1,"x":2},"a":[{"8":8,"9":9}]}"#
        );
    }
}
