//! The to-dos in memory with their database behind them. The window reads
//! [`Library::state`] and changes things only through here, so what is on
//! screen is what is kept.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use crate::hlc::now_ms;
use crate::model::*;
use crate::ordering::relabel;
use crate::query::Query;
use crate::record::Store;
use crate::{Result, sample};

pub struct Library {
    pub store: Store,
    /// Shared so that a search can read it off the window's thread.
    state: Arc<State>,
    /// The to-dos with notes.
    noted: HashSet<String>,
}

/// Where a to-do sits in a project after a drag.
pub struct Placed<'a> {
    pub id: &'a str,
    pub heading: Option<&'a str>,
    pub parent: Option<&'a str>,
}

fn new_id(kind: &str) -> String {
    format!("{kind}_{}", crate::random_hex())
}

/// Now, as the times in the database are written.
fn now() -> f64 {
    now_ms() as f64
}

impl Library {
    pub fn open(path: &Path) -> Result<Self> {
        Self::with(Store::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::with(Store::in_memory()?)
    }

    pub fn from_image(image: &[u8]) -> Result<Self> {
        Self::with(Store::from_image(image)?)
    }

    fn with(store: Store) -> Result<Self> {
        let mut library = Library { store, state: Arc::default(), noted: HashSet::new() };
        library.reload()?;
        Ok(library)
    }

    /// Read again from the database (after a sync).
    pub fn reload(&mut self) -> Result<()> {
        let mut state = self.store.state()?;
        state.views.sort_by(|a, b| a.order.unwrap_or(0.0).total_cmp(&b.order.unwrap_or(0.0)));
        self.state = Arc::new(state);
        self.noted = self.store.noted()?.into_iter().collect();
        Ok(())
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn shared(&self) -> Arc<State> {
        self.state.clone()
    }

    fn edit(&mut self) -> &mut State {
        Arc::make_mut(&mut self.state)
    }

    pub fn is_empty(&self) -> bool {
        *self.state == State::default()
    }

    /// The example to-dos. Every device makes the same ones, so two that
    /// did become one when they are synced.
    pub fn add_samples(&mut self, today: &str) -> Result<()> {
        let sample = sample::build(today, now());
        self.put_samples(sample, true)
    }

    /// The example to-dos asked for: as they were at first, whatever was
    /// done to them since, here or elsewhere.
    pub fn bring_samples_back(&mut self, today: &str) -> Result<()> {
        self.put_samples(sample::build(today, now()), false)
    }

    fn put_samples(&mut self, sample: sample::Sample, at_first: bool) -> Result<()> {
        // Older than anything anyone does, so that no device's examples ever
        // take the place of what was made of them on another.
        let put = |store: &mut Store| -> Result<()> {
            store.put_all(&sample.state.areas)?;
            store.put_all(&sample.state.projects)?;
            store.put_all(&sample.state.headings)?;
            store.put_all(&sample.state.tasks)?;
            sample.state.tags.iter().try_for_each(|tag| store.set_tag(tag, true).map(|_| ()))
        };
        if at_first { self.store.long_ago(put)? } else { put(&mut self.store)? }
        for (task, note) in &sample.notes {
            self.store.set_note(task, note)?;
        }
        self.reload()
    }

    /// All there is, for good, here and wherever it is synced to.
    pub fn delete_everything(&mut self) -> Result<()> {
        let state = self.shared();
        fn ids<E: Entity>(list: &[E]) -> Vec<&str> {
            list.iter().map(Entity::id).collect()
        }
        for (kind, ids) in [(Task::KIND, ids(&state.tasks)), (Heading::KIND, ids(&state.headings)), (Project::KIND, ids(&state.projects)), (Area::KIND, ids(&state.areas)), (CustomView::KIND, ids(&state.views))] {
            self.store.delete(kind, &ids)?;
        }
        for tag in &state.tags {
            self.store.set_tag(tag, false)?;
        }
        self.reload()
    }

    // ---- to-dos

    pub fn task(&self, id: &str) -> Option<&Task> {
        self.state.tasks.iter().find(|t| t.id == id)
    }

    /// A new to-do, last in its list, with what `fill` puts in it.
    pub fn add_task(&mut self, fill: impl FnOnce(&mut Task)) -> Result<String> {
        let mut task = Task { id: new_id("t"), created_at: now(), order: Some(last(self.state.tasks.iter().map(|t| t.order))), ..Task::default() };
        fill(&mut task);
        self.store.put(&task)?;
        let id = task.id.clone();
        self.edit().tasks.push(task);
        Ok(id)
    }

    pub fn edit_task(&mut self, id: &str, edit: impl FnOnce(&mut Task)) -> Result<()> {
        edit_in(&mut Arc::make_mut(&mut self.state).tasks, &mut self.store, id, edit)
    }

    /// Done, or not done after all.
    pub fn toggle_task(&mut self, id: &str) -> Result<()> {
        let open = self.task(id).is_some_and(Task::is_open);
        self.set_status(id, if open { Status::Completed } else { Status::Open })
    }

    pub fn set_status(&mut self, id: &str, status: Status) -> Result<()> {
        self.edit_task(id, |t| {
            t.status = status;
            t.completed_at = t.is_logged().then(now);
        })
    }

    /// What is in the Trash gone for good.
    pub fn empty_trash(&mut self) -> Result<()> {
        let ids: Vec<&str> = self.state.tasks.iter().filter(|t| t.is_trashed()).map(|t| t.id.as_str()).collect();
        self.store.delete(Task::KIND, &ids)?;
        self.edit().tasks.retain(|t| !t.is_trashed());
        Ok(())
    }

    /// `ids` is a list as it now looks, after a drag in it.
    pub fn reorder_tasks(&mut self, ids: &[&str]) -> Result<()> {
        reorder(&mut Arc::make_mut(&mut self.state).tasks, &mut self.store, ids, |t| &mut t.order)
    }

    pub fn reorder_projects(&mut self, ids: &[&str]) -> Result<()> {
        reorder(&mut Arc::make_mut(&mut self.state).projects, &mut self.store, ids, |p| &mut p.order)
    }

    pub fn reorder_views(&mut self, ids: &[&str]) -> Result<()> {
        reorder(&mut Arc::make_mut(&mut self.state).views, &mut self.store, ids, |v| &mut v.order)?;
        self.edit().views.sort_by(|a, b| a.order.unwrap_or(0.0).total_cmp(&b.order.unwrap_or(0.0)));
        Ok(())
    }

    /// A project as it now looks: its to-dos top to bottom, each with its
    /// section and what it is a part of, and its sections in order.
    pub fn lay_out_project(&mut self, tasks: &[Placed], headings: &[&str]) -> Result<()> {
        for placed in tasks {
            let same = self.task(placed.id).is_none_or(|t| t.heading_id.as_deref() == placed.heading && t.parent_id.as_deref() == placed.parent);
            if !same {
                self.edit_task(placed.id, |t| (t.heading_id, t.parent_id) = (placed.heading.map(Into::into), placed.parent.map(Into::into)))?;
            }
        }
        self.reorder_tasks(&tasks.iter().map(|p| p.id).collect::<Vec<_>>())?;
        reorder(&mut Arc::make_mut(&mut self.state).headings, &mut self.store, headings, |h| &mut h.order)
    }

    // ---- a to-do's checklist and notes

    pub fn add_check(&mut self, task: &str, title: &str) -> Result<()> {
        self.edit_task(task, |t| t.checklist.push(Check { id: new_id("chk"), title: title.into(), done: false }))
    }

    pub fn toggle_check(&mut self, task: &str, check: &str) -> Result<()> {
        self.edit_task(task, |t| t.checklist.iter_mut().filter(|c| c.id == check).for_each(|c| c.done = !c.done))
    }

    pub fn rename_check(&mut self, task: &str, check: &str, title: &str) -> Result<()> {
        self.edit_task(task, |t| t.checklist.iter_mut().filter(|c| c.id == check).for_each(|c| c.title = title.into()))
    }

    pub fn delete_check(&mut self, task: &str, check: &str) -> Result<()> {
        self.edit_task(task, |t| t.checklist.retain(|c| c.id != check))
    }

    pub fn has_note(&self, task: &str) -> bool {
        self.noted.contains(task)
    }

    pub fn note(&self, task: &str) -> Result<String> {
        self.store.note(task)
    }

    pub fn set_note(&mut self, task: &str, text: &str) -> Result<()> {
        self.store.set_note(task, text)?;
        if text.trim().is_empty() {
            self.noted.remove(task);
        } else {
            self.noted.insert(task.into());
        }
        Ok(())
    }

    /// A note as it is, for [`Library::edit_note`] to begin from.
    pub fn note_base(&self, task: &str) -> Result<Vec<u8>> {
        self.store.doc_since(&crate::notes::scope(task), &[])
    }

    /// [`Library::set_note`] by someone who began from `base`; gives the
    /// note with what others wrote meanwhile in it.
    pub fn edit_note(&mut self, task: &str, base: &[u8], text: &str) -> Result<String> {
        let text = self.store.edit_note(task, base, text)?;
        if text.trim().is_empty() {
            self.noted.remove(task);
        } else {
            self.noted.insert(task.into());
        }
        Ok(text)
    }

    // ---- projects, sections, areas

    pub fn project(&self, id: &str) -> Option<&Project> {
        self.state.projects.iter().find(|p| p.id == id)
    }

    pub fn add_project(&mut self, name: &str, area: Option<&str>, color: &str) -> Result<String> {
        let project = Project { id: new_id("proj"), name: name.into(), area_id: area.map(Into::into), color: color.into(), created_at: now(), order: Some(last(self.state.projects.iter().map(|p| p.order))), ..Project::default() };
        self.store.put(&project)?;
        let id = project.id.clone();
        self.edit().projects.push(project);
        Ok(id)
    }

    pub fn edit_project(&mut self, id: &str, edit: impl FnOnce(&mut Project)) -> Result<()> {
        edit_in(&mut Arc::make_mut(&mut self.state).projects, &mut self.store, id, edit)
    }

    /// The project and its sections gone; its to-dos stay, in its area or
    /// the Inbox.
    pub fn delete_project(&mut self, id: &str) -> Result<()> {
        edit_where(&mut Arc::make_mut(&mut self.state).tasks, &mut self.store, |t| t.project_id.as_deref() == Some(id), |t| (t.project_id, t.heading_id) = (None, None))?;
        let headings: Vec<&str> = self.state.headings.iter().filter(|h| h.project_id.as_deref() == Some(id)).map(|h| h.id.as_str()).collect();
        self.store.delete(Heading::KIND, &headings)?;
        self.edit().headings.retain(|h| h.project_id.as_deref() != Some(id));
        self.store.delete(Project::KIND, &[id])?;
        self.edit().projects.retain(|p| p.id != id);
        Ok(())
    }

    /// A project's sections, in order.
    pub fn headings(&self, project: &str) -> Vec<&Heading> {
        let mut headings: Vec<&Heading> = self.state.headings.iter().filter(|h| h.project_id.as_deref() == Some(project)).collect();
        headings.sort_by(|a, b| a.order.unwrap_or(0.0).total_cmp(&b.order.unwrap_or(0.0)));
        headings
    }

    pub fn add_heading(&mut self, project: &str, title: &str) -> Result<String> {
        let heading = Heading { id: new_id("head"), project_id: Some(project.into()), title: title.into(), order: Some(last(self.state.headings.iter().map(|h| h.order))), ..Heading::default() };
        self.store.put(&heading)?;
        let id = heading.id.clone();
        self.edit().headings.push(heading);
        Ok(id)
    }

    pub fn edit_heading(&mut self, id: &str, edit: impl FnOnce(&mut Heading)) -> Result<()> {
        edit_in(&mut Arc::make_mut(&mut self.state).headings, &mut self.store, id, edit)
    }

    /// The section gone, its to-dos left in the project.
    pub fn delete_heading(&mut self, id: &str) -> Result<()> {
        edit_where(&mut Arc::make_mut(&mut self.state).tasks, &mut self.store, |t| t.heading_id.as_deref() == Some(id), |t| t.heading_id = None)?;
        self.store.delete(Heading::KIND, &[id])?;
        self.edit().headings.retain(|h| h.id != id);
        Ok(())
    }

    pub fn area(&self, id: &str) -> Option<&Area> {
        self.state.areas.iter().find(|a| a.id == id)
    }

    pub fn add_area(&mut self, name: &str, color: &str) -> Result<String> {
        let area = Area { id: new_id("area"), name: name.into(), color: color.into(), ..Area::default() };
        self.store.put(&area)?;
        let id = area.id.clone();
        self.edit().areas.push(area);
        Ok(id)
    }

    pub fn edit_area(&mut self, id: &str, edit: impl FnOnce(&mut Area)) -> Result<()> {
        edit_in(&mut Arc::make_mut(&mut self.state).areas, &mut self.store, id, edit)
    }

    /// The area gone; what was in it stays, in no area.
    pub fn delete_area(&mut self, id: &str) -> Result<()> {
        edit_where(&mut Arc::make_mut(&mut self.state).projects, &mut self.store, |p| p.area_id.as_deref() == Some(id), |p| p.area_id = None)?;
        edit_where(&mut Arc::make_mut(&mut self.state).tasks, &mut self.store, |t| t.area_id.as_deref() == Some(id), |t| t.area_id = None)?;
        self.store.delete(Area::KIND, &[id])?;
        self.edit().areas.retain(|a| a.id != id);
        Ok(())
    }

    // ---- tags and saved views

    pub fn add_tag(&mut self, tag: &str) -> Result<()> {
        if !self.state.tags.iter().any(|t| t == tag) {
            self.store.set_tag(tag, true)?;
            self.edit().tags.push(tag.into());
        }
        Ok(())
    }

    pub fn view(&self, id: &str) -> Option<&CustomView> {
        self.state.views.iter().find(|v| v.id == id)
    }

    pub fn add_view(&mut self, name: &str, icon: &str, color: &str, query: Query) -> Result<String> {
        let view = CustomView { id: new_id("view"), name: name.into(), icon: icon.into(), color: color.into(), query, order: Some(now()), ..CustomView::default() };
        self.store.put(&view)?;
        let id = view.id.clone();
        self.edit().views.push(view);
        Ok(id)
    }

    pub fn edit_view(&mut self, id: &str, edit: impl FnOnce(&mut CustomView)) -> Result<()> {
        edit_in(&mut Arc::make_mut(&mut self.state).views, &mut self.store, id, edit)
    }

    pub fn delete_view(&mut self, id: &str) -> Result<()> {
        self.store.delete(CustomView::KIND, &[id])?;
        self.edit().views.retain(|v| v.id != id);
        Ok(())
    }
}

/// The place after all of `orders`: the time, unless two came in the same
/// millisecond or the clock went back.
fn last(orders: impl Iterator<Item = Option<f64>>) -> f64 {
    orders.flatten().fold(now(), |last, order| last.max(order + 1.))
}

/// Kept first, shown second: a write that fails leaves the window with what
/// is really there.
fn edit_in<E: Entity>(list: &mut [E], store: &mut Store, id: &str, edit: impl FnOnce(&mut E)) -> Result<()> {
    let Some(entity) = list.iter_mut().find(|e| e.id() == id) else {
        return Ok(());
    };
    let mut edited = entity.clone();
    edit(&mut edited);
    store.put(&edited)?;
    *entity = edited;
    Ok(())
}

fn edit_where<E: Entity>(list: &mut [E], store: &mut Store, which: impl Fn(&E) -> bool, edit: impl Fn(&mut E)) -> Result<()> {
    let places: Vec<usize> = list.iter().enumerate().filter(|(_, e)| which(e)).map(|(i, _)| i).collect();
    let mut edited: Vec<E> = places.iter().map(|i| list[*i].clone()).collect();
    edited.iter_mut().for_each(edit);
    store.put_all(&edited)?;
    for (place, entity) in places.into_iter().zip(edited) {
        list[place] = entity;
    }
    Ok(())
}

fn reorder<E: Entity>(list: &mut [E], store: &mut Store, ids: &[&str], order: impl Fn(&mut E) -> &mut Option<f64>) -> Result<()> {
    let places: std::collections::HashMap<String, usize> = list.iter().enumerate().map(|(i, e)| (e.id().to_string(), i)).collect();
    let items: Vec<(&str, Option<f64>)> = ids.iter().filter_map(|id| Some((*id, *order(&mut list[*places.get(*id)?])))).collect();
    let changes = relabel(&items);
    let mut moved = Vec::with_capacity(changes.len());
    for (id, key) in &changes {
        let mut entity = list[places[*id]].clone();
        *order(&mut entity) = Some(*key);
        moved.push(entity);
    }
    store.put_all(&moved)?;
    for entity in moved {
        let place = places[entity.id()];
        list[place] = entity;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dates::Now;
    use crate::lists::{self, SmartList};

    /// The window's copy and the database say the same.
    fn assert_kept(library: &Library) {
        let sorted = |state: &State| {
            let mut state = state.clone();
            state.tasks.iter_mut().for_each(|t| {
                t.tags.sort();
                t.other.clear();
            });
            state.tasks.sort_by(|a, b| a.id.cmp(&b.id));
            state.projects.sort_by(|a, b| a.id.cmp(&b.id));
            state.areas.sort_by(|a, b| a.id.cmp(&b.id));
            state.headings.sort_by(|a, b| a.id.cmp(&b.id));
            state.tags.sort();
            state
        };
        assert_eq!(sorted(library.state()), sorted(&library.store.state().unwrap()));
    }

    #[test]
    fn deleting_a_project_leaves_its_to_dos_in_its_area() {
        let mut library = Library::in_memory().unwrap();
        let area = library.add_area("Work", "#2b6fff").unwrap();
        let project = library.add_project("Launch", Some(&area), "#2b6fff").unwrap();
        let heading = library.add_heading(&project, "Design").unwrap();
        let task = library.add_task(|t| (t.title, t.project_id, t.area_id, t.heading_id) = ("A".into(), Some(project.clone()), Some(area.clone()), Some(heading.clone()))).unwrap();
        library.delete_project(&project).unwrap();
        assert_eq!(lists::in_area(library.state(), &area)[0].id, task);
        assert!(library.state().headings.is_empty());
        library.delete_area(&area).unwrap();
        assert_eq!(library.task(&task).unwrap().area_id, None);
        assert_kept(&library);
    }

    #[test]
    fn done_is_logged_and_undone_is_open_again() {
        let mut library = Library::in_memory().unwrap();
        let id = library.add_task(|t| t.title = "A".into()).unwrap();
        library.toggle_task(&id).unwrap();
        assert!(library.task(&id).unwrap().completed_at.is_some());
        library.toggle_task(&id).unwrap();
        assert_eq!((library.task(&id).unwrap().status, library.task(&id).unwrap().completed_at), (Status::Open, None));
        library.set_status(&id, Status::Trashed).unwrap();
        assert_kept(&library);
        library.empty_trash().unwrap();
        assert!(library.state().tasks.is_empty());
        assert_kept(&library);
    }

    #[test]
    fn a_drag_writes_only_what_moved() {
        let mut library = Library::in_memory().unwrap();
        let ids: Vec<String> = (0..4).map(|i| library.add_task(|t| t.order = Some(f64::from(i))).unwrap()).collect();
        let numbers: Vec<i64> = library.store.pending(10_000).unwrap().into_iter().map(|(n, _)| n).collect();
        library.store.mark_synced(&numbers).unwrap();
        library.reorder_tasks(&[&ids[0], &ids[3], &ids[1], &ids[2]]).unwrap();
        let shown: Vec<&str> = lists::of(SmartList::Inbox, library.state(), &Now::local()).iter().map(|t| t.id.as_str()).collect();
        assert_eq!(shown, [&ids[0], &ids[3], &ids[1], &ids[2]]);
        assert!(library.store.pending(100).unwrap().iter().all(|(_, op)| op.field == "order"));
        assert_kept(&library);
    }

    #[test]
    fn the_samples_are_the_same_on_every_device() {
        let (mut a, mut b) = (Library::in_memory().unwrap(), Library::in_memory().unwrap());
        a.add_samples("2026-12-26").unwrap();
        b.add_samples("2026-12-26").unwrap();
        let ops: Vec<_> = a.store.pending(1_000_000).unwrap().into_iter().map(|(_, op)| op).collect();
        let count = b.state().tasks.len();
        assert!(count > 2000);
        b.store.apply_remote(&ops).unwrap();
        b.reload().unwrap();
        assert_eq!(b.state().tasks.len(), count);
        assert!(b.has_note("seed-task-1"));
        assert_kept(&b);
    }

    #[test]
    fn what_is_added_at_once_keeps_its_order() {
        let mut library = Library::in_memory().unwrap();
        let ids: Vec<String> = (0..50).map(|_| library.add_task(|_| {}).unwrap()).collect();
        library.reload().unwrap();
        let mut tasks: Vec<_> = library.state().tasks.iter().collect();
        tasks.sort_by(|a, b| crate::lists::by_order(a, b));
        assert_eq!(tasks.iter().map(|t| &t.id).collect::<Vec<_>>(), ids.iter().collect::<Vec<_>>());
    }
}
