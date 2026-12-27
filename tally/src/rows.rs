//! What a page shows, top to bottom: its sections, and the to-dos in them
//! with their parts under them.

use std::collections::{BTreeMap, HashMap, HashSet};

use tally_core::Library;
use tally_core::dates::{self, Now};
use tally_core::lists::{self, SmartList, by_order};
use tally_core::model::{State, Task, when};

use crate::groups::{self, Grouping};
use crate::settings::Tally;
use crate::spot::Spot;

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Section(Section),
    Task { id: String, depth: usize, folded: Option<bool> },
    /// The rest of a long section: how many are not shown, or none when they
    /// all are.
    More { section: String, left: usize },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub title: String,
    pub note: String,
    /// Done, and all there are; nothing to say when there are none.
    pub done: usize,
    pub all: usize,
    /// The project's section it is, which can be renamed and folded.
    pub heading: Option<String>,
    pub folded: bool,
    pub list: Option<SmartList>,
    /// The day it is, in Upcoming.
    pub day: Option<String>,
}

type Part<'a> = (Option<Section>, Vec<&'a Task>);

/// `opened` are the to-dos whose parts are shown, and the sections shown
/// whole.
pub fn rows(spot: &Spot, library: &Library, settings: &Tally, now: &Now, opened: &HashSet<String>) -> Vec<Row> {
    let state = library.state();
    let mut children: HashMap<&str, Vec<&Task>> = HashMap::new();
    for task in state.tasks.iter().filter(|t| !t.is_trashed()) {
        if let Some(parent) = task.parent_id.as_deref() {
            children.entry(parent).or_default().push(task);
        }
    }
    children.values_mut().for_each(|parts| parts.sort_by(|a, b| by_order(a, b)));
    let mut rows = Vec::new();
    for (section, tasks) in arranged(spot, library, settings, now) {
        let folded = section.as_ref().is_some_and(|s| s.folded);
        let long = section.as_ref().and_then(|s| s.heading.clone()).filter(|_| tasks.len() > settings.section_count.max(1) as usize);
        rows.extend(section.map(Row::Section));
        if folded {
            continue;
        }
        let shown = if long.as_ref().is_some_and(|id| !opened.contains(id)) { settings.section_count.max(1) as usize } else { tasks.len() };
        for task in &tasks[..shown] {
            push(task, 0, &children, opened, &mut rows);
        }
        rows.extend(long.map(|section| Row::More { section, left: tasks.len() - shown }));
    }
    rows
}

fn push(task: &Task, depth: usize, children: &HashMap<&str, Vec<&Task>>, opened: &HashSet<String>, rows: &mut Vec<Row>) {
    let parts = children.get(task.id.as_str());
    let folded = parts.map(|_| !opened.contains(&task.id));
    rows.push(Row::Task { id: task.id.clone(), depth, folded });
    // Deeper than anyone nests: two to-dos inside each other, from a sync.
    if folded == Some(false) && depth < 32 {
        parts.into_iter().flatten().for_each(|part| push(part, depth + 1, children, opened, rows));
    }
}

/// The list's own sections, or those asked for, with what the filter keeps.
fn arranged<'a>(spot: &Spot, library: &'a Library, settings: &Tally, now: &Now) -> Vec<Part<'a>> {
    let display = crate::layouts::chosen(settings, spot);
    let mut parts = parts(spot, library, settings, now);
    if display.filter.is_on() {
        parts.iter_mut().for_each(|(_, tasks)| tasks.retain(|t| display.filter.keeps(t, now)));
        parts.retain(|(_, tasks)| !tasks.is_empty());
    }
    if display.plain() {
        return parts;
    }
    if display.grouping == Grouping::Section {
        parts.iter_mut().for_each(|(_, tasks)| tasks.sort_by(|a, b| groups::compare(a, b, display.sorting, now)));
    } else {
        let tasks: Vec<&Task> = parts.into_iter().flat_map(|(_, tasks)| tasks).collect();
        let bare = display.grouping == Grouping::None;
        parts = groups::groups(&tasks, &display, &[], now).into_iter().filter(|group| !group.tasks.is_empty()).map(|group| ((!bare).then(|| Section { title: group.title, ..Section::default() }), group.tasks)).collect();
    }
    if !settings.keep_completed_in_place {
        parts.iter_mut().for_each(|(_, tasks)| tasks.sort_by_key(|t| !t.is_open()));
    }
    parts
}

fn parts<'a>(spot: &Spot, library: &'a Library, settings: &Tally, now: &Now) -> Vec<Part<'a>> {
    let state = library.state();
    match spot {
        Spot::Project(id) => project(id, library, settings),
        Spot::Area(id) => area(id, state, now),
        Spot::View(id) => vec![(None, library.view(id).map(|view| view.query.run(state, now)).unwrap_or_default())],
        Spot::List(list) => list_parts(*list, state, now),
    }
}

fn project<'a>(id: &str, library: &'a Library, settings: &Tally) -> Vec<Part<'a>> {
    let tasks: Vec<&Task> = lists::in_project(library.state(), id).into_iter().filter(|t| t.parent_id.is_none()).collect();
    let headings = library.headings(id);
    let under = |heading: Option<&str>| {
        // One whose section is gone is shown with those in none.
        let held = |t: &Task| t.heading_id.as_deref().filter(|h| headings.iter().any(|k| k.id == *h)) == heading;
        let (open, done): (Vec<&Task>, Vec<&Task>) = tasks.iter().copied().filter(|t| held(t)).partition(|t| t.is_open());
        let counts = (done.len(), open.len() + done.len());
        let mut shown = open;
        if settings.show_completed {
            shown.extend(done);
            if settings.keep_completed_in_place {
                shown.sort_by(|a, b| by_order(a, b));
            }
        }
        (shown, counts)
    };
    let mut parts = vec![(None, under(None).0)];
    parts.extend(headings.iter().map(|heading| {
        let (tasks, (done, all)) = under(Some(&heading.id));
        let section = Section { title: heading.title.clone(), note: heading.description.clone(), done, all, heading: Some(heading.id.clone()), folded: heading.collapsed, ..Section::default() };
        (Some(section), tasks)
    }));
    parts
}

/// What has a day in the area's projects, and what is filed in the area
/// itself.
fn area<'a>(id: &str, state: &'a State, now: &Now) -> Vec<Part<'a>> {
    let projects: HashSet<&str> = state.projects.iter().filter(|p| p.area_id.as_deref() == Some(id)).map(|p| p.id.as_str()).collect();
    let day = |t: &'a Task| match t.when.as_deref() {
        Some(when::TODAY | when::EVENING) => Some(now.today.as_str()),
        _ => t.day().or(t.deadline.as_deref()),
    };
    let own: Vec<&Task> = lists::in_area(state, id).into_iter().filter(|t| t.is_open() && t.parent_id.is_none()).collect();
    let mut dated: Vec<(&str, &Task)> =
        state.tasks.iter().filter(|t| t.is_open() && t.parent_id.is_none() && t.project_id.as_deref().is_some_and(|p| projects.contains(p))).filter_map(|t| Some((day(t)?, t))).collect();
    dated.sort_by_key(|(day, _)| *day);
    let part = |list: SmartList, takes: &dyn Fn(&str) -> bool| {
        let tasks: Vec<&Task> = dated.iter().filter(|(day, _)| takes(day)).map(|(_, t)| *t).collect();
        (Some(Section { title: list.title().into(), list: Some(list), ..Section::default() }), tasks)
    };
    let mut parts = vec![(None, own)];
    parts.push(part(SmartList::Today, &|day| now.is_today(day)));
    parts.push(part(SmartList::Upcoming, &|day| now.is_future(day)));
    parts.push(part(SmartList::Overdue, &|day| now.is_past(day)));
    parts.retain(|(_, tasks)| !tasks.is_empty());
    parts
}

fn list_parts<'a>(list: SmartList, state: &'a State, now: &Now) -> Vec<Part<'a>> {
    let tasks = lists::of(list, state, now);
    match list {
        SmartList::Today => {
            let (evening, day): (Vec<&Task>, Vec<&Task>) = tasks.into_iter().partition(|t| t.when.as_deref() == Some(when::EVENING));
            let mut parts = vec![(None, day)];
            if !evening.is_empty() {
                parts.push((Some(Section { title: "This Evening".into(), ..Section::default() }), evening));
            }
            parts
        }
        SmartList::Upcoming => {
            let mut days: BTreeMap<&str, Vec<&Task>> = BTreeMap::new();
            tasks.into_iter().for_each(|t| days.entry(t.day().unwrap_or_default()).or_default().push(t));
            days.into_iter().map(|(day, tasks)| (Some(Section { title: dates::relative(day, now), note: dates::long(day), day: Some(day.to_string()), ..Section::default() }), tasks)).collect()
        }
        SmartList::Logbook => {
            // Already the latest first.
            let mut parts: Vec<Part> = Vec::new();
            for task in tasks {
                let title = task.completed_at.map(dates::month_of).unwrap_or_default();
                match parts.last_mut() {
                    Some((Some(section), tasks)) if section.title == title => tasks.push(task),
                    _ => parts.push((Some(Section { title, ..Section::default() }), vec![task])),
                }
            }
            parts
        }
        _ => vec![(None, tasks)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> Now {
        Now { today: "2026-12-26".into(), minutes: 600 }
    }

    fn shown(rows: &[Row], library: &Library) -> Vec<String> {
        rows.iter()
            .map(|row| match row {
                Row::Section(section) => format!("# {} {}/{}", section.title, section.done, section.all),
                Row::More { left, .. } => format!("more {left}"),
                Row::Task { id, depth, .. } => format!("{}{}", "  ".repeat(*depth), library.task(id).unwrap().title),
            })
            .collect()
    }

    #[test]
    fn a_project_shows_its_sections_with_the_finished_below() {
        let mut library = Library::in_memory().unwrap();
        let project = library.add_project("Launch", None, "").unwrap();
        let heading = library.add_heading(&project, "Design").unwrap();
        let mut add = |title: &str, heading: Option<&String>, parent: Option<&String>| {
            library.add_task(|t| (t.title, t.project_id, t.heading_id, t.parent_id) = (title.into(), Some(project.clone()), heading.cloned(), parent.cloned())).unwrap()
        };
        let first = add("First", Some(&heading), None);
        let second = add("Second", Some(&heading), None);
        add("Part", Some(&heading), Some(&second));
        add("Loose", None, None);
        library.toggle_task(&first).unwrap();
        let spot = Spot::Project(project);
        let mut settings = Tally::default();
        let none = HashSet::new();
        assert_eq!(shown(&rows(&spot, &library, &settings, &now(), &none), &library), ["Loose", "# Design 1/2", "Second", "First"]);
        settings.keep_completed_in_place = true;
        let opened = HashSet::from([second]);
        assert_eq!(shown(&rows(&spot, &library, &settings, &now(), &opened), &library), ["Loose", "# Design 1/2", "First", "Second", "  Part"]);
        settings.show_completed = false;
        library.edit_heading(&heading, |h| h.collapsed = true).unwrap();
        assert_eq!(shown(&rows(&spot, &library, &settings, &now(), &none), &library), ["Loose", "# Design 1/2"]);
    }

    #[test]
    fn today_keeps_the_evening_apart_and_upcoming_goes_by_day() {
        let mut library = Library::in_memory().unwrap();
        for (title, when) in [("Now", "today"), ("Later", "evening"), ("Next", "2026-12-27"), ("After", "2026-12-29")] {
            library.add_task(|t| (t.title, t.when) = (title.into(), Some(when.into()))).unwrap();
        }
        let of = |list| shown(&rows(&Spot::List(list), &library, &Tally::default(), &now(), &HashSet::new()), &library);
        assert_eq!(of(SmartList::Today), ["Now", "# This Evening 0/0", "Later"]);
        assert_eq!(of(SmartList::Upcoming), ["# Tomorrow 0/0", "Next", "# Tue 0/0", "After"]);
    }
}
