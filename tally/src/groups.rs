//! The columns a board has, and what a to-do becomes when it is put in one.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use tally_core::dates::{self, Now};
use tally_core::lists::by_order;
use tally_core::model::{Heading, Priority, Task, when};

/// How one list is laid out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    pub layout: Layout,
    pub grouping: Grouping,
    pub sorting: Sorting,
    /// How a calendar and a timeline were left.
    pub mode: dotts_views::calendar::Mode,
    pub zoom: dotts_views::timeline::Zoom,
    pub filter: Filter,
}

impl Display {
    /// Whether a list is in its own sections and the person's own order.
    pub fn plain(&self) -> bool {
        self.grouping == Grouping::Section && self.sorting == Sorting::Manual
    }
}

/// The to-dos of a list that are shown. A new one shows them all.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub date: ByDate,
    pub priority: ByPriority,
    pub tag: Option<String>,
}

impl Filter {
    pub fn is_on(&self) -> bool {
        *self != Filter::default()
    }

    pub fn keeps(&self, task: &Task, now: &Now) -> bool {
        let day = planned(task, now);
        let date = match self.date {
            ByDate::All => true,
            ByDate::Overdue => task.is_open() && [day, task.deadline.as_deref()].into_iter().flatten().any(|day| now.is_past(day)),
            ByDate::Today => day.is_some_and(|day| now.is_today(day)),
            ByDate::Upcoming => day.is_some_and(|day| now.is_future(day)),
            ByDate::None => day.is_none(),
        };
        let priority = match self.priority {
            ByPriority::All => true,
            ByPriority::High => task.priority == Some(Priority::High),
            ByPriority::Medium => task.priority == Some(Priority::Medium),
            ByPriority::Low => task.priority == Some(Priority::Low),
            ByPriority::None => task.priority.is_none(),
        };
        date && priority && self.tag.as_ref().is_none_or(|tag| task.tags.contains(tag))
    }
}

macro_rules! choices {
    ($name:ident { $($variant:ident $label:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $name { #[default] $($variant),+ }
        impl $name {
            pub const ALL: &[$name] = &[$($name::$variant),+];
            pub fn label(self) -> &'static str { match self { $($name::$variant => $label),+ } }
        }
    };
}
choices!(Layout { List "List", Board "Board", Calendar "Calendar", Timeline "Timeline" });
choices!(Grouping { Section "Section", Priority "Priority", Date "Date", Deadline "Deadline", Tag "Tag", None "None" });
choices!(ByDate { All "All", Overdue "Overdue", Today "Today", Upcoming "Upcoming", None "No date" });
choices!(ByPriority { All "All", High "High", Medium "Medium", Low "Low", None "No priority" });
choices!(Sorting { Manual "By hand", Name "Name", Priority "Priority", Date "Date" });

#[derive(Debug, PartialEq)]
pub struct Group<'a> {
    pub id: String,
    pub title: String,
    pub priority: Option<Priority>,
    pub tasks: Vec<&'a Task>,
}

const DAYS: [(&str, &str); 6] = [("d:over", "Overdue"), ("d:today", "Today"), ("d:tomorrow", "Tomorrow"), ("d:week", "This Week"), ("d:later", "Later"), ("d:none", "")];

/// The day a to-do is planned for; what is for today or this evening is
/// today's.
pub fn planned<'a>(task: &'a Task, now: &'a Now) -> Option<&'a str> {
    match task.when.as_deref() {
        Some(when::TODAY | when::EVENING) => Some(&now.today),
        _ => task.day(),
    }
}

fn day_group(day: Option<&str>, now: &Now) -> &'static str {
    let Some(day) = day else { return "d:none" };
    let on = |n| dates::add_days(&now.today, n);
    if now.is_past(day) {
        "d:over"
    } else if now.is_today(day) {
        "d:today"
    } else if day == on(1) {
        "d:tomorrow"
    } else if day <= on(7).as_str() {
        "d:week"
    } else {
        "d:later"
    }
}

/// `tasks` in columns. Every one is in a column, and with tags in as many as
/// it has.
pub fn groups<'a>(tasks: &[&'a Task], display: &Display, headings: &[&Heading], now: &Now) -> Vec<Group<'a>> {
    let group = |id: String, title: &str, holds: &dyn Fn(&Task) -> bool| Group { id, title: title.into(), priority: None, tasks: tasks.iter().copied().filter(|t| holds(t)).collect() };
    let mut groups = match display.grouping {
        Grouping::None => vec![group("all".into(), "All", &|_| true)],
        Grouping::Section => {
            let known = |t: &Task| t.heading_id.as_deref().is_some_and(|id| headings.iter().any(|h| h.id == id));
            let mut groups = vec![group("h:".into(), "No section", &|t| !known(t))];
            groups.extend(headings.iter().map(|h| group(format!("h:{}", h.id), &h.title, &|t| t.heading_id.as_ref() == Some(&h.id))));
            groups
        }
        Grouping::Priority => {
            let mut groups: Vec<Group> = Priority::ALL.map(|p| Group { priority: Some(p), ..group(format!("p:{}", p.key()), p.label(), &|t| t.priority == Some(p)) }).into();
            groups.push(group("p:".into(), "No priority", &|t| t.priority.is_none()));
            groups
        }
        Grouping::Tag => {
            let tags: BTreeSet<&String> = tasks.iter().flat_map(|t| &t.tags).collect();
            let mut groups: Vec<Group> = tags.into_iter().map(|tag| group(format!("t:{tag}"), tag, &|t| t.tags.contains(tag))).collect();
            groups.push(group("t:".into(), "No tag", &|t| t.tags.is_empty()));
            groups
        }
        Grouping::Date | Grouping::Deadline => {
            let deadline = display.grouping == Grouping::Deadline;
            DAYS.map(|(id, title)| {
                let title = if !title.is_empty() { title } else if deadline { "No deadline" } else { "No date" };
                group(id.into(), title, &|t| day_group(if deadline { t.deadline.as_deref() } else { planned(t, now) }, now) == id)
            })
            .into()
        }
    };
    groups.iter_mut().for_each(|group| group.tasks.sort_by(|a, b| compare(a, b, display.sorting, now)));
    groups
}

pub fn compare(a: &Task, b: &Task, sorting: Sorting, now: &Now) -> Ordering {
    let rank = |t: &Task| t.priority.map_or(9, |p| p as u8);
    // Those with none come last.
    let day = |t: &Task| t.deadline.as_deref().or(planned(t, now)).unwrap_or("~").to_string();
    match sorting {
        Sorting::Manual => Ordering::Equal,
        Sorting::Name => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
        Sorting::Priority => rank(a).cmp(&rank(b)),
        Sorting::Date => day(a).cmp(&day(b)),
    }
    .then_with(|| by_order(a, b))
}

/// What makes a to-do belong in the column `to`. `from` is the one it
/// leaves, or none for a new to-do.
pub fn adopt(task: &mut Task, from: Option<&str>, to: &str, grouping: Grouping, now: &Now) {
    let Some((_, value)) = to.split_once(':') else { return };
    let some = || Some(value.to_string()).filter(|value| !value.is_empty());
    match grouping {
        Grouping::None => {}
        Grouping::Section => task.heading_id = some(),
        Grouping::Priority => task.priority = Priority::ALL.into_iter().find(|p| p.key() == value),
        Grouping::Tag => {
            // Out of one tag and into another; the rest stay.
            match some() {
                None => task.tags.clear(),
                Some(tag) => {
                    let left = from.and_then(|from| from.strip_prefix("t:"));
                    task.tags.retain(|known| Some(known.as_str()) != left && *known != tag);
                    task.tags.push(tag);
                }
            }
        }
        Grouping::Date | Grouping::Deadline => {
            let day = match value {
                "over" => Some(-1),
                "today" => Some(0),
                "tomorrow" => Some(1),
                "week" => Some(3),
                "later" => Some(14),
                _ => None,
            }
            .map(|n| dates::add_days(&now.today, n));
            if grouping == Grouping::Deadline { task.deadline = day } else { crate::menus::set_when(task, day) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> Now {
        Now { today: "2026-12-26".into(), minutes: 600 }
    }

    #[test]
    fn a_filter_keeps_what_is_all_it_asks() {
        let task = Task { when: Some("today".into()), priority: Some(Priority::High), tags: vec!["a".into()], deadline: Some("2026-12-20".into()), ..Task::default() };
        let keeps = |date, priority, tag: Option<&str>| Filter { date, priority, tag: tag.map(Into::into) }.keeps(&task, &now());
        assert!(!Filter::default().is_on() && keeps(ByDate::All, ByPriority::All, None));
        assert!(keeps(ByDate::Today, ByPriority::High, Some("a")) && keeps(ByDate::Overdue, ByPriority::All, None));
        assert!(!keeps(ByDate::Upcoming, ByPriority::High, None) && !keeps(ByDate::Today, ByPriority::Low, None) && !keeps(ByDate::Today, ByPriority::High, Some("b")));
        assert!(!keeps(ByDate::None, ByPriority::All, None));
    }

    #[test]
    fn what_is_put_in_a_column_is_then_in_it() {
        let headings = [Heading { id: "h1".into(), title: "Design".into(), ..Default::default() }];
        let headings: Vec<&Heading> = headings.iter().collect();
        for &grouping in Grouping::ALL {
            let display = Display { grouping, ..Default::default() };
            // One of each tag, so that there are columns for them.
            let seed = Task { id: "seed".into(), tags: vec!["Home".into(), "Work".into()], ..Default::default() };
            let ids: Vec<String> = groups(&[&seed], &display, &headings, &now()).into_iter().map(|g| g.id).collect();
            for to in &ids {
                let mut task = Task { id: "it".into(), tags: vec!["Home".into()], deadline: Some("2027-03-01".into()), ..Default::default() };
                adopt(&mut task, Some("t:Home"), to, grouping, &now());
                let groups = groups(&[&seed, &task], &display, &headings, &now());
                assert!(groups.iter().any(|g| g.id == *to && g.tasks.iter().any(|t| t.id == "it")), "{grouping:?} {to}");
            }
        }
    }

    #[test]
    fn one_whose_section_is_gone_is_with_those_in_none_and_sorting_puts_none_last() {
        let task = |id: &str, title: &str, priority, heading: Option<&str>| Task { id: id.into(), title: title.into(), priority, heading_id: heading.map(Into::into), ..Default::default() };
        let (a, b) = (task("a", "beta", None, Some("gone")), task("b", "Alpha", Some(Priority::Low), None));
        let ids = |sorting| groups(&[&a, &b], &Display { sorting, ..Default::default() }, &[], &now())[0].tasks.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        assert_eq!((ids(Sorting::Manual), ids(Sorting::Name), ids(Sorting::Priority)), (vec!["a".into(), "b".into()], vec!["b".into(), "a".into()], vec!["b".to_string(), "a".into()]));
    }
}
