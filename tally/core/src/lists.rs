//! Which to-dos each built-in list holds, and in what order.

use std::cmp::Ordering;

use crate::dates::Now;
use crate::model::{State, Task, when};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SmartList {
    Inbox,
    Today,
    Upcoming,
    Overdue,
    Anytime,
    Someday,
    Logbook,
    Trash,
}

impl SmartList {
    pub const ALL: [SmartList; 8] = [Self::Inbox, Self::Today, Self::Upcoming, Self::Overdue, Self::Anytime, Self::Someday, Self::Logbook, Self::Trash];

    pub fn key(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::Today => "today",
            Self::Upcoming => "upcoming",
            Self::Overdue => "overdue",
            Self::Anytime => "anytime",
            Self::Someday => "someday",
            Self::Logbook => "logbook",
            Self::Trash => "trash",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|list| list.key() == key)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Inbox => "Inbox",
            Self::Today => "Today",
            Self::Upcoming => "Upcoming",
            Self::Overdue => "Overdue",
            Self::Anytime => "Anytime",
            Self::Someday => "Someday",
            Self::Logbook => "Logbook",
            Self::Trash => "Trash",
        }
    }
}

/// The order dragging gives; two of the same keep the order they came in.
pub fn by_order(a: &Task, b: &Task) -> Ordering {
    a.order.unwrap_or(0.0).total_cmp(&b.order.unwrap_or(0.0))
}

fn reached(day: Option<&str>, now: &Now) -> bool {
    day.is_some_and(|d| now.is_today(d) || now.is_past(d))
}

/// Planned for today or before, or its deadline is here.
pub fn is_due(task: &Task, now: &Now) -> bool {
    matches!(task.when.as_deref(), Some(when::TODAY | when::EVENING)) || reached(task.day(), now) || reached(task.deadline.as_deref(), now)
}

fn is_later(task: &Task, now: &Now) -> bool {
    task.day().is_some_and(|d| now.is_future(d))
}

/// The day it was first missed: planned or due, whichever is earlier.
pub fn overdue_since<'a>(task: &'a Task, now: &Now) -> Option<&'a str> {
    let past = |day: Option<&'a str>| day.filter(|d| now.is_past(d));
    match (past(task.day()), past(task.deadline.as_deref())) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The to-dos of `list`. Parts of a to-do are shown under it, so only the
/// Logbook and the Trash list them on their own.
pub fn of<'a>(list: SmartList, state: &'a State, now: &Now) -> Vec<&'a Task> {
    let filed = |t: &Task| t.project_id.is_some() || t.area_id.is_some();
    let someday = |t: &Task| t.when.as_deref() == Some(when::SOMEDAY);
    let holds = |t: &Task| match list {
        SmartList::Logbook => t.is_logged(),
        SmartList::Trash => t.is_trashed(),
        _ if !t.is_open() || t.parent_id.is_some() => false,
        SmartList::Inbox => !filed(t) && t.when.is_none(),
        SmartList::Today => is_due(t, now),
        SmartList::Upcoming => is_later(t, now),
        SmartList::Overdue => overdue_since(t, now).is_some(),
        SmartList::Anytime => !someday(t) && !is_later(t, now) && (filed(t) || is_due(t, now)),
        SmartList::Someday => someday(t),
    };
    let mut tasks: Vec<&Task> = state.tasks.iter().filter(|t| holds(t)).collect();
    match list {
        SmartList::Upcoming => tasks.sort_by(|a, b| a.when.cmp(&b.when)),
        SmartList::Overdue => tasks.sort_by(|a, b| overdue_since(a, now).cmp(&overdue_since(b, now))),
        SmartList::Logbook => tasks.sort_by(|a, b| b.completed_at.unwrap_or(0.0).total_cmp(&a.completed_at.unwrap_or(0.0))),
        SmartList::Trash => {}
        _ => tasks.sort_by(|a, b| by_order(a, b)),
    }
    tasks
}

/// A to-do's own parts, in order.
pub fn parts<'a>(state: &'a State, parent: &str) -> Vec<&'a Task> {
    ordered(state.tasks.iter().filter(|t| t.parent_id.as_deref() == Some(parent) && !t.is_trashed()))
}

/// What a project holds, done or not.
pub fn in_project<'a>(state: &'a State, project: &str) -> Vec<&'a Task> {
    ordered(state.tasks.iter().filter(|t| t.project_id.as_deref() == Some(project) && !t.is_trashed()))
}

/// What is filed in an area itself, not in one of its projects.
pub fn in_area<'a>(state: &'a State, area: &str) -> Vec<&'a Task> {
    ordered(state.tasks.iter().filter(|t| t.area_id.as_deref() == Some(area) && t.project_id.is_none() && !t.is_trashed()))
}

fn ordered<'a>(tasks: impl Iterator<Item = &'a Task>) -> Vec<&'a Task> {
    let mut tasks: Vec<&Task> = tasks.collect();
    tasks.sort_by(|a, b| by_order(a, b));
    tasks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Status;

    fn state() -> State {
        let task = |id: &str, when: Option<&str>, deadline: Option<&str>, edit: fn(&mut Task)| {
            let mut t = Task { id: id.into(), when: when.map(Into::into), deadline: deadline.map(Into::into), ..Task::default() };
            edit(&mut t);
            t
        };
        State {
            tasks: vec![
                task("loose", None, None, |_| {}),
                task("filed", None, None, |t| t.project_id = Some("p".into())),
                task("today", Some("today"), None, |_| {}),
                task("evening", Some("evening"), None, |_| {}),
                task("missed", Some("2026-12-01"), None, |t| t.area_id = Some("a".into())),
                task("due", None, Some("2026-12-26"), |_| {}),
                task("later", Some("2027-01-05"), None, |_| {}),
                task("sooner", Some("2026-12-30"), None, |_| {}),
                task("someday", Some("someday"), None, |_| {}),
                task("late", Some("2026-12-20"), Some("2026-11-30"), |_| {}),
                task("part", Some("today"), None, |t| t.parent_id = Some("today".into())),
                task("done", Some("today"), None, |t| (t.status, t.completed_at) = (Status::Completed, Some(1.0))),
                task("dropped", None, None, |t| (t.status, t.completed_at) = (Status::Canceled, Some(2.0))),
                task("binned", None, None, |t| t.status = Status::Trashed),
            ],
            ..State::default()
        }
    }

    #[test]
    fn every_list_holds_what_it_should() {
        let (state, now) = (state(), Now { today: "2026-12-26".into(), minutes: 0 });
        let ids = |list| of(list, &state, &now).iter().map(|t| t.id.as_str()).collect::<Vec<_>>();
        // A deadline alone leaves a to-do in the Inbox too, as it always has.
        assert_eq!(ids(SmartList::Inbox), ["loose", "due"]);
        assert_eq!(ids(SmartList::Today), ["today", "evening", "missed", "due", "late"]);
        assert_eq!(ids(SmartList::Upcoming), ["sooner", "later"]);
        assert_eq!(ids(SmartList::Overdue), ["late", "missed"]);
        assert_eq!(ids(SmartList::Anytime), ["filed", "today", "evening", "missed", "due", "late"]);
        assert_eq!(ids(SmartList::Someday), ["someday"]);
        assert_eq!(ids(SmartList::Logbook), ["dropped", "done"]);
        assert_eq!(ids(SmartList::Trash), ["binned"]);
        assert_eq!(parts(&state, "today").len(), 1);
    }
}
