//! Search over the to-dos, in the shell's dialog: what is found, by the list
//! it is in.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use dotts_shell::search::{self, Ask, Config, Found, Hit, Language, Outcome, PlainWords, Scope};
use tally_core::dates::Now;
use tally_core::lists;
use tally_core::model::{State, Task};
use tally_core::query::{self, Query};

use crate::spot::{self, Spot};

const MOST: usize = 200;

pub fn register() {
    dotts_shell::search::configure(Config { one: "list", many: "lists", icon: "list-todo", list_icon: "list-todo", actions: &[], ..Config::DEFAULT });
    dotts_shell::search::set_engine(search);
    dotts_shell::search::set_language(Arc::new(Words));
}

/// Plain words, looked for everywhere or in the list in front.
struct Words;

impl Language for Words {
    fn parse(&self, words: &str) -> Arc<dyn search::Query> {
        PlainWords.parse(words)
    }

    fn scopes(&self) -> &'static [Scope] {
        &[Scope::All, Scope::Here]
    }
}

/// What is in front, for the search that runs away from the window.
static FRONT: Mutex<Option<Spot>> = Mutex::new(None);

pub fn in_front(spot: &Spot) {
    *FRONT.lock().unwrap_or_else(|e| e.into_inner()) = Some(spot.clone());
}

/// The to-dos of `spot`, and their parts.
fn within(spot: &Spot, state: &State, now: &Now) -> HashSet<String> {
    let scoped = |kind: &str, id: &str| Query { scope: query::Scope { kind: kind.into(), id: Some(id.into()) }, include_completed: true, ..Query::default() }.run(state, now);
    let tasks: Vec<&Task> = match spot {
        Spot::Project(id) => scoped("project", id),
        Spot::Area(id) => scoped("area", id),
        Spot::List(list) => lists::of(*list, state, now),
        Spot::View(id) => state.views.iter().find(|v| v.id == *id).map(|v| v.query.run(state, now)).unwrap_or_default(),
    };
    let mut ids: HashSet<String> = tasks.iter().map(|t| t.id.clone()).collect();
    loop {
        let parts: Vec<String> = state.tasks.iter().filter(|t| !ids.contains(&t.id) && t.parent_id.as_ref().is_some_and(|whole| ids.contains(whole))).map(|t| t.id.clone()).collect();
        if parts.is_empty() {
            return ids;
        }
        ids.extend(parts);
    }
}

fn search(_: &[PathBuf], ask: &Ask) -> Outcome {
    let Some(state) = crate::book::shown() else { return Outcome::default() };
    let now = crate::settings::now();
    let here = FRONT.lock().unwrap_or_else(|e| e.into_inner()).clone().filter(|_| ask.scope == Scope::Here);
    let query = Query { text: ask.words.clone(), include_completed: true, include_trashed: here == Some(Spot::List(lists::SmartList::Trash)), ..Query::default() };
    if query.is_empty() {
        return Outcome::default();
    }
    let here = here.map(|spot| within(&spot, &state, &now));
    let mut outcome = Outcome::default();
    for task in query.run(&state, &now) {
        if here.as_ref().is_some_and(|here| !here.contains(&task.id)) || ask.case && !task.title.contains(ask.words.trim()) {
            continue;
        }
        outcome.hits += 1;
        if outcome.hits > MOST {
            outcome.cut = true;
            break;
        }
        let path = Spot::of(task, &state, &now).path();
        let hit = Hit {
            line: outcome.hits,
            text: task.title.clone(),
            ranges: ranges(&task.title, &ask.words),
            marks: Vec::new(),
            lead: Some(dotts_shell::search::shown::Lead::Task(!task.is_open())),
            before: None,
            after: None,
            anchor: Some(task.id.clone()),
        };
        match outcome.files.iter_mut().find(|found| found.path == path) {
            Some(found) => found.hits.push(hit),
            None => {
                let place = spot::place(&path).unwrap_or_default();
                outcome.files.push(Found { path, name: place.name, folder: String::new(), hits: vec![hit], more: 0, modified: None, created: None, icon: place.emoji, excerpt: String::new(), pictures: Vec::new() });
            }
        }
    }
    outcome
}

/// Where the words are in the title, as far as they are there whole.
pub fn ranges(title: &str, words: &str) -> Vec<std::ops::Range<usize>> {
    let lower = title.to_lowercase();
    if lower.len() != title.len() {
        return Vec::new();
    }
    let mut ranges: Vec<_> = words.to_lowercase().split_whitespace().filter_map(|word| lower.find(word).map(|at| at..at + word.len())).collect();
    ranges.sort_by_key(|range| range.start);
    ranges.dedup_by(|next, kept| next.start < kept.end);
    ranges
}
