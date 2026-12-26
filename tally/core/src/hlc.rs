//! Hybrid logical clocks: a time that orders every change the same way on
//! every device, whatever their clocks say. Written `wall.counter.node`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Ordered by wall time, then counter, then node (the fields' order).
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hlc {
    pub wall: i64,
    pub counter: i64,
    pub node: String,
}

impl std::fmt::Display for Hlc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.wall, self.counter, self.node)
    }
}

impl Hlc {
    /// Text that is no clock reads as the oldest one.
    pub fn parse(text: &str) -> Self {
        let mut parts = text.splitn(3, '.');
        let (Some(wall), Some(counter), Some(node)) = (parts.next(), parts.next(), parts.next()) else {
            return Hlc::default();
        };
        Hlc { wall: wall.parse().unwrap_or(0), counter: counter.parse().unwrap_or(0), node: node.to_string() }
    }
}

impl Serialize for Hlc {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Hlc {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Hlc::parse(&String::deserialize(d)?))
    }
}

/// How far another device's time may push this clock ahead of real time, so
/// one device set to next year does not take everyone with it. The server
/// and the other engines use the same.
const MAX_DRIFT_MS: i64 = 5 * 60 * 1000;

/// Hands out this device's times, and moves on when it sees later ones.
pub struct Clock {
    pub last: Hlc,
    pub node: String,
    pub now: fn() -> i64,
}

impl Clock {
    pub fn local(&mut self) -> Hlc {
        let wall = (self.now)();
        self.last = if wall > self.last.wall {
            Hlc { wall, counter: 0, node: self.node.clone() }
        } else {
            Hlc { wall: self.last.wall, counter: self.last.counter + 1, node: self.node.clone() }
        };
        self.last.clone()
    }

    pub fn witness(&mut self, seen: &Hlc) {
        let now = (self.now)();
        let theirs = seen.wall.min(now + MAX_DRIFT_MS);
        let wall = self.last.wall.max(theirs).max(now);
        let counter = match (wall == self.last.wall, wall == theirs) {
            (true, true) => self.last.counter.max(seen.counter) + 1,
            (true, false) => self.last.counter + 1,
            (false, true) => seen.counter + 1,
            (false, false) => 0,
        };
        self.last = Hlc { wall, counter, node: self.node.clone() };
    }
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_far_in_the_future_is_capped() {
        let mut clock = Clock { last: Hlc::default(), node: "me".into(), now: || 1_000 };
        clock.witness(&Hlc { wall: i64::MAX / 2, counter: 7, node: "them".into() });
        assert_eq!(clock.last.wall, 1_000 + MAX_DRIFT_MS);
        assert!(clock.local() > clock.last.clone().min(Hlc::default()));
    }

    #[test]
    fn times_only_go_up() {
        let mut clock = Clock { last: Hlc::default(), node: "me".into(), now: || 5 };
        let (a, b) = (clock.local(), clock.local());
        assert!(b > a);
        assert_eq!(Hlc::parse(&b.to_string()), b);
        // The counter is a number, not text: 10 comes after 9.
        assert!(Hlc::parse("5.10.a") > Hlc::parse("5.9.a"));
    }
}
