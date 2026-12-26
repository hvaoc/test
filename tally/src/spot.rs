//! What a tab can show: a built-in list, a project, an area or a saved view.
//! The shell knows each by a made-up path.

use std::path::{Path, PathBuf};

use dotts_shell::registry::Place;
use tally_core::lists::SmartList;
use tally_core::model::{State, Status, Task};
use tally_core::{dates::Now, lists};

use crate::looks;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spot {
    List(SmartList),
    Project(String),
    Area(String),
    View(String),
}

impl Spot {
    pub fn path(&self) -> PathBuf {
        let (kind, id) = match self {
            Spot::List(list) => ("list", list.key()),
            Spot::Project(id) => ("project", id.as_str()),
            Spot::Area(id) => ("area", id.as_str()),
            Spot::View(id) => ("view", id.as_str()),
        };
        PathBuf::from(format!("tally:/{kind}/{id}"))
    }

    pub fn from_path(path: &Path) -> Option<Self> {
        let (kind, id) = path.to_str()?.strip_prefix("tally:/")?.split_once('/')?;
        match kind {
            "list" => SmartList::from_key(id).map(Spot::List),
            "project" => Some(Spot::Project(id.into())),
            "area" => Some(Spot::Area(id.into())),
            "view" => Some(Spot::View(id.into())),
            _ => None,
        }
    }

    /// Where to find `task`.
    pub fn of(task: &Task, state: &State, now: &Now) -> Self {
        // A part of a to-do is where the whole is.
        let mut task = task;
        for _ in 0..64 {
            match task.parent_id.as_deref().and_then(|id| state.tasks.iter().find(|t| t.id == id)) {
                Some(whole) => task = whole,
                None => break,
            }
        }
        match task.status {
            Status::Trashed => return Spot::List(SmartList::Trash),
            Status::Completed | Status::Canceled => return Spot::List(SmartList::Logbook),
            Status::Open => {}
        }
        if let Some(project) = task.project_id.as_deref().filter(|id| state.projects.iter().any(|p| p.id == **id)) {
            return Spot::Project(project.into());
        }
        let list = if lists::is_due(task, now) {
            SmartList::Today
        } else if task.when.as_deref() == Some(tally_core::model::when::SOMEDAY) {
            SmartList::Someday
        } else if task.day().is_some() {
            SmartList::Upcoming
        } else if task.area_id.is_some() {
            SmartList::Anytime
        } else {
            SmartList::Inbox
        };
        Spot::List(list)
    }
}

/// A tab's name and icon; `None` once what it showed is deleted.
pub fn place(path: &Path) -> Option<Place> {
    let spot = Spot::from_path(path)?;
    let state = crate::book::shown()?;
    let named = |name: &str, untitled: &str| if name.is_empty() { untitled.to_string() } else { name.to_string() };
    let emoji = |emoji: &str| Some(emoji.to_string()).filter(|e| !e.is_empty());
    match &spot {
        Spot::List(list) => Some(Place { name: list.title().into(), icon: Some(looks::list(*list).0), emoji: None }),
        Spot::Project(id) => state.projects.iter().find(|p| p.id == *id).map(|p| Place { name: named(&p.name, "New Project"), icon: Some("hash"), emoji: emoji(&p.emoji) }),
        Spot::Area(id) => state.areas.iter().find(|a| a.id == *id).map(|a| Place { name: named(&a.name, "New Area"), icon: Some("box"), emoji: emoji(&a.emoji) }),
        Spot::View(id) => state.views.iter().find(|v| v.id == *id).map(|v| Place { name: named(&v.name, "Saved Search"), icon: Some("bookmark"), emoji: None }),
    }
}
