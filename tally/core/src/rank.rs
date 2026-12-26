//! Order as text: a key between any two others, forever, without
//! renumbering the rest. Appending uses a fixed-width counter so the keys
//! stay short.

const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
/// 62^11 is more than `u64::MAX`.
const WIDTH: usize = 11;

/// The `n`th appended key; a larger `n` sorts later.
pub fn pad62(mut n: u64) -> String {
    let mut key = [b'0'; WIDTH];
    for slot in key.iter_mut().rev() {
        *slot = DIGITS[(n % 62) as usize];
        n /= 62;
    }
    key.iter().map(|b| *b as char).collect()
}

/// A key after `a` and before `b` (`a < b`; empty is the start or the end).
pub fn between(a: &str, b: &str) -> String {
    let digit = |s: &str, i: usize| s.as_bytes().get(i).map(|c| DIGITS.iter().position(|d| d == c).unwrap_or(0));
    let (mut key, mut b) = (String::new(), b);
    for i in 0.. {
        let low = digit(a, i).unwrap_or(0);
        let high = digit(b, i).unwrap_or(DIGITS.len());
        if low == high {
            key.push(DIGITS[low] as char);
            continue;
        }
        let middle = (low + high) / 2;
        if middle > low {
            key.push(DIGITS[middle] as char);
            return key;
        }
        // Neighbours: keep a's digit and look above it, with no ceiling now.
        key.push(DIGITS[low] as char);
        b = "";
    }
    unreachable!("the loop only ends by returning")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appended_keys_stay_short_and_rise() {
        let mut last = String::new();
        for i in 1..=1_000_000 {
            let key = pad62(i);
            assert_eq!(key.len(), WIDTH);
            assert!(key > last);
            last = key;
        }
    }

    #[test]
    fn a_key_fits_between_any_two() {
        for (a, b) in [("", ""), ("V", "W"), ("V", ""), ("", "V"), ("AA", "AB")] {
            let key = between(a, b);
            assert!(key.as_str() > a || a.is_empty(), "{key} after {a}");
            assert!(key.as_str() < b || b.is_empty(), "{key} before {b}");
        }
        let (low, mut high) = ("a".to_string(), "b".to_string());
        for _ in 0..2000 {
            let key = between(&low, &high);
            assert!(low < key && key < high);
            high = key;
        }
    }
}
