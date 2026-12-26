//! The Go engine's own tests (`things3-clone/desktop/core/record`), asked of
//! this one.

use serde_json::{Value, json};
use tally_core::Library;
use tally_core::record::{Cond, Filter, Op, Store};
use tally_core::{Priority, Project, Task};

fn store() -> Store {
    Store::in_memory().unwrap()
}

fn add(store: &mut Store, id: &str, edit: impl FnOnce(&mut Task)) {
    let mut task = Task { id: id.into(), title: id.into(), ..Task::default() };
    edit(&mut task);
    store.put(&task).unwrap();
}

/// What `from` has not sent, given to `to`.
fn pull(from: &mut Store, to: &mut Store) {
    let (numbers, ops): (Vec<i64>, Vec<Op>) = from.pending(100_000).unwrap().into_iter().unzip();
    to.apply_remote(&ops).unwrap();
    from.mark_synced(&numbers).unwrap();
}

fn titles(store: &Store) -> Vec<String> {
    store.tasks(&Filter::default()).unwrap().into_iter().map(|r| r.title).collect()
}

fn only(field: &'static str, op: &'static str, values: &[Value]) -> Filter {
    Filter { conditions: vec![Cond { field, op, values: values.to_vec() }], ..Filter::default() }
}

#[test]
fn what_is_put_comes_back() {
    let mut s = store();
    add(&mut s, "a", |t| (t.title, t.project_id, t.tags, t.priority) = ("Buy milk".into(), Some("p1".into()), vec!["home".into()], Some(Priority::High)));
    s.put(&Project { id: "p1".into(), name: "Shop".into(), ..Project::default() }).unwrap();
    s.set_tag("home", true).unwrap();
    let state = s.state().unwrap();
    assert_eq!((state.tasks[0].title.as_str(), state.tasks[0].tags.as_slice(), state.tasks[0].priority), ("Buy milk", &["home".to_string()][..], Some(Priority::High)));
    assert_eq!((state.projects[0].name.as_str(), state.tags.as_slice()), ("Shop", &["home".to_string()][..]));
    assert_eq!(s.tasks(&only("projectId", "=", &[json!("p1")])).unwrap().len(), 1);
}

#[test]
fn only_what_changed_is_logged() {
    let mut s = store();
    for id in ["a", "b", "c"] {
        add(&mut s, id, |_| {});
    }
    pull(&mut s, &mut store());
    add(&mut s, "b", |t| t.title = "B2".into());
    add(&mut s, "c", |_| {});
    let pending = s.pending(100).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!((pending[0].1.id.as_str(), pending[0].1.field.as_str(), pending[0].1.value.as_str()), ("b", "title", "\"B2\""));
}

#[test]
fn completing_moves_the_counts() {
    let mut s = store();
    add(&mut s, "a", |_| {});
    add(&mut s, "b", |_| {});
    s.set_field("task", "a", "status", "completed").unwrap();
    assert_eq!(s.count(&Filter { open_only: true, ..Filter::default() }).unwrap(), 1);
    assert_eq!(s.count(&Filter { completed_only: true, ..Filter::default() }).unwrap(), 1);
}

#[test]
fn searches_titles_by_the_start_of_a_word() {
    let mut s = store();
    add(&mut s, "r", |t| t.title = "Quarterly report".into());
    add(&mut s, "w", |t| (t.title, t.project_id) = ("Water the plants".into(), Some("p2".into())));
    let found = |s: &Store, words: &str, filter: &Filter| s.search(words, filter).unwrap().into_iter().map(|r| r.id).collect::<Vec<_>>();
    assert_eq!(found(&s, "quarter", &Filter::default()), ["r"]);
    assert_eq!(found(&s, "plant", &only("projectId", "=", &[json!("p2")])), ["w"]);
    assert!(found(&s, "plant", &only("projectId", "=", &[json!("p1")])).is_empty());
    assert!(found(&s, "\" OR *", &Filter::default()).is_empty());
    // The index follows a new title and a deletion.
    s.set_field("task", "r", "title", "Yearly report").unwrap();
    assert!(found(&s, "quarter", &Filter::default()).is_empty());
    s.delete("task", &["r"]).unwrap();
    assert!(found(&s, "report", &Filter::default()).is_empty());
}

#[test]
fn filters_by_operator_and_refuses_what_it_does_not_know() {
    let mut s = store();
    for (id, project, priority, when) in [("t1", "p1", 1, "2026-07-01"), ("t2", "p2", 3, "2026-07-10"), ("t3", "p1", 2, "2026-07-20")] {
        add(&mut s, id, |t| (t.project_id, t.when) = (Some(project.into()), Some(when.into())));
        s.set_field("task", id, "priority", priority).unwrap();
    }
    let ids = |filter: Filter| s.tasks(&filter).unwrap().into_iter().map(|r| r.id).collect::<Vec<_>>();
    assert_eq!(ids(only("priority", ">=", &[json!(2)])), ["t2", "t3"]);
    assert_eq!(ids(only("priority", "!=", &[json!(3)])), ["t1", "t3"]);
    assert_eq!(ids(only("projectId", "in", &[json!("p1")])), ["t1", "t3"]);
    assert_eq!(ids(only("projectId", "not in", &[json!("p1")])), ["t2"]);
    assert_eq!(ids(only("when", "<", &[json!("2026-07-15")])), ["t1", "t2"]);
    assert_eq!(ids(Filter { limit: 1, offset: 1, ..Filter::default() }), ["t2"]);
    assert!(s.tasks(&only("notes", "=", &[json!("x")])).is_err());
    assert!(s.tasks(&only("priority", "DROP", &[json!(1)])).is_err());
}

#[test]
fn a_gap_can_be_filled_forever() {
    let mut s = store();
    for id in ["A", "B", "C"] {
        add(&mut s, id, |_| {});
    }
    assert_eq!(titles(&s), ["A", "B", "C"]);
    s.move_task("C", "A", "B").unwrap();
    assert_eq!(titles(&s), ["A", "C", "B"]);
    add(&mut s, "X", |_| {});
    for _ in 0..500 {
        s.move_task("X", "A", "C").unwrap();
    }
    assert_eq!(titles(&s), ["A", "X", "C", "B"]);
}

#[test]
fn today_from_the_database() {
    let mut s = store();
    for (id, when) in [("a", "today"), ("b", "evening"), ("c", "2020-01-01"), ("d", "2999-01-01"), ("e", "someday"), ("f", "today"), ("g", "today")] {
        add(&mut s, id, |t| t.when = Some(when.into()));
    }
    s.set_field("task", "f", "parentId", "a").unwrap();
    s.set_field("task", "g", "status", "completed").unwrap();
    add(&mut s, "h", |t| t.deadline = Some("2026-07-06".into()));
    let ids: Vec<String> = s.today("2026-07-06").unwrap().into_iter().map(|r| r.id).collect();
    assert_eq!(ids, ["a", "b", "c", "h"]);
}

#[test]
fn two_devices_come_to_the_same() {
    let (mut a, mut b) = (store(), store());
    add(&mut a, "t", |t| t.tags = vec!["x".into(), "y".into()]);
    pull(&mut a, &mut b);
    assert_eq!(b.state().unwrap().tasks[0].title, "t");

    // Different fields both survive; the same one goes to the later write.
    a.set_field("task", "t", "deadline", "2026-07-06").unwrap();
    a.set_field("task", "t", "title", "from a").unwrap();
    b.set_field("task", "t", "status", "completed").unwrap();
    b.set_field("task", "t", "title", "from b").unwrap();
    a.write(vec![Op::tag("t", "x", false)]).unwrap();
    b.write(vec![Op::tag("t", "z", true)]).unwrap();
    let ops: Vec<Op> = a.pending(100).unwrap().into_iter().map(|(_, op)| op).collect();
    pull(&mut a, &mut b);
    pull(&mut b, &mut a);
    // Once more, and backwards: nothing changes.
    let backwards: Vec<Op> = ops.into_iter().rev().collect();
    assert!(!b.apply_remote(&backwards).unwrap());

    let (a, b) = (a.state().unwrap(), b.state().unwrap());
    assert_eq!(a, b);
    assert_eq!((a.tasks[0].deadline.as_deref(), a.tasks[0].tags.join("")), (Some("2026-07-06"), "yz".to_string()));
    assert!(a.tasks[0].is_logged());
}

#[test]
fn a_database_is_the_same_after_closing() {
    let dir = std::env::temp_dir().join(format!("tally-core-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("library.db");
    let mut s = Store::open(&path).unwrap();
    add(&mut s, "a", |_| {});
    s.set_note("a", "kept").unwrap();
    s.set_cursor(42).unwrap();
    let node = s.node().to_string();
    drop(s);
    let mut s = Store::open(&path).unwrap();
    assert_eq!((s.node(), titles(&s), s.note("a").unwrap().as_str(), s.cursor().unwrap()), (node.as_str(), vec!["a".to_string()], "kept", 42));
    s.wipe().unwrap();
    assert!(!s.has_data().unwrap() && s.node() != node && s.note("a").unwrap().is_empty());
    drop(s);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn taken_whole_when_the_server_has_forgotten() {
    // Both know `a` and `b`.
    let (mut here, mut server) = (store(), store());
    for id in ["a", "b"] {
        add(&mut here, id, |_| {});
    }
    pull(&mut here, &mut server);
    // `b` is deleted there, and even that is forgotten. Here `a` and `b`
    // are changed, and `c` is new.
    let mut fresh = store();
    add(&mut fresh, "a", |_| {});
    let whole: Vec<Op> = fresh.pending(100).unwrap().into_iter().map(|(_, op)| op).collect();
    here.set_note("a", "kept").unwrap();
    // Later by the clock, which counts in milliseconds.
    std::thread::sleep(std::time::Duration::from_millis(3));
    for id in ["a", "b", "c"] {
        add(&mut here, id, |t| t.title = format!("{id} here"));
    }
    let dropped: Vec<i64> = here.pending(100).unwrap().iter().filter(|(_, op)| op.id == "b").map(|(n, _)| *n).collect();
    here.rebuild(&whole, &dropped).unwrap();
    let mut now = titles(&here);
    now.sort();
    assert_eq!(now, ["a here", "c here"]);
    assert_eq!(here.note("a").unwrap(), "kept");
    // What is unsent still goes, and gives the server the same.
    let mut server = store();
    server.apply_remote(&whole).unwrap();
    pull(&mut here, &mut server);
    let mut there = titles(&server);
    there.sort();
    assert_eq!(there, now);
}

#[test]
fn what_was_made_of_the_examples_elsewhere_stays() {
    let mut mac = Library::in_memory().unwrap();
    let mut phone = Library::in_memory().unwrap();
    phone.add_samples("2026-12-20").unwrap();
    let noted: Vec<String> = phone.store.noted().unwrap();
    let (first, second) = (noted[0].clone(), noted[1].clone());
    phone.toggle_task(&first).unwrap();
    phone.set_note(&first, "My own words").unwrap();
    // Later, on a device that only has the examples.
    mac.add_samples("2026-12-26").unwrap();
    let untouched = mac.note(&second).unwrap();
    mac.bring(&phone).unwrap();
    assert_eq!(mac.task(&first).unwrap().status, tally_core::Status::Completed);
    assert_eq!((mac.note(&first).unwrap(), mac.note(&second).unwrap()), ("My own words".into(), untouched.clone()));
    // Again, and after both went on.
    phone.set_note(&first, "My own words, and more").unwrap();
    mac.set_note(&first, "So: My own words").unwrap();
    mac.bring(&phone).unwrap();
    mac.bring(&phone).unwrap();
    assert_eq!((mac.note(&first).unwrap(), mac.note(&second).unwrap()), ("So: My own words, and more".into(), untouched));
}

#[test]
fn a_folder_without_the_older_apps_to_dos_is_said() {
    let folder = std::env::temp_dir().join(format!("tally-no-old-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut library = Library::in_memory().unwrap();
    assert!(library.bring_old(&folder).is_err());
    std::fs::write(folder.join("records.db"), "not a database, by far").unwrap();
    assert!(library.bring_old(&folder).is_err());
    assert!(library.is_empty());
    assert_eq!(std::fs::read(folder.join("records.db")).unwrap(), b"not a database, by far");
    std::fs::remove_dir_all(&folder).unwrap();
}

/// How a browser keeps them: as the bytes of the file.
#[test]
fn an_image_is_everything() {
    let mut library = Library::in_memory().unwrap();
    let writes = library.store.writes();
    let id = library.add_task(|t| t.title = "Kept".into()).unwrap();
    library.set_note(&id, "with a note").unwrap();
    assert!(library.store.writes() > writes);
    let mut again = Library::from_image(&library.store.image().unwrap()).unwrap();
    assert_eq!((again.task(&id).unwrap().title.as_str(), again.note(&id).unwrap().as_str()), ("Kept", "with a note"));
    again.edit_task(&id, |t| t.title = "Changed".into()).unwrap();
    assert_eq!(Library::from_image(&again.store.image().unwrap()).unwrap().task(&id).unwrap().title, "Changed");
    assert!(Library::from_image(b"nothing of the kind").is_err());
}
