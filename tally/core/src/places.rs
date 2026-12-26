//! Places by name, for a to-do's location: asked of Photon, a free search
//! of OpenStreetMap, as the older app does. Only what is typed in the
//! location is sent.

use serde_json::Value;

use crate::sync::{Call, Trouble, Wire, escaped};

/// Fewer letters than this say too little to ask.
pub const LEAST: usize = 3;

pub async fn find(wire: &impl Wire, words: &str) -> Result<Vec<String>, Trouble> {
    let words = words.trim();
    if words.chars().count() < LEAST {
        return Ok(Vec::new());
    }
    let url = format!("https://photon.komoot.io/api?q={}&limit=5", escaped(words));
    let answer = wire.send(Call { url, token: None, body: None }).await.map_err(Trouble::Offline)?;
    Ok(read(&answer.body))
}

fn read(answer: &Value) -> Vec<String> {
    let mut found = Vec::new();
    for place in answer["features"].as_array().into_iter().flatten() {
        let part = |name: &str| place["properties"][name].as_str().map(str::trim).filter(|part| !part.is_empty());
        let street = part("street").map(|street| part("housenumber").map_or(street.to_string(), |number| format!("{street} {number}")));
        let town = part("city").or(part("town")).or(part("village"));
        let mut parts: Vec<String> = Vec::new();
        for part in [part("name").map(str::to_string), street, town.map(str::to_string), part("state").map(str::to_string), part("country").map(str::to_string)].into_iter().flatten() {
            if !parts.contains(&part) {
                parts.push(part);
            }
        }
        let label = parts.join(", ");
        if !label.is_empty() && !found.contains(&label) {
            found.push(label);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_reads_in_one_line() {
        let answer = serde_json::json!({"features": [
            {"properties": {"name": "Berlin", "city": "Berlin", "state": "Berlin", "country": "Germany"}},
            {"properties": {"street": "Main Street", "housenumber": "4", "town": "Sample", "country": "Ireland"}},
            {"properties": {}},
            {"properties": {"name": "Berlin", "country": "Germany"}},
        ]});
        assert_eq!(read(&answer), ["Berlin, Germany", "Main Street 4, Sample, Ireland"]);
        assert!(read(&Value::Null).is_empty());
    }
}
