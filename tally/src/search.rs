//! Search over the to-dos, in the shell's dialog: what is found, by the list
//! it is in.

use std::path::PathBuf;

use dotts_shell::search::{Ask, Config, Found, Hit, Outcome};
use tally_core::query::Query;

use crate::spot::{self, Spot};

const MOST: usize = 200;

pub fn register() {
    dotts_shell::search::configure(Config { one: "list", many: "lists", icon: "list-todo", list_icon: "list-todo", actions: &[], ..Config::DEFAULT });
    dotts_shell::search::set_engine(search);
}

fn search(_: &[PathBuf], ask: &Ask) -> Outcome {
    let Some(state) = crate::book::shown() else { return Outcome::default() };
    let now = crate::settings::now();
    let query = Query { text: ask.words.clone(), include_completed: true, ..Query::default() };
    if query.is_empty() {
        return Outcome::default();
    }
    let mut outcome = Outcome::default();
    for task in query.run(&state, &now) {
        if ask.case && !task.title.contains(ask.words.trim()) {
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
fn ranges(title: &str, words: &str) -> Vec<std::ops::Range<usize>> {
    let lower = title.to_lowercase();
    if lower.len() != title.len() {
        return Vec::new();
    }
    let mut ranges: Vec<_> = words.to_lowercase().split_whitespace().filter_map(|word| lower.find(word).map(|at| at..at + word.len())).collect();
    ranges.sort_by_key(|range| range.start);
    ranges.dedup_by(|next, kept| next.start < kept.end);
    ranges
}
