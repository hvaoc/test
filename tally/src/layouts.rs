//! A list shown as a board, a calendar or a timeline (dotts-views): what is
//! put into each, and what is done in them put back into the to-dos.

use dotts_views::board::{Board, BoardEvent, Column};
use dotts_views::calendar::{CalendarEvent, CalendarView, Entry};
use dotts_views::days::{Part, add, between};
use dotts_views::timeline::{Bar, Group as Rows, Timeline, TimelineEvent};
use dotts_views::Item;
use gpui_kit::*;
use jiff::civil::Date;
use tally_core::Library;
use tally_core::dates::Now;
use tally_core::lists;
use tally_core::model::Task;

use crate::book::{change, library};
use crate::groups::{self, Display, Grouping, Layout, Sorting, planned};
use crate::spot::Spot;
use crate::{looks, menus, settings};

/// Whether `spot` can be more than a list.
pub fn lays_out(spot: &Spot) -> bool {
    !matches!(spot, Spot::List(_))
}

/// What was chosen for `spot`, as it was.
pub fn chosen(settings: &settings::Tally, spot: &Spot) -> Display {
    settings.displays.get(spot.path().to_string_lossy().as_ref()).cloned().unwrap_or_default()
}

/// What `spot` is laid out by.
pub fn display(spot: &Spot) -> Display {
    let mut chosen = dotts_shell::settings::with(|s: &settings::Tally| chosen(s, spot));
    if !lays_out(spot) {
        chosen.layout = Layout::List;
        return chosen;
    }
    // Only a project has sections.
    let grouping = if chosen.grouping == Grouping::Section && !matches!(spot, Spot::Project(_)) { Grouping::Date } else { chosen.grouping };
    Display { grouping, ..chosen }
}

pub fn set_display(spot: &Spot, display: Display, cx: &mut App) {
    let path = spot.path().to_string_lossy().to_string();
    dotts_shell::settings::update::<settings::Tally>(cx, |s| _ = s.displays.insert(path, display));
}

/// Take the filter of `spot` away.
pub fn show_all(spot: &Spot, cx: &mut App) {
    let now = dotts_shell::settings::with(|s: &settings::Tally| chosen(s, spot));
    set_display(spot, Display { filter: groups::Filter::default(), ..now }, cx);
}

/// Asks the page to show a to-do's details.
pub struct Chosen(pub String);

/// A new to-do is wanted somewhere in it.
pub struct Wanted(pub crate::add::Gives);

pub enum Shown {
    List,
    Board(Entity<Board>),
    Calendar(Entity<CalendarView>),
    Timeline(Entity<Timeline>),
}

impl Shown {
    pub fn view(&self) -> Option<AnyView> {
        match self {
            Shown::List => None,
            Shown::Board(view) => Some(view.clone().into()),
            Shown::Calendar(view) => Some(view.clone().into()),
            Shown::Timeline(view) => Some(view.clone().into()),
        }
    }

    pub fn is(&self, layout: Layout) -> bool {
        matches!((self, layout), (Shown::List, Layout::List) | (Shown::Board(_), Layout::Board) | (Shown::Calendar(_), Layout::Calendar) | (Shown::Timeline(_), Layout::Timeline))
    }

    /// The view for `layout`, answering for `spot` in `page`.
    pub fn new<P: EventEmitter<Chosen> + EventEmitter<Wanted>>(layout: Layout, spot: &Spot, window: &mut Window, cx: &mut Context<P>) -> (Self, Option<Subscription>) {
        let now = settings::now();
        let today = date(&now.today).unwrap_or_default();
        let Display { mode, zoom, .. } = display(spot);
        let spot = spot.clone();
        match layout {
            Layout::List => (Shown::List, None),
            Layout::Board => {
                let view = cx.new(|cx| Board::new(cx).menu(|id, menu, window, cx| menus::task(menu, id, window, cx)));
                let heard = cx.subscribe_in(&view, window, move |_, _, event: &BoardEvent, window, cx| match event {
                    BoardEvent::Open(id) => cx.emit(Chosen(id.to_string())),
                    BoardEvent::Tick(id) => _ = change(cx, |l| l.toggle_task(id)),
                    BoardEvent::Moved { card, from, to, order } => moved(&spot, card, from, to, order, cx),
                    BoardEvent::Add(column) => {
                        let (spot, column) = (spot.clone(), column.to_string());
                        want(spot, move |task, display, now| groups::adopt(task, None, &column, display.grouping, now), window, cx);
                    }
                    BoardEvent::AddColumn => {
                        if let Spot::Project(id) = spot.clone() {
                            menus::ask_name("New Section", "", move |name, _, cx| _ = change(cx, |l| l.add_heading(&id, &name)), window, cx);
                        }
                    }
                });
                (Shown::Board(view), Some(heard))
            }
            Layout::Calendar => {
                let view = cx.new(|cx| CalendarView::new((today, now.minutes), cx).menu(|id, menu, window, cx| menus::task(menu, id, window, cx)).day_named(|day| settings::day_title(&day.to_string())));
                let heard = cx.subscribe_in(&view, window, move |_, _, event: &CalendarEvent, window, cx| match event {
                    CalendarEvent::Open(id) => cx.emit(Chosen(id.to_string())),
                    CalendarEvent::Tick(id) => _ = change(cx, |l| l.toggle_task(id)),
                    CalendarEvent::Moved { id, day, start } => {
                        change(cx, |l| {
                            l.edit_task(id, |t| {
                                menus::set_when(t, day.map(|day| day.to_string()));
                                t.start_minutes = *start;
                            })
                        });
                    }
                    CalendarEvent::Stretched { id, length } => _ = change(cx, |l| l.edit_task(id, |t| t.duration_minutes = Some(*length))),
                    CalendarEvent::Add { day, start } => {
                        let (day, start) = (day.to_string(), *start);
                        want(spot.clone(), move |task, _, _| (task.when, task.start_minutes) = (Some(day.clone()), start), window, cx);
                    }
                    CalendarEvent::Turned { mode, .. } => {
                        let was = display(&spot);
                        if was.mode != *mode {
                            set_display(&spot, Display { mode: *mode, ..was }, cx);
                        }
                    }
                });
                view.update(cx, |view, cx| view.turn_to(mode, today, cx));
                (Shown::Calendar(view), Some(heard))
            }
            Layout::Timeline => {
                let view = cx.new(|cx| Timeline::new(today, cx).menu(|id, menu, window, cx| menus::task(menu, id, window, cx)));
                let heard = cx.subscribe(&view, move |_, _, event: &TimelineEvent, cx| match event {
                    TimelineEvent::Open(id) => cx.emit(Chosen(id.to_string())),
                    TimelineEvent::Moved { id, start, end, part } => {
                        let now = settings::now();
                        change(cx, |l| l.edit_task(id, |t| stretch(t, *start, *end, *part, &now)));
                    }
                    TimelineEvent::Zoomed(zoom) => set_display(&spot, Display { zoom: *zoom, ..display(&spot) }, cx),
                });
                view.update(cx, |view, cx| view.set_zoom(zoom, cx));
                (Shown::Timeline(view), Some(heard))
            }
        }
    }

    /// Lay it out for a phone, clear of what floats over its end, or not.
    pub fn set_narrow(&self, narrow: bool, cx: &mut App) {
        let foot = narrow.then_some(px(crate::touch::FOOT));
        match self {
            Shown::List => {}
            Shown::Board(view) => view.update(cx, |view, cx| view.set_narrow(foot, cx)),
            Shown::Calendar(view) => view.update(cx, |view, cx| view.set_narrow(foot, cx)),
            Shown::Timeline(view) => view.update(cx, |view, cx| view.set_narrow(foot, cx)),
        }
    }

    /// Put the to-dos of `spot` in as they now are.
    pub fn fill(&self, spot: &Spot, now: &Now, cx: &mut App) {
        let display = display(spot);
        let library = library(cx);
        let mut tasks = held(spot, library, now);
        tasks.retain(|t| display.filter.keeps(t, now));
        match self {
            Shown::List => {}
            Shown::Board(view) => {
                let headings = if let Spot::Project(id) = spot { library.headings(id) } else { Vec::new() };
                let columns = groups::groups(&tasks, &display, &headings, now)
                    .into_iter()
                    .map(|group| Column { id: group.id.into(), title: group.title.into(), colour: group.priority.map(looks::priority), cards: group.tasks.into_iter().map(|t| item(t, library, now, cx)).collect() })
                    .collect();
                let sections = display.grouping == Grouping::Section;
                view.update(cx, |view, cx| {
                    view.set_by_hand(display.sorting == Sorting::Manual, cx);
                    view.set_adds_columns(sections, cx);
                    view.set_columns(columns, cx);
                });
            }
            Shown::Calendar(view) => {
                let entries = tasks
                    .iter()
                    .map(|t| {
                        let day = planned(t, now).and_then(date);
                        Entry { item: item(t, library, now, cx), day, start: t.start_minutes.filter(|_| day.is_some()), length: t.duration_minutes }
                    })
                    .collect();
                let settings = settings::current();
                let moment = (date(&now.today).unwrap_or_default(), now.minutes);
                view.update(cx, |view, cx| {
                    view.set_now(moment, cx);
                    view.set_days(settings.show_weekends, settings.first_hour, cx);
                    view.set_entries(entries, cx);
                });
            }
            Shown::Timeline(view) => {
                let headings = if let Spot::Project(id) = spot { library.headings(id) } else { Vec::new() };
                let grouping = if headings.is_empty() { Grouping::None } else { Grouping::Section };
                let groups: Vec<Rows> = groups::groups(&tasks, &Display { grouping, ..Display::default() }, &headings, now)
                    .into_iter()
                    .filter(|group| !group.tasks.is_empty())
                    .map(|group| Rows {
                        title: if grouping == Grouping::None { SharedString::default() } else { group.title.into() },
                        bars: group.tasks.into_iter().map(|t| Bar { item: item(t, library, now, cx), days: span(t, now), progress: progress(t, library) }).collect(),
                    })
                    .collect();
                let today = date(&now.today).unwrap_or_default();
                view.update(cx, |view, cx| {
                    view.set_today(today, cx);
                    view.set_groups(groups, cx);
                });
            }
        }
    }
}

fn date(day: &str) -> Option<Date> {
    day.parse().ok()
}

/// The to-dos laid out: the whole ones, the finished among them if those
/// are shown.
fn held<'a>(spot: &Spot, library: &'a Library, now: &Now) -> Vec<&'a Task> {
    let state = library.state();
    let mut tasks = match spot {
        Spot::Project(id) => lists::in_project(state, id),
        Spot::Area(id) => {
            let mut tasks = lists::in_area(state, id);
            state.projects.iter().filter(|p| p.area_id.as_ref() == Some(id)).for_each(|p| tasks.extend(lists::in_project(state, &p.id)));
            tasks
        }
        Spot::View(id) => library.view(id).map(|view| view.query.run(state, now)).unwrap_or_default(),
        Spot::List(list) => lists::of(*list, state, now),
    };
    let finished = settings::current().show_completed;
    tasks.retain(|t| (t.parent_id.is_none() || matches!(spot, Spot::View(_))) && (finished || t.is_open()));
    tasks
}

fn item(task: &Task, library: &Library, now: &Now, cx: &App) -> Item {
    let project = task.project_id.as_deref().and_then(|id| library.project(id));
    let mut note = Vec::new();
    if let Some(when) = task.when.as_deref() {
        note.push(menus::when_name(Some(when), now));
    }
    if let Some(day) = &task.deadline {
        note.push(format!("due {}", tally_core::dates::relative(day, now)));
    }
    Item {
        id: task.id.clone().into(),
        title: if task.title.is_empty() { "New To-Do".into() } else { task.title.clone().into() },
        note: note.join(" · ").into(),
        tags: task.tags.iter().map(|tag| tag.clone().into()).collect(),
        colour: task.priority.map(looks::priority).or_else(|| project.map(|p| looks::colour(&p.color, cx))),
        done: Some(!task.is_open()),
    }
}

fn progress(task: &Task, library: &Library) -> f32 {
    let parts = lists::parts(library.state(), &task.id);
    if parts.is_empty() {
        return if task.is_open() { 0. } else { 1. };
    }
    parts.iter().filter(|t| !t.is_open()).count() as f32 / parts.len() as f32
}

/// From the day it is planned for to its deadline; a day when it has one of
/// them.
fn span(task: &Task, now: &Now) -> Option<(Date, Date)> {
    let (start, end) = (planned(task, now).and_then(date), task.deadline.as_deref().and_then(date));
    let (start, end) = (start.or(end)?, end.or(start)?);
    Some((start.min(end), start.max(end)))
}

/// A bar dragged: the day, the deadline, or whichever of them there are.
fn stretch(task: &mut Task, start: Date, end: Date, part: Part, now: &Now) {
    let Some(was) = span(task, now) else { return };
    match part {
        Part::Start => menus::set_when(task, Some(start.to_string())),
        Part::End => task.deadline = Some(end.to_string()),
        Part::All => {
            let by = between(was.0, start);
            if let Some(day) = planned(task, now).and_then(date) {
                menus::set_when(task, Some(add(day, by).to_string()));
            }
            if let Some(day) = task.deadline.as_deref().and_then(date) {
                task.deadline = Some(add(day, by).to_string());
            }
        }
    }
}

fn moved(spot: &Spot, card: &str, from: &str, to: &str, order: &[SharedString], cx: &mut App) {
    let (display, now) = (display(spot), settings::now());
    if from != to {
        change(cx, |l| l.edit_task(card, |t| groups::adopt(t, Some(from), to, display.grouping, &now)));
    }
    if display.sorting == Sorting::Manual {
        let ids: Vec<&str> = order.iter().map(|id| id.as_ref()).collect();
        change(cx, |l| l.reorder_tasks(&ids));
    }
}

/// A new to-do of `spot`, with what `set` gives it: typed on the phone's
/// card, or named in a dialog.
fn want<P: EventEmitter<Wanted>>(spot: Spot, set: impl Fn(&mut Task, Display, &Now) + 'static, window: &mut Window, cx: &mut Context<P>) {
    if crate::touch::is_touch(window, cx) {
        cx.emit(Wanted(std::rc::Rc::new(move |task| set(task, display(&spot), &settings::now()))));
    } else {
        ask(spot, set, window, cx);
    }
}

/// A new to-do of `spot`, once it is named, with what `set` gives it.
fn ask(spot: Spot, set: impl Fn(&mut Task, Display, &Now) + 'static, window: &mut Window, cx: &mut App) {
    menus::ask_name(
        "New To-Do",
        "",
        move |name, _, cx| {
            let (display, now) = (display(&spot), settings::now());
            let mut filed = Task::default();
            crate::page::file(&spot, &mut filed, &now, cx);
            set(&mut filed, display, &now);
            crate::book::add(cx, |l| {
                l.add_task(|t| {
                    (t.title, t.when, t.deadline, t.start_minutes) = (name, filed.when, filed.deadline, filed.start_minutes);
                    (t.project_id, t.area_id, t.heading_id, t.priority, t.tags) = (filed.project_id, filed.area_id, filed.heading_id, filed.priority, filed.tags);
                })
            });
        },
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    // Not gpui's, which the globs bring in.
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_bar_moves_both_its_days_or_the_one_it_has() {
        let now = Now { today: "2026-12-26".into(), minutes: 0 };
        let task = |when: Option<&str>, deadline: Option<&str>| Task { when: when.map(Into::into), deadline: deadline.map(Into::into), ..Default::default() };
        let drag = |mut task: Task, part, by| {
            let (start, end) = dotts_views::days::drag(span(&task, &now).unwrap(), part, by);
            stretch(&mut task, start, end, part, &now);
            (task.when, task.deadline)
        };
        let days = |a: &str, b: &str| (Some(a.to_string()), Some(b.to_string()));
        assert_eq!(drag(task(Some("today"), Some("2026-12-30")), Part::All, 2), days("2026-12-28", "2027-01-01"));
        assert_eq!(drag(task(None, Some("2026-12-30")), Part::All, -1), (None, Some("2026-12-29".into())));
        assert_eq!(drag(task(Some("2026-12-27"), None), Part::End, 3), days("2026-12-27", "2026-12-30"));
        assert_eq!(drag(task(None, Some("2026-12-30")), Part::Start, -3), days("2026-12-27", "2026-12-30"));
    }
}
