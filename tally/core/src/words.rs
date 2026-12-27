//! What a line someone types says besides its words: the day and time it is
//! for, its deadline, its project and its tags. "Book the photographer fri
//! 3pm #launch" is a to-do for Friday at three in the launch project.

use std::ops::Range;

use chrono::{Datelike, NaiveDate, Weekday};

use crate::dates::{self, Now};
use crate::model::{State, Status, when};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    When,
    Time,
    Deadline,
    Project,
    Tag,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    /// The line without what was understood.
    pub title: String,
    pub when: Option<String>,
    pub start_minutes: Option<u32>,
    pub deadline: Option<String>,
    pub project: Option<String>,
    pub tags: Vec<String>,
    /// Where in the line each of those was.
    pub spans: Vec<(Range<usize>, Kind)>,
}

/// Read `line`. `keep` are the kinds the person said are only words.
pub fn read(line: &str, state: &State, now: &Now, keep: &[Kind]) -> Said {
    let words: Vec<(Range<usize>, String)> = split(line);
    let word = |at: usize| words.get(at).map_or("", |(_, word)| word.as_str());
    let mut said = Said::default();
    let mut at = 0;
    while at < words.len() {
        let span = |n: usize| words[at].0.start..words[at + n - 1].0.end;
        if let Some(name) = words[at].1.strip_prefix('#').filter(|name| !name.is_empty()) {
            let project = state.projects.iter().filter(|p| p.status == Status::Open).filter(|p| plain(&p.name).starts_with(&plain(name))).min_by_key(|p| p.name.len());
            if let Some(project) = project.filter(|_| said.project.is_none() && !keep.contains(&Kind::Project)) {
                said.project = Some(project.id.clone());
                said.spans.push((span(1), Kind::Project));
            } else if !keep.contains(&Kind::Tag) && !name.chars().all(|c| c.is_ascii_digit()) {
                let typed = line[words[at].0.clone()].trim_start_matches('#').trim_end_matches([',', '.']);
                let known = state.tags.iter().find(|tag| plain(tag) == plain(name)).cloned();
                said.tags.push(known.unwrap_or_else(|| typed.to_string()));
                said.spans.push((span(1), Kind::Tag));
            }
            at += 1;
            continue;
        }
        // "by friday", "due 5 jan".
        if matches!(word(at), "by" | "due") && said.deadline.is_none() && !keep.contains(&Kind::Deadline) && let Some((day, n)) = day(&words[at + 1..], true, now).filter(|(day, _)| dates::date(day).is_some() || day == when::TODAY) {
            said.deadline = Some(if day == when::TODAY { now.today.clone() } else { day });
            said.spans.push((span(n + 1), Kind::Deadline));
            at += n + 1;
            continue;
        }
        if said.when.is_none() && !keep.contains(&Kind::When) {
            let led = matches!(word(at), "on" | "this");
            let from = at + usize::from(led);
            if let Some((day, n)) = day(&words[from..], led, now) {
                let n = n + from - at;
                said.when = Some(day);
                said.spans.push((span(n), Kind::When));
                at += n;
                continue;
            }
        }
        if said.start_minutes.is_none() && !keep.contains(&Kind::Time) && let Some((minutes, n)) = time(&words[at..]) {
            said.start_minutes = Some(minutes);
            said.spans.push((span(n), Kind::Time));
            at += n;
            continue;
        }
        at += 1;
    }
    // A time is of a day; what is for someday has none.
    if said.start_minutes.is_some() && said.when.as_deref().is_none_or(|when| when == when::SOMEDAY) {
        said.when = Some(when::TODAY.into());
    }
    let mut left = line.to_string();
    for (span, _) in said.spans.iter().rev() {
        left.replace_range(span.clone(), "");
    }
    said.title = left.split_whitespace().collect::<Vec<_>>().join(" ");
    said
}

/// A day alone, as it is typed where only a day is asked for.
pub fn read_when(line: &str, now: &Now) -> Option<(Option<String>, Option<u32>)> {
    let said = read(line, &State::default(), now, &[Kind::Project, Kind::Tag, Kind::Deadline]);
    let words = split(line);
    // "sat" alone is a day here, though it is a word in a title.
    let when = said.when.or_else(|| day(&words, true, now).map(|(day, _)| day));
    (when.is_some() || said.start_minutes.is_some()).then_some((when, said.start_minutes))
}

fn split(line: &str) -> Vec<(Range<usize>, String)> {
    let mut words = Vec::new();
    let mut from = None;
    for (at, c) in line.char_indices().chain([(line.len(), ' ')]) {
        match (c.is_whitespace(), from) {
            (false, None) => from = Some(at),
            (true, Some(start)) => {
                let word = line[start..at].trim_end_matches([',', '.', '!', '?', ';']);
                if !word.is_empty() {
                    words.push((start..start + word.len(), word.to_lowercase()));
                }
                from = None;
            }
            _ => {}
        }
    }
    words
}

fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// `led`: after a word that a day follows, where "sat" is one.
fn weekday(word: &str, led: bool) -> Option<Weekday> {
    Some(match word {
        "monday" | "mon" => Weekday::Mon,
        "tuesday" | "tue" | "tues" => Weekday::Tue,
        "wednesday" | "wed" => Weekday::Wed,
        "thursday" | "thu" | "thur" | "thurs" => Weekday::Thu,
        "friday" | "fri" => Weekday::Fri,
        "saturday" => Weekday::Sat,
        "sunday" => Weekday::Sun,
        "sat" if led => Weekday::Sat,
        "sun" if led => Weekday::Sun,
        _ => return None,
    })
}

fn month(word: &str) -> Option<u32> {
    const NAMES: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    NAMES.iter().position(|name| *name == word || (word.len() >= 3 && word == &name[..3]) || (word == "sept" && *name == "september")).map(|at| at as u32 + 1)
}

fn day_number(word: &str) -> Option<u32> {
    let word = ["st", "nd", "rd", "th"].iter().find_map(|end| word.strip_suffix(end)).unwrap_or(word);
    word.parse().ok().filter(|n| (1..=31).contains(n) && word.len() <= 2)
}

/// The day `words` begin with, and how many of them say it.
fn day(words: &[(Range<usize>, String)], led: bool, now: &Now) -> Option<(String, usize)> {
    let word = |at: usize| words.get(at).map_or("", |(_, word)| word.as_str());
    let today = dates::date(&now.today)?;
    let on = |days: i64| dates::add_days(&now.today, days);
    let next = |day: Weekday| match (day.num_days_from_monday() as i64 - today.weekday().num_days_from_monday() as i64).rem_euclid(7) {
        0 => 7,
        days => days,
    };
    // The next one there is of a day of the year.
    let of_year = |month: u32, day: u32| {
        let this = NaiveDate::from_ymd_opt(today.year(), month, day).filter(|date| *date >= today);
        this.or_else(|| NaiveDate::from_ymd_opt(today.year() + 1, month, day)).map(dates::key)
    };
    match (word(0), word(1)) {
        ("today", _) => return Some((when::TODAY.into(), 1)),
        ("tonight", _) => return Some((when::EVENING.into(), 1)),
        ("this", "evening") => return Some((when::EVENING.into(), 2)),
        ("evening", _) if led => return Some((when::EVENING.into(), 1)),
        ("tomorrow" | "tmrw" | "tmr", _) => return Some((on(1), 1)),
        ("someday", _) => return Some((when::SOMEDAY.into(), 1)),
        ("next", "week") => return Some((on(next(Weekday::Mon)), 2)),
        ("next", "month") => {
            let (year, month) = if today.month() == 12 { (today.year() + 1, 1) } else { (today.year(), today.month() + 1) };
            return NaiveDate::from_ymd_opt(year, month, 1).map(|date| (dates::key(date), 2));
        }
        // Past this week's.
        ("next", name) if weekday(name, true).is_some() => {
            let days = next(weekday(name, true)?);
            let this_week = days < 7 - today.weekday().num_days_from_monday() as i64;
            return Some((on(if this_week { days + 7 } else { days }), 2));
        }
        ("in", n) => {
            let n: i64 = if matches!(n, "a" | "an" | "one") { 1 } else { n.parse().ok().filter(|n| (1..1000).contains(n))? };
            return match word(2) {
                "day" | "days" => Some((on(n), 3)),
                "week" | "weeks" => Some((on(n * 7), 3)),
                "month" | "months" => today.checked_add_months(chrono::Months::new(n as u32)).map(|date| (dates::key(date), 3)),
                _ => None,
            };
        }
        _ => {}
    }
    if let Some(day) = weekday(word(0), led) {
        return Some((on(next(day)), 1));
    }
    if let (Some(month), Some(day)) = (month(word(0)), day_number(word(1))) {
        return of_year(month, day).map(|date| (date, 2));
    }
    if let (Some(day), Some(month)) = (day_number(word(0)), month(word(1))) {
        return of_year(month, day).map(|date| (date, 2));
    }
    dates::date(word(0)).map(|date| (dates::key(date), 1))
}

/// "3pm", "at 9", "15:00", "9:30 am": a number alone is not a time.
fn time(words: &[(Range<usize>, String)]) -> Option<(u32, usize)> {
    let word = |at: usize| words.get(at).map_or("", |(_, word)| word.as_str());
    let led = word(0) == "at";
    let from = usize::from(led);
    let first = word(from);
    if !first.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    if matches!(word(from + 1), "am" | "pm") && let Some(minutes) = dates::read_clock(&format!("{first} {}", word(from + 1))) {
        return Some((minutes, from + 2));
    }
    let plainly = first.contains(':') || first.ends_with("am") || first.ends_with("pm");
    (led || plainly).then(|| dates::read_clock(first)).flatten().map(|minutes| (minutes, from + 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Project;

    /// A Saturday.
    fn now() -> Now {
        Now { today: "2026-12-26".into(), minutes: 600 }
    }

    fn state() -> State {
        let project = |id: &str, name: &str| Project { id: id.into(), name: name.into(), ..Default::default() };
        State { projects: vec![project("l", "Launch Website"), project("o", "Office Move")], tags: vec!["Design".into()], ..Default::default() }
    }

    fn said(line: &str) -> Said {
        read(line, &state(), &now(), &[])
    }

    #[test]
    fn a_day_and_a_time_are_taken_out_of_the_words() {
        let it = said("Book the photographer fri 3pm");
        assert_eq!((it.title.as_str(), it.when.as_deref(), it.start_minutes), ("Book the photographer", Some("2027-01-01"), Some(900)));
        assert_eq!(it.spans, [(22..25, Kind::When), (26..29, Kind::Time)]);
        let it = said("Call Mum tomorrow at 9");
        assert_eq!((it.title.as_str(), it.when.as_deref(), it.start_minutes), ("Call Mum", Some("2026-12-27"), Some(540)));
        assert_eq!(said("Dinner at 19:30").when.as_deref(), Some("today"), "a time alone is today's");
        assert_eq!(said("Films tonight").when.as_deref(), Some("evening"));
    }

    #[test]
    fn the_ways_a_day_is_said() {
        for (words, day) in [
            ("in 4 days", "2026-12-30"),
            ("in a week", "2027-01-02"),
            ("in 2 months", "2027-02-26"),
            ("next week", "2026-12-28"),
            ("next month", "2027-01-01"),
            ("next monday", "2026-12-28"),
            ("saturday", "2027-01-02"),
            ("on sun", "2026-12-27"),
            ("jan 5", "2027-01-05"),
            ("31st dec", "2026-12-31"),
            ("2027-03-04", "2027-03-04"),
        ] {
            assert_eq!(said(&format!("Go {words}")).when.as_deref(), Some(day), "{words}");
        }
        assert_eq!(read_when("sat", &now()), Some((Some("2027-01-02".into()), None)));
        assert_eq!(read_when("3pm", &now()), Some((Some("today".into()), Some(900))));
        assert_eq!(read_when("soon", &now()), None);
    }

    #[test]
    fn words_that_only_look_like_it_stay() {
        for line in ["Buy sun cream", "Read chapter 9", "May need paint", "Pay 20", "Go in 5 minutes", "Fix bug #12", "Meet at the station", "Order 10:75 screws"] {
            let it = said(line);
            assert_eq!((it.title.as_str(), it.when, it.start_minutes, it.spans.len()), (line, None, None, 0), "{line}");
        }
    }

    #[test]
    fn a_deadline_a_project_and_tags() {
        let it = said("Send copy by fri #launch #design #New today");
        assert_eq!((it.title.as_str(), it.deadline.as_deref(), it.project.as_deref(), it.when.as_deref()), ("Send copy", Some("2027-01-01"), Some("l"), Some("today")));
        assert_eq!(it.tags, ["Design", "New"]);
        assert_eq!(said("Stand by me").title, "Stand by me");
    }

    #[test]
    fn what_was_said_to_be_words_is_left() {
        let it = read("Watch Friday today", &state(), &now(), &[Kind::When]);
        assert_eq!((it.title.as_str(), it.when), ("Watch Friday today", None));
    }
}
