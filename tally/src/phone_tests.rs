//! Tally on a phone and a tablet, headless, worked with a finger: the
//! touches go in as the system sends them.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::MutexGuard;
use std::sync::atomic::Ordering;
use std::time::Duration;

use dotts_shell::compact::{self, AdaptiveWorkspace, FormFactor};
use dotts_shell::workspace::DocumentWorkspace;
use dotts_shell::workspace::prelude::*;
use gpui::{AppContext as _, Bounds, Entity, Pixels, PlatformInput, Point, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, point, px, size};
use gpui_kit::component::WindowExt as _;
use tally_core::lists::SmartList;

use crate::book::{change, library};
use crate::groups::{Display, Layout};
use crate::page::Page;
use crate::spot::Spot;
use crate::touch::TABLET;

const PHONE: (f32, f32) = (402., 874.);
const UPRIGHT: (f32, f32) = (834., 1194.);
const ACROSS: (f32, f32) = (1194., 834.);

struct Run {
    root: Entity<AdaptiveWorkspace>,
    desk: Entity<DocumentWorkspace>,
    cx: VisualTestContext,
    touches: u64,
    _alone: MutexGuard<'static, ()>,
}

impl Drop for Run {
    fn drop(&mut self) {
        TABLET.store(false, Ordering::Relaxed);
    }
}

fn run(cx: &mut TestAppContext, at: (f32, f32)) -> Run {
    let alone = crate::window_tests::ALONE.lock().unwrap_or_else(|e| e.into_inner());
    TABLET.store(at != PHONE, Ordering::Relaxed);
    cx.update(crate::boot);
    let slot: Rc<RefCell<Option<(Entity<AdaptiveWorkspace>, Entity<DocumentWorkspace>)>>> = Default::default();
    let made = slot.clone();
    let window = cx.open_window(size(px(at.0), px(at.1)), move |window, cx| {
        let desk = crate::workspace(window, cx);
        let root = cx.new(|cx| AdaptiveWorkspace::over(desk.clone(), crate::touch::layout(), window, cx));
        *made.borrow_mut() = Some((root.clone(), desk));
        gpui_kit::component::Root::new(root, window, cx)
    });
    let (root, desk) = slot.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.update(|window, _| window.activate_window());
    let mut run = Run { root, desk, cx, touches: 0, _alone: alone };
    run.settle();
    run
}

impl Run {
    /// Until nothing slides any more.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.cx.run_until_parked();
            self.cx.executor().advance_clock(Duration::from_millis(200));
            self.cx.update(|window, _| window.refresh());
        }
        self.cx.run_until_parked();
    }

    fn show(&mut self, spot: &Spot) {
        self.cx.update(|window, cx| crate::show(spot, false, window, cx));
        self.settle();
    }

    fn depth(&mut self) -> usize {
        self.root.read_with(&self.cx, |root, _| root.depth())
    }

    fn back(&mut self) {
        assert!(self.system_back(), "the app is not left");
    }

    /// The system's back: true when something used it.
    fn system_back(&mut self) -> bool {
        let event = gpui::KeyDownEvent { keystroke: gpui::Keystroke::parse("escape").unwrap(), is_held: false, prefer_character_input: false };
        let used = self.cx.update(|window, cx| !window.dispatch_event(PlatformInput::KeyDown(event), cx).propagate);
        self.settle();
        used
    }

    fn page(&mut self) -> Entity<Page> {
        self.desk.read_with(&self.cx, |desk, cx| desk.front_content(cx).1.view().downcast::<Page>().ok().expect("a page of Tally's"))
    }

    fn chosen(&mut self) -> Option<String> {
        let page = self.page();
        page.read_with(&self.cx, |page, cx| page.chosen_id(cx))
    }

    fn drawn(&mut self, name: &str) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(Box::leak(name.to_string().into_boxed_str()))
    }

    /// The middle of what is known by this name.
    fn at(&mut self, name: &str) -> Point<Pixels> {
        self.drawn(name).unwrap_or_else(|| panic!("{name} is not drawn")).center()
    }

    fn touch(&mut self, phase: TouchPhase, position: Point<Pixels>) {
        let event = TouchEvent { id: TouchId(self.touches), phase, position, predicted_position: None, force: None };
        self.cx.update(|window, cx| _ = window.dispatch_event(PlatformInput::Touch(event), cx));
        self.cx.run_until_parked();
    }

    fn tap(&mut self, at: Point<Pixels>) {
        self.touches += 1;
        self.touch(TouchPhase::Started, at);
        self.touch(TouchPhase::Ended, at);
        self.settle();
    }

    /// Down on `from`, held for as long as `held`, to `to` and up.
    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>, held: u64) {
        self.touches += 1;
        self.touch(TouchPhase::Started, from);
        if held > 0 {
            self.cx.executor().advance_clock(Duration::from_millis(held));
            self.cx.run_until_parked();
        }
        for step in 1..=8 {
            self.touch(TouchPhase::Moved, from + (to - from) * (step as f32 / 8.));
        }
        self.touch(TouchPhase::Moved, to + point(px(0.), px(1.)));
        self.touch(TouchPhase::Ended, to + point(px(0.), px(1.)));
        self.settle();
    }

    fn sheet(&mut self) -> bool {
        self.cx.update(|window, cx| window.has_active_sheet(cx))
    }

    fn task(&mut self, id: &str) -> tally_core::model::Task {
        self.cx.update(|_, cx| library(cx).task(id).unwrap().clone())
    }

    /// A project of two sections, these to-dos in the first of them.
    fn shed(&mut self, layout: Layout, mode: dotts_views::calendar::Mode, tasks: &[(&str, Option<i64>, Option<i64>)]) -> (Spot, [String; 2], Vec<String>) {
        let now = crate::settings::now();
        let day = |n: &Option<i64>| n.map(|n| tally_core::dates::add_days(&now.today, n));
        let made = self.cx.update(|_, cx| {
            let project = change(cx, |l| l.add_project("Shed", None, "#2b6fff")).unwrap();
            let sections = ["Plan", "Build"].map(|name| change(cx, |l| l.add_heading(&project, name)).unwrap());
            let ids = tasks.iter().map(|(title, when, deadline)| change(cx, |l| l.add_task(|t| (t.title, t.project_id, t.heading_id, t.when, t.deadline) = (title.to_string(), Some(project.clone()), Some(sections[0].clone()), day(when), day(deadline)))).unwrap()).collect();
            let spot = Spot::Project(project);
            crate::layouts::set_display(&spot, Display { layout, mode, ..Display::default() }, cx);
            (spot, sections, ids)
        });
        self.show(&made.0);
        made
    }

    /// Type a line on the card that is up, and Add.
    fn say(&mut self, line: &str) {
        let page = self.page();
        let line = line.to_string();
        self.cx.update(|window, cx| page.update(cx, |page, cx| page.say(&line, window, cx)));
        self.settle();
    }

    fn named(&mut self, title: &str) -> tally_core::model::Task {
        self.cx.update(|_, cx| library(cx).state().tasks.iter().find(|t| t.title == title).unwrap_or_else(|| panic!("no “{title}” but {:?}", library(cx).state().tasks.iter().rev().take(3).map(|t| t.title.clone()).collect::<Vec<_>>())).clone())
    }
}

use dotts_views::calendar::Mode;

const LONG: u64 = 700;

#[gpui::test]
fn a_phone_opens_on_home_and_a_to_do_opens_in_its_place(cx: &mut TestAppContext) {
    let mut run = run(cx, PHONE);
    assert_eq!(run.root.read_with(&run.cx, |root, _| root.form()), FormFactor::Compact);
    let home = run.depth();
    let (_, _, ids) = run.shed(Layout::List, Mode::Week, &[("Saw", None, None), ("Nails", None, None)]);
    assert_eq!(run.depth(), home + 1);
    let row = run.at(&format!("row-{}", ids[0]));
    run.tap(row);
    assert_eq!(run.chosen(), Some(ids[0].clone()));
    assert!(!run.sheet(), "it is among the others, not on a sheet");
    run.back();
    assert_eq!((run.chosen(), run.depth()), (None, home + 1), "back closes it first");
    run.back();
    assert_eq!(run.depth(), home);
}

#[gpui::test]
fn a_row_is_swept_to_when_and_to_select(cx: &mut TestAppContext) {
    let mut run = run(cx, PHONE);
    let (_, _, ids) = run.shed(Layout::List, Mode::Week, &[("Saw", None, None), ("Nails", None, None)]);
    let row = run.at(&format!("row-{}", ids[0]));
    run.drag(row, row + point(px(170.), px(0.)), 0);
    assert!(run.sheet(), "to the right is When");
    run.cx.update(|window, cx| compact::close_sheet(window, cx));
    run.settle();
    assert!(!run.sheet());
    run.drag(row, row - point(px(170.), px(0.)), 0);
    let page = run.page();
    assert_eq!(page.read_with(&run.cx, |page, _| page.picked_count()), Some(1), "to the left is Select");
    assert_eq!(run.chosen(), None);
}

#[gpui::test]
fn a_long_press_carries_a_row_to_another_place(cx: &mut TestAppContext) {
    let mut run = run(cx, PHONE);
    let (_, sections, ids) = run.shed(Layout::List, Mode::Week, &[("Saw", None, None), ("Nails", None, None)]);
    let (from, build) = (run.at(&format!("row-{}", ids[0])), run.drawn("section-Build").unwrap());
    run.drag(from, point(from.x, build.bottom() + px(8.)), LONG);
    assert_eq!(run.task(&ids[0]).heading_id.as_deref(), Some(sections[1].as_str()));
    assert_eq!(run.chosen(), None, "it was carried, not opened");
}

#[gpui::test]
fn the_plus_is_pressed_or_carried_to_where_the_new_one_goes(cx: &mut TestAppContext) {
    let mut run = run(cx, PHONE);
    let (_, sections, ids) = run.shed(Layout::List, Mode::Week, &[("Saw", None, None), ("Nails", None, None)]);
    let plus = run.at("carry-add");
    run.tap(plus);
    run.say("Sand the bench tomorrow 3pm");
    let made = run.named("Sand the bench");
    assert_eq!((made.start_minutes, made.when), (Some(15 * 60), Some(tally_core::dates::add_days(&crate::settings::now().today, 1))));
    run.back();
    let between = run.drawn(&format!("row-{}", ids[1])).unwrap();
    run.drag(plus, point(between.center().x, between.top() + px(2.)), 0);
    run.say("Glue");
    let glue = run.named("Glue");
    assert_eq!(glue.heading_id.as_deref(), Some(sections[0].as_str()));
    let order = |run: &mut Run, id: &str| run.task(id).order.unwrap_or(0.);
    let (saw, middle, nails) = (order(&mut run, &ids[0]), order(&mut run, &glue.id), order(&mut run, &ids[1]));
    assert!(saw < middle && middle < nails, "{saw} {middle} {nails}");
}

#[gpui::test]
fn a_board_on_a_phone_is_a_column_and_the_next(cx: &mut TestAppContext) {
    let mut run = run(cx, PHONE);
    let (_, sections, ids) = run.shed(Layout::Board, Mode::Week, &[("Saw", None, None), ("Nails", None, None)]);
    let column = run.drawn(&format!("column-h:{}", sections[0])).expect("the first with something in it");
    assert!(column.left() >= px(0.) && column.right() < px(PHONE.0) && column.size.width > px(300.));
    let card = run.at(&format!("card-{}", ids[0]));
    run.drag(card, point(px(PHONE.0 - 8.), card.y), LONG);
    assert_eq!(run.task(&ids[0]).heading_id.as_deref(), Some(sections[1].as_str()));
    let left = run.at(&format!("card-{}", ids[1]));
    run.tap(left);
    assert_eq!(run.chosen(), Some(ids[1].clone()));
    assert!(run.sheet(), "over a board it is on a sheet");
}

#[gpui::test]
fn a_month_on_a_phone_lists_the_day_that_is_tapped(cx: &mut TestAppContext) {
    let mut run = run(cx, PHONE);
    let (_, _, ids) = run.shed(Layout::Calendar, Mode::Month, &[("Saw", Some(0), None)]);
    let today: jiff::civil::Date = crate::settings::now().today.parse().unwrap();
    // Another day of the same month.
    let other = if today.day() > 14 { today.yesterday().unwrap() } else { today.tomorrow().unwrap() };
    assert!(run.drawn(&format!("listing-{today}")).is_some());
    let entry = run.at(&format!("entry-{}", ids[0]));
    let day = run.at(&format!("day-{other}"));
    run.drag(entry, day, LONG);
    assert_eq!(run.task(&ids[0]).when, Some(other.to_string()));
    assert!(run.drawn(&format!("entry-{}", ids[0])).is_none());
    run.tap(day);
    assert!(run.drawn(&format!("listing-{other}")).is_some() && run.drawn(&format!("entry-{}", ids[0])).is_some());
}

#[gpui::test]
fn a_bar_is_moved_with_a_finger(cx: &mut TestAppContext) {
    let mut run = run(cx, PHONE);
    let (_, _, ids) = run.shed(Layout::Timeline, Mode::Week, &[("Saw", Some(0), Some(2))]);
    let bar = run.drawn(&format!("bar-{}", ids[0])).expect("it begins in sight");
    let day = bar.size.width / 3.;
    run.drag(bar.center(), bar.center() + point(day, px(0.)), LONG);
    let now = crate::settings::now();
    let task = run.task(&ids[0]);
    assert_eq!((task.when, task.deadline), (Some(tally_core::dates::add_days(&now.today, 1)), Some(tally_core::dates::add_days(&now.today, 3))));
}

#[gpui::test]
fn a_tablet_held_upright_has_its_lists_over_the_page(cx: &mut TestAppContext) {
    let mut run = run(cx, UPRIGHT);
    assert_eq!(run.root.read_with(&run.cx, |root, _| root.form()), FormFactor::Wide);
    let (_, _, ids) = run.shed(Layout::List, Mode::Week, &[("Saw", None, None)]);
    let today = Spot::List(SmartList::Today).path().to_string_lossy().into_owned();
    assert!(run.drawn(&today).is_none(), "put away at first");
    // Before anything was touched, as after.
    for shown in [true, false] {
        run.cx.dispatch_action(dotts_shell::actions::ToggleSidebar);
        run.settle();
        assert_eq!(run.drawn(&today).is_some(), shown);
    }
    let row = run.at(&format!("row-{}", ids[0]));
    run.tap(row);
    let sides = |run: &mut Run| run.desk.read_with(&run.cx, |desk, _| desk.shell().panels.right());
    assert_eq!((run.chosen(), sides(&mut run)), (Some(ids[0].clone()), None), "open in its place");
    run.cx.dispatch_action(dotts_shell::actions::ToggleSidebar);
    run.settle();
    let list = run.at(&today);
    run.tap(list);
    assert!(run.drawn(&today).is_none(), "gone once something is opened from it");
    let page = run.page();
    assert_eq!(page.read_with(&run.cx, |page, _| page.spot.clone()), Spot::List(SmartList::Today));
}

#[gpui::test]
fn a_tablet_on_its_side_has_the_lists_and_the_details_beside(cx: &mut TestAppContext) {
    let mut run = run(cx, ACROSS);
    let (_, _, ids) = run.shed(Layout::List, Mode::Week, &[("Saw", None, None)]);
    let today = Spot::List(SmartList::Today).path().to_string_lossy().into_owned();
    let list = run.drawn(&today).expect("the lists are beside the page");
    assert!(list.size.height >= px(44.));
    let row = run.at(&format!("row-{}", ids[0]));
    run.tap(row);
    let sides = |run: &mut Run| run.desk.read_with(&run.cx, |desk, _| desk.shell().panels.right());
    assert_eq!(sides(&mut run), Some(crate::details::DETAILS));
    // A long press carries it onto a list.
    let row = run.at(&format!("row-{}", ids[0]));
    let on = run.at(&today);
    run.drag(row, on, LONG);
    assert!(run.task(&ids[0]).when.is_some(), "Today took it");
    // Turned upright with it open, it is in its place.
    run.cx.simulate_resize(size(px(UPRIGHT.0), px(UPRIGHT.1)));
    run.settle();
    assert_eq!(sides(&mut run), None);
}

#[gpui::test]
fn what_is_typed_after_the_plus_is_the_new_to_do(cx: &mut TestAppContext) {
    let mut run = run(cx, PHONE);
    // On Home, then on a page: nothing is touched but the +.
    for (n, spot) in [None, Some(Spot::List(SmartList::Inbox))].into_iter().enumerate() {
        let plus = match &spot {
            Some(spot) => {
                run.show(spot);
                run.at("carry-add")
            }
            None => run.at("home-add"),
        };
        run.tap(plus);
        let title = ["Water the ferns", "Feed the cat"][n].to_string();
        run.cx.simulate_input(&title);
        run.settle();
        run.cx.simulate_keystrokes("enter");
        run.settle();
        run.named(&title);
        // It stays up for the next; back puts it away, and Home is not left.
        let depth = run.depth();
        assert!(run.system_back());
        assert_eq!(run.depth(), depth);
        assert!(run.drawn("adding").is_none());
    }
}
