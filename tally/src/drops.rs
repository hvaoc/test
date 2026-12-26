//! Where a to-do dragged in a list lands: between which rows, and as a part
//! of what.

use tally_core::dates::Now;
use tally_core::lists::{SmartList, is_due, parts};
use tally_core::model::{State, Status, Task, when};
use tally_core::Library;

use crate::rows::{Row, Section};
use crate::spot::Spot;

#[derive(Clone, Debug, PartialEq)]
pub struct Landing {
    /// The row it goes before; as many as there are, for the end.
    pub before: usize,
    pub depth: usize,
    pub parent: Option<String>,
    /// The row of the section it is in, when that has a name.
    pub section: Option<usize>,
    /// It and those beside it, as they then stand.
    pub order: Vec<String>,
}

/// Whether the order of `spot` is the person's own.
pub fn by_hand(spot: &Spot) -> bool {
    matches!(spot, Spot::Project(_) | Spot::List(SmartList::Inbox | SmartList::Today | SmartList::Anytime | SmartList::Someday))
}

/// `dragged`, with its parts, let go of before the row `gap`, drawn as deep
/// as `wanted`. It is only as deep as the rows about it allow.
pub fn landing(rows: &[Row], dragged: &str, gap: usize, wanted: isize) -> Option<Landing> {
    let depth_of = |at: usize| if let Row::Task { depth, .. } = &rows[at] { Some(*depth) } else { None };
    let id_of = |at: usize| if let Row::Task { id, .. } = &rows[at] { Some(id) } else { None };
    let start = (0..rows.len()).find(|at| id_of(*at).is_some_and(|id| id == dragged))?;
    let own = depth_of(start)?;
    let end = (start + 1..rows.len()).find(|at| depth_of(*at).is_none_or(|depth| depth <= own)).unwrap_or(rows.len());
    // Anywhere in itself is where it is.
    let gap = if (start..=end).contains(&gap) { start } else { gap.min(rows.len()) };
    // Under a section's "more" is the end of what it shows.
    let gap = if gap > 0 && matches!(rows[gap - 1], Row::More { .. }) { gap - 1 } else { gap };
    let others = |at: &usize| !(start..end).contains(at);
    let above: Vec<usize> = (0..gap).filter(others).rev().collect();
    let below: Vec<usize> = (gap..rows.len()).filter(others).collect();
    let deepest = above.first().and_then(|at| depth_of(*at)).map_or(0, |depth| depth + 1);
    // Those below keep what they are parts of.
    let least = below.first().and_then(|at| depth_of(*at)).unwrap_or(0).min(deepest);
    let depth = wanted.clamp(least as isize, deepest as isize) as usize;
    let section = above.iter().copied().find(|at| matches!(rows[*at], Row::Section(_)));
    let beside = |list: &[usize]| -> Vec<String> { list.iter().map_while(|at| depth_of(*at).filter(|d| *d >= depth).map(|d| (*at, d))).filter(|(_, d)| *d == depth).filter_map(|(at, _)| id_of(at).cloned()).collect() };
    let parent = depth.checked_sub(1).and_then(|over| above.iter().find(|at| depth_of(**at) == Some(over))).and_then(|at| id_of(*at).cloned());
    let mut order = beside(&above);
    order.reverse();
    order.push(dragged.into());
    order.extend(beside(&below));
    Some(Landing { before: gap, depth, parent, section, order })
}

/// Make it so.
pub fn land(library: &mut Library, spot: &Spot, dragged: &str, landing: &Landing, section: Option<&Section>, now: &Now) -> tally_core::Result<()> {
    let Some(task) = library.task(dragged).cloned() else { return Ok(()) };
    let mut order = landing.order.clone();
    let mut filed = task.clone();
    filed.parent_id = landing.parent.clone();
    if let Some(parent) = landing.parent.as_deref().and_then(|id| library.task(id)) {
        (filed.project_id, filed.area_id, filed.heading_id) = (parent.project_id.clone(), parent.area_id.clone(), parent.heading_id.clone());
        // Those not shown too, when it is folded; it goes after them.
        let known: Vec<String> = parts(library.state(), &parent.id).into_iter().map(|t| t.id.clone()).filter(|id| id != dragged).collect();
        if order.len() == 1 {
            order.splice(0..0, known);
        }
    } else {
        match spot {
            Spot::Project(_) => filed.heading_id = section.and_then(|s| s.heading.clone()),
            Spot::List(SmartList::Today) if section.is_some() => filed.when = Some(when::EVENING.into()),
            Spot::List(SmartList::Today) if filed.when.as_deref() == Some(when::EVENING) || !is_due(&filed, now) => filed.when = Some(when::TODAY.into()),
            // What was a part, and is not now, stays in the list it is in.
            Spot::List(SmartList::Someday) => filed.when = Some(when::SOMEDAY.into()),
            Spot::List(SmartList::Inbox) if task.parent_id.is_some() => (filed.project_id, filed.area_id, filed.heading_id, filed.when) = (None, None, None, None),
            _ => {}
        }
    }
    let place = |t: &Task| (t.project_id.clone(), t.area_id.clone(), t.heading_id.clone());
    if filed != task {
        library.edit_task(dragged, |t| *t = filed.clone())?;
    }
    if place(&filed) != place(&task) {
        for id in under(library.state(), dragged) {
            library.edit_task(&id, |t| (t.project_id, t.area_id, t.heading_id) = place(&filed))?;
        }
    }
    library.reorder_tasks(&order.iter().map(String::as_str).collect::<Vec<_>>())?;
    Ok(())
}

/// `id` let go of on `spot` in the lists: whether that means anything, and
/// what it then becomes.
pub fn takes(spot: &Spot) -> bool {
    !matches!(spot, Spot::List(SmartList::Overdue) | Spot::View(_))
}

pub fn put(library: &mut Library, id: &str, spot: &Spot, now: &Now) -> tally_core::Result<()> {
    let Some(task) = library.task(id).cloned() else { return Ok(()) };
    match spot {
        Spot::List(SmartList::Logbook) => return if task.is_open() { library.set_status(id, Status::Completed) } else { Ok(()) },
        Spot::List(SmartList::Trash) => return library.set_status(id, Status::Trashed),
        _ if !takes(spot) => return Ok(()),
        _ if task.is_trashed() => library.set_status(id, Status::Open)?,
        _ => {}
    }
    let place = match spot {
        Spot::List(SmartList::Inbox) => (None, None),
        Spot::Project(project) => (Some(project.clone()), library.project(project).and_then(|p| p.area_id.clone())),
        Spot::Area(area) => (None, Some(area.clone())),
        _ => {
            let day = match spot {
                Spot::List(SmartList::Today) => Some(when::TODAY.into()),
                Spot::List(SmartList::Upcoming) => Some(tally_core::dates::add_days(&now.today, 1)),
                Spot::List(SmartList::Someday) => Some(when::SOMEDAY.into()),
                _ => None,
            };
            return library.edit_task(id, |t| crate::menus::set_when(t, day));
        }
    };
    if (&task.project_id, &task.area_id) == (&place.0, &place.1) && task.parent_id.is_none() && !matches!(spot, Spot::List(_)) {
        return Ok(());
    }
    library.edit_task(id, |t| {
        (t.project_id, t.area_id) = place.clone();
        (t.heading_id, t.parent_id) = (None, None);
        if matches!(spot, Spot::List(_)) {
            crate::menus::set_when(t, None);
        }
    })?;
    for part in under(library.state(), id) {
        library.edit_task(&part, |t| {
            (t.project_id, t.area_id) = place.clone();
            t.heading_id = None;
        })?;
    }
    Ok(())
}

/// `ids` with `held` let go of on `on`: in its place, those between moved
/// up or down. One from elsewhere goes before it.
pub fn placed(ids: &[String], held: &str, on: &str) -> Vec<String> {
    let at = ids.iter().position(|id| id == on).unwrap_or(ids.len());
    let mut ids: Vec<String> = ids.iter().filter(|id| *id != held).cloned().collect();
    ids.insert(at.min(ids.len()), held.into());
    ids
}

/// Its parts, and theirs.
fn under(state: &State, id: &str) -> Vec<String> {
    let mut found = vec![id.to_string()];
    let mut at = 0;
    while at < found.len() {
        for part in parts(state, &found[at]) {
            if !found.contains(&part.id) {
                found.push(part.id.clone());
            }
        }
        at += 1;
    }
    found.split_off(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_takes_the_place_of_another() {
        let ids = ["a", "b", "c"].map(String::from);
        assert_eq!(placed(&ids, "a", "c").concat(), "bca");
        assert_eq!(placed(&ids, "c", "a").concat(), "cab");
        assert_eq!(placed(&ids, "x", "b").concat(), "axbc");
        assert_eq!(placed(&ids, "b", "b").concat(), "abc");
        assert_eq!(placed(&ids, "x", "gone").concat(), "abcx");
    }

    #[test]
    fn let_go_of_on_a_list_it_is_of_that_list() {
        let now = Now { today: "2026-12-26".into(), minutes: 0 };
        let mut library = Library::in_memory().unwrap();
        let area = library.add_area("Home", "").unwrap();
        let project = library.add_project("Shed", Some(&area), "").unwrap();
        let whole = library.add_task(|t| t.title = "whole".into()).unwrap();
        let part = library.add_task(|t| t.parent_id = Some(whole.clone())).unwrap();
        put(&mut library, &whole, &Spot::Project(project.clone()), &now).unwrap();
        for id in [&whole, &part] {
            let task = library.task(id).unwrap();
            assert_eq!((task.project_id.as_ref(), task.area_id.as_ref()), (Some(&project), Some(&area)));
        }
        let when = |library: &Library| library.task(&whole).unwrap().when.clone();
        for (list, day) in [(SmartList::Today, Some("today")), (SmartList::Upcoming, Some("2026-12-27")), (SmartList::Someday, Some("someday")), (SmartList::Anytime, None)] {
            put(&mut library, &whole, &Spot::List(list), &now).unwrap();
            assert_eq!(when(&library).as_deref(), day);
        }
        put(&mut library, &whole, &Spot::List(SmartList::Trash), &now).unwrap();
        assert!(library.task(&whole).unwrap().is_trashed());
        put(&mut library, &whole, &Spot::List(SmartList::Inbox), &now).unwrap();
        let task = library.task(&whole).unwrap();
        assert!(task.is_open() && task.project_id.is_none() && task.area_id.is_none());
        assert_eq!(library.task(&part).unwrap().parent_id.as_ref(), Some(&whole));
        put(&mut library, &whole, &Spot::List(SmartList::Logbook), &now).unwrap();
        assert!(library.task(&whole).unwrap().is_logged());
    }

    fn row(id: &str, depth: usize) -> Row {
        Row::Task { id: id.into(), depth, folded: None }
    }

    /// a, b (b1, b2), a section, c.
    fn rows() -> Vec<Row> {
        vec![row("a", 0), row("b", 0), row("b1", 1), row("b2", 1), Row::Section(Section::default()), row("c", 0)]
    }

    fn at(dragged: &str, gap: usize, wanted: isize) -> (usize, Option<String>, Option<usize>, String) {
        let l = landing(&rows(), dragged, gap, wanted).unwrap();
        (l.depth, l.parent, l.section, l.order.join(" "))
    }

    #[test]
    fn it_lands_beside_its_new_neighbours() {
        assert_eq!(at("c", 0, 0), (0, None, None, "c a b".into()));
        assert_eq!(at("a", 6, 0), (0, None, Some(4), "c a".into()));
        assert_eq!(at("a", 5, 3), (0, None, Some(4), "a c".into()), "nothing is a part of a section");
    }

    #[test]
    fn it_is_as_deep_as_it_is_drawn_where_that_can_be() {
        assert_eq!(at("c", 4, 0), (0, None, None, "a b c".into()));
        assert_eq!(at("c", 4, 1), (1, Some("b".into()), None, "b1 b2 c".into()));
        assert_eq!(at("c", 4, 9), (2, Some("b2".into()), None, "c".into()));
        assert_eq!(at("c", 3, 0), (1, Some("b".into()), None, "b1 c b2".into()), "b2 stays b's");
        // Where it is, but in or out.
        assert_eq!(at("b", 2, 1), (1, Some("a".into()), None, "b".into()));
        assert_eq!(at("b2", 4, 0), (0, None, None, "a b b2".into()));
    }

    #[test]
    fn landing_in_the_evening_or_under_another_changes_what_it_must() {
        let mut library = Library::in_memory().unwrap();
        let now = Now { today: "2026-12-26".into(), minutes: 600 };
        let project = library.add_project("Shed", None, "").unwrap();
        let whole = library.add_task(|t| (t.title, t.project_id) = ("whole".into(), Some(project.clone()))).unwrap();
        let it = library.add_task(|t| (t.title, t.when) = ("it".into(), Some(when::TODAY.into()))).unwrap();
        let part = library.add_task(|t| (t.title, t.parent_id) = ("part".into(), Some(it.clone()))).unwrap();
        let today = Spot::List(SmartList::Today);
        let to = |parent: Option<&String>| Landing { before: 0, depth: 0, parent: parent.cloned(), section: None, order: vec![it.clone()] };
        land(&mut library, &today, &it, &to(None), Some(&Section::default()), &now).unwrap();
        assert_eq!(library.task(&it).unwrap().when.as_deref(), Some(when::EVENING));
        land(&mut library, &today, &it, &to(None), None, &now).unwrap();
        assert_eq!(library.task(&it).unwrap().when.as_deref(), Some(when::TODAY));
        land(&mut library, &today, &it, &to(Some(&whole)), None, &now).unwrap();
        assert_eq!(library.task(&it).unwrap().parent_id.as_ref(), Some(&whole));
        assert_eq!(library.task(&part).unwrap().project_id.as_ref(), Some(&project), "its parts go with it");
    }

    #[test]
    fn it_never_lands_in_itself() {
        for gap in 1..=4 {
            assert_eq!(at("b", gap, 0), (0, None, None, "a b".into()));
        }
    }
}
