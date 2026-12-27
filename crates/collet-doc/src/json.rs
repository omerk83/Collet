//! The canonical JSON writer.
//!
//! One fixed layout, so that the same data always gives the same bytes and diffs stay small:
//!
//! - UTF-8, LF line endings, two-space indent, a newline at the end of the file.
//! - An object is written one key per line, in the order the value holds its keys.
//! - An array of numbers is written on one line: `[40, 0, 5]`.
//! - Any other array is written one element per line, each element on a single line. A sketch's
//!   entities or a part's feature ids therefore change one line per changed element.
//! - Numbers use the shortest text that reads back to the same value.

use serde_json::Value;

/// Writes `value` in the canonical layout.
pub fn to_canonical(value: &Value) -> String {
    let mut out = String::new();
    expanded(value, 0, &mut out);
    out.push('\n');
    out
}

/// A number as typed code should put it into JSON: whole values without a fraction (`40`, not
/// `40.0`), everything else as the shortest text that reads back exactly. Using this
/// everywhere keeps a value written by the program identical to the same value written by
/// hand or by an agent.
pub fn number(value: f64) -> Value {
    const EXACT: f64 = 9_007_199_254_740_992.0; // 2^53: every whole f64 below is exact
    let whole =
        value.fract() == 0.0 && value.abs() < EXACT && !(value == 0.0 && value.is_sign_negative());
    if whole {
        // In range by the check above.
        Value::from(value as i64)
    } else {
        Value::from(value)
    }
}

/// [`number`] for each coordinate.
pub fn numbers(values: &[f64]) -> Value {
    Value::Array(values.iter().copied().map(number).collect())
}

fn scalar(value: &Value, out: &mut String) {
    // Serialising a string, number, boolean or null cannot fail.
    out.push_str(&serde_json::to_string(value).unwrap_or_default());
}

fn indent(level: usize, out: &mut String) {
    for _ in 0..level {
        out.push_str("  ");
    }
}

fn expanded(value: &Value, level: usize, out: &mut String) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            out.push_str("{\n");
            let last = map.len() - 1;
            for (i, (key, v)) in map.iter().enumerate() {
                indent(level + 1, out);
                scalar(&Value::String(key.clone()), out);
                out.push_str(": ");
                expanded(v, level + 1, out);
                out.push_str(if i == last { "\n" } else { ",\n" });
            }
            indent(level, out);
            out.push('}');
        }
        Value::Array(items) if !items.is_empty() && !items.iter().all(Value::is_number) => {
            out.push_str("[\n");
            let last = items.len() - 1;
            for (i, v) in items.iter().enumerate() {
                indent(level + 1, out);
                compact(v, out);
                out.push_str(if i == last { "\n" } else { ",\n" });
            }
            indent(level, out);
            out.push(']');
        }
        other => compact(other, out),
    }
}

fn compact(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            out.push('{');
            for (i, (key, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                scalar(&Value::String(key.clone()), out);
                out.push_str(": ");
                compact(v, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                compact(v, out);
            }
            out.push(']');
        }
        other => scalar(other, out),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn layout() {
        let v = json!({
            "format": 1,
            "name": "Corner \"fillets\"",
            "definition": {
                "radius": "corner_r",
                "at": [40, 0.5, -5],
                "edges": [
                    {"edge": {"between": ["a", "b"]}, "hint": [40, 0, 5]},
                    {"query": {"created_by": "f_x"}}
                ],
                "empty_list": [],
                "empty_object": {},
                "flag": true,
                "nothing": null
            },
            "features": ["f_a", "f_b"]
        });
        let expected = r#"{
  "format": 1,
  "name": "Corner \"fillets\"",
  "definition": {
    "radius": "corner_r",
    "at": [40, 0.5, -5],
    "edges": [
      {"edge": {"between": ["a", "b"]}, "hint": [40, 0, 5]},
      {"query": {"created_by": "f_x"}}
    ],
    "empty_list": [],
    "empty_object": {},
    "flag": true,
    "nothing": null
  },
  "features": [
    "f_a",
    "f_b"
  ]
}
"#;
        assert_eq!(to_canonical(&v), expected);
        let back: Value = serde_json::from_str(expected).expect("canonical text is JSON");
        assert_eq!(back, v);
    }

    #[test]
    fn whole_numbers_are_written_without_a_fraction() {
        assert_eq!(
            to_canonical(&numbers(&[40.0, -5.0, 0.0, 0.5, 1e300])),
            "[40, -5, 0, 0.5, 1e+300]\n"
        );
        for value in [
            40.0,
            -5.0,
            0.0,
            -0.0,
            0.5,
            1e300,
            9_007_199_254_740_993.0,
            f64::MIN_POSITIVE,
        ] {
            let back = number(value).as_f64().expect("a number");
            assert_eq!(back.to_bits(), value.to_bits(), "{value}");
        }
    }

    #[test]
    fn numbers_use_the_shortest_round_trip_text() {
        let v = json!([0.1, 1.0, 1e-7, 123456789012345680000.0, 40, -0.0]);
        assert_eq!(
            to_canonical(&v),
            "[0.1, 1.0, 1e-7, 1.2345678901234568e+20, 40, -0.0]\n"
        );
    }
}
