//! The one spelling of a JSON value. A field's value is compared and sent as
//! text, so every platform must write it alike: this is what Go's
//! `encoding/json` writes with HTML escaping off (keys sorted, no spaces,
//! whole numbers without a point).

use serde_json::Value;

pub fn canon(value: &Value) -> String {
    let mut out = String::new();
    write(value, &mut out);
    out
}

fn write(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => match (n.as_i64(), n.as_u64(), n.as_f64()) {
            (Some(i), _, _) => out.push_str(&i.to_string()),
            (_, Some(u), _) => out.push_str(&u.to_string()),
            (_, _, Some(f)) => number(f, out),
            _ => out.push_str("null"),
        },
        Value::String(s) => string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            // Sorted here: serde_json's map keeps insertion order when any
            // crate in the build asks it to.
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                string(key, out);
                out.push(':');
                write(&map[key], out);
            }
            out.push('}');
        }
    }
}

fn number(f: f64, out: &mut String) {
    let size = f.abs();
    if size != 0.0 && !(1e-6..1e21).contains(&size) {
        let text = format!("{f:e}");
        // Go signs a positive exponent.
        out.push_str(&if size >= 1e21 { text.replacen('e', "e+", 1) } else { text });
    } else {
        out.push_str(&format!("{f}"));
    }
}

fn string(s: &str, out: &mut String) {
    let quoted = serde_json::to_string(s).expect("a string is always JSON");
    out.push_str(&quoted.replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Each expected text is what Go's encoder writes for the value.
    #[test]
    fn spells_values_as_go_does() {
        for (value, expected) in [
            (json!(1.0), "1"),
            (json!(1719900000000.0), "1719900000000"),
            (json!(0.5), "0.5"),
            (json!(-3), "-3"),
            (json!(1e21), "1e+21"),
            (json!(1e-7), "1e-7"),
            (json!({"b": 1, "a": [true, null]}), r#"{"a":[true,null],"b":1}"#),
            (json!("a<b>&\n\"é"), r#""a<b>&\n\"é""#),
            (json!("\u{2028}\u{1}"), r#""\u2028\u0001""#),
        ] {
            assert_eq!(canon(&value), expected);
        }
    }
}
