//! Drag to reorder. Only what moved gets a new `order`, between its
//! neighbours', so two people reordering one list at once do not undo each
//! other.

/// `items` in the order wanted, each with the `order` it has. What must
/// change for them to rise, and its new value.
pub fn relabel<'a>(items: &[(&'a str, Option<f64>)]) -> Vec<(&'a str, f64)> {
    let mut changes = Vec::new();
    let mut last = f64::NEG_INFINITY;
    for (i, (id, order)) in items.iter().enumerate() {
        if let Some(order) = order.filter(|o| o.is_finite() && *o > last) {
            last = order;
            continue;
        }
        let next = items[i + 1..].iter().filter_map(|(_, o)| *o).find(|o| o.is_finite() && *o > last);
        let mut key = match (last == f64::NEG_INFINITY, next) {
            (true, None) => 0.0,
            (true, Some(next)) => next - 1.0,
            (false, None) => last + 1.0,
            (false, Some(next)) => (last + next) / 2.0,
        };
        // Two neighbours too close to split.
        if key <= last {
            key = last + 1.0;
        }
        changes.push((*id, key));
        last = key;
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_moved_changes() {
        let c_first = [("c", Some(3.0)), ("a", Some(1.0)), ("b", Some(2.0))];
        assert_eq!(relabel(&c_first), vec![("a", 4.0), ("b", 5.0)]);
        let b_last = [("a", Some(1.0)), ("c", Some(3.0)), ("b", Some(2.0))];
        assert_eq!(relabel(&b_last), vec![("b", 4.0)]);
        let new_between = [("a", Some(1.0)), ("n", None), ("b", Some(2.0))];
        assert_eq!(relabel(&new_between), vec![("n", 1.5)]);
        assert!(relabel(&[("a", Some(1.0)), ("b", Some(2.0))]).is_empty());
    }
}
