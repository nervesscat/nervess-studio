//! Reading tool arguments with errors an agent can act on ("missing `bpm` (number)").

use serde::de::DeserializeOwned;
use serde_json::Value;

fn missing(key: &str, what: &str) -> String {
    format!("missing argument `{key}` ({what})")
}

fn wrong(key: &str, what: &str, got: &Value) -> String {
    format!("argument `{key}` must be {what}, got {got}")
}

/// Present and not null.
pub fn has(args: &Value, key: &str) -> bool {
    args.get(key).is_some_and(|v| !v.is_null())
}

pub fn opt_f64(args: &Value, key: &str) -> Result<Option<f64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|x| x.is_finite())
            .map(Some)
            .ok_or_else(|| wrong(key, "a number", v)),
    }
}

pub fn f64(args: &Value, key: &str) -> Result<f64, String> {
    opt_f64(args, key)?.ok_or_else(|| missing(key, "number"))
}

pub fn f64_or(args: &Value, key: &str, default: f64) -> Result<f64, String> {
    Ok(opt_f64(args, key)?.unwrap_or(default))
}

pub fn opt_u64(args: &Value, key: &str) -> Result<Option<u64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .or_else(|| {
                v.as_f64()
                    .filter(|x| *x >= 0.0 && x.fract() == 0.0)
                    .map(|x| x as u64)
            })
            .map(Some)
            .ok_or_else(|| wrong(key, "a non-negative integer", v)),
    }
}

pub fn u64(args: &Value, key: &str) -> Result<u64, String> {
    opt_u64(args, key)?.ok_or_else(|| missing(key, "integer"))
}

/// The largest integer a JSON number (an f64) holds exactly: 2^53.
const MAX_EXACT: f64 = 9_007_199_254_740_992.0;

pub fn opt_i64(args: &Value, key: &str) -> Result<Option<i64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            // A whole float, but only one that is exactly an integer: `as` would quietly turn
            // 1e300 into i64::MAX, and arithmetic on that overflows.
            .or_else(|| {
                v.as_f64()
                    .filter(|x| x.fract() == 0.0 && x.abs() <= MAX_EXACT)
                    .map(|x| x as i64)
            })
            .map(Some)
            .ok_or_else(|| wrong(key, "an integer", v)),
    }
}

pub fn opt_str<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(v) => Err(wrong(key, "a string", v)),
    }
}

pub fn str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    opt_str(args, key)?.ok_or_else(|| missing(key, "string"))
}

pub fn opt_bool(args: &Value, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(v) => Err(wrong(key, "true or false", v)),
    }
}

pub fn bool_or(args: &Value, key: &str, default: bool) -> Result<bool, String> {
    Ok(opt_bool(args, key)?.unwrap_or(default))
}

/// Any value, deserialised into `T` (arrays of objects, enums...).
pub fn opt<T: DeserializeOwned>(args: &Value, key: &str) -> Result<Option<T>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone())
            .map(Some)
            .map_err(|e| format!("argument `{key}`: {e}")),
    }
}

pub fn req<T: DeserializeOwned>(args: &Value, key: &str, what: &str) -> Result<T, String> {
    opt(args, key)?.ok_or_else(|| missing(key, what))
}

/// A number that must lie in `lo..=hi`.
pub fn in_range(key: &str, v: f64, lo: f64, hi: f64) -> Result<f64, String> {
    if (lo..=hi).contains(&v) {
        Ok(v)
    } else {
        Err(format!("`{key}` = {v} is outside {lo}..{hi}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn integers_too_big_to_be_exact_are_refused_not_saturated() {
        let a = json!({ "big": -1e300, "ok": 4.0, "max": 9_007_199_254_740_992.0 });
        assert!(opt_i64(&a, "big").is_err());
        assert_eq!(opt_i64(&a, "ok").unwrap(), Some(4));
        assert_eq!(opt_i64(&a, "max").unwrap(), Some(1 << 53));
    }

    #[test]
    fn errors_name_the_argument() {
        let a = json!({ "bpm": "fast", "n": 3.0 });
        assert!(f64(&a, "bpm")
            .unwrap_err()
            .contains("`bpm` must be a number"));
        assert!(f64(&a, "x").unwrap_err().contains("missing argument `x`"));
        assert_eq!(u64(&a, "n").unwrap(), 3);
        assert!(in_range("pan", 2.0, -1.0, 1.0).is_err());
    }
}
