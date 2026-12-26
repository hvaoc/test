//! Calendar days as `YYYY-MM-DD` text: a deadline on the 5th is the 5th
//! wherever you are. Only what "now" means depends on the time zone.

use chrono::{Datelike, Duration, NaiveDate, Timelike};

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// The moment the lists are worked out for: today, and the minutes since
/// midnight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Now {
    pub today: String,
    pub minutes: u32,
}

impl Now {
    /// This device's own time.
    pub fn local() -> Self {
        let now = chrono::Local::now();
        Now { today: key(now.date_naive()), minutes: now.hour() * 60 + now.minute() }
    }

    pub fn is_today(&self, day: &str) -> bool {
        day == self.today
    }
    pub fn is_past(&self, day: &str) -> bool {
        !day.is_empty() && day < self.today.as_str()
    }
    pub fn is_future(&self, day: &str) -> bool {
        day > self.today.as_str()
    }
}

pub fn key(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

pub fn date(key: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(key, "%Y-%m-%d").ok()
}

/// `n` days after `day` (before, when negative).
pub fn add_days(day: &str, n: i64) -> String {
    match date(day) {
        Some(d) => key(d + Duration::days(n)),
        None => day.to_string(),
    }
}

fn month(d: NaiveDate) -> &'static str {
    MONTHS[d.month0() as usize]
}

fn weekday(d: NaiveDate) -> &'static str {
    WEEKDAYS[d.weekday().num_days_from_sunday() as usize]
}

/// "Today", "Tomorrow", "Mon", "Apr 12", "Apr 12, 2027".
pub fn relative(day: &str, now: &Now) -> String {
    let (Some(d), Some(today)) = (date(day), date(&now.today)) else {
        return String::new();
    };
    match (d - today).num_days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        2..=6 => weekday(d)[..3].into(),
        _ if d.year() == today.year() => format!("{} {}", &month(d)[..3], d.day()),
        _ => format!("{} {}, {}", &month(d)[..3], d.day(), d.year()),
    }
}

/// "Thursday, July 2".
pub fn long(day: &str) -> String {
    date(day).map_or_else(String::new, |d| format!("{}, {} {}", weekday(d), month(d), d.day()))
}

/// "December 2026", for a time in milliseconds, where this device is.
pub fn month_of(ms: f64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64).map_or_else(String::new, |time| {
        let day = time.with_timezone(&chrono::Local).date_naive();
        format!("{} {}", month(day), day.year())
    })
}

/// "9:05 AM".
pub fn clock(minutes: u32) -> String {
    let (hour, minute) = (minutes / 60, minutes % 60);
    let shown = if hour % 12 == 0 { 12 } else { hour % 12 };
    format!("{shown}:{minute:02} {}", if hour < 12 { "AM" } else { "PM" })
}

/// The minutes after midnight of a time as people write one: "9", "9:30",
/// "9.30 pm", "2130".
pub fn read_clock(text: &str) -> Option<u32> {
    let text = text.trim().to_lowercase().replace(". ", "").replace('.', ":");
    let (digits, half) = match text.find(|c: char| c.is_alphabetic()) {
        Some(at) => (text[..at].trim(), Some(text[at..].replace([':', ' '], ""))),
        None => (text.as_str(), None),
    };
    let (hour, minute) = match digits.split_once(':') {
        Some((hour, minute)) if minute.len() == 2 => (hour, minute),
        Some(_) => return None,
        None if digits.len() > 2 && digits.is_ascii() => digits.split_at(digits.len() - 2),
        None => (digits, "0"),
    };
    let (hour, minute): (u32, u32) = (hour.parse().ok()?, minute.parse().ok()?);
    let hour = match half.as_deref() {
        None => hour,
        Some("am" | "a") if (1..=12).contains(&hour) => hour % 12,
        Some("pm" | "p") if (1..=12).contains(&hour) => hour % 12 + 12,
        Some(_) => return None,
    };
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

/// "45 min", "1 h", "1 h 30 min".
pub fn length(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_read_as_people_write_it() {
        for (text, minutes) in [("9", 540), ("9:30", 570), (" 9.30 PM", 1290), ("12am", 0), ("12 pm", 720), ("2130", 1290), ("930", 570), ("9 p.m.", 1260), ("9:05 AM", 545)] {
            assert_eq!(read_clock(text), Some(minutes), "{text}");
        }
        for text in ["", "noon", "25", "9:7", "9:75", "13 pm", "9 o'clock", "é90"] {
            assert_eq!(read_clock(text), None, "{text}");
        }
        assert_eq!((length(45), length(60), length(90)), ("45 min".into(), "1 h".into(), "1 h 30 min".into()));
    }

    #[test]
    fn names_days_from_today() {
        let now = Now { today: "2026-12-26".into(), minutes: 0 };
        for (day, name) in [("2026-12-26", "Today"), ("2026-12-27", "Tomorrow"), ("2026-12-25", "Yesterday"), ("2026-12-29", "Tue"), ("2026-07-02", "Jul 2"), ("2027-01-02", "Jan 2, 2027")] {
            assert_eq!(relative(day, &now), name);
        }
        assert_eq!(long("2026-07-02"), "Thursday, July 2");
        assert_eq!(add_days("2026-12-31", 1), "2027-01-01");
        assert_eq!((clock(0), clock(545), clock(750)), ("12:00 AM".into(), "9:05 AM".into(), "12:30 PM".into()));
    }
}
