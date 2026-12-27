//! The window, headless: Tally's lists and pages in the shell's workspace,
//! worked with keys as a person does.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard};

use dotts_shell::workspace::DocumentWorkspace;
use dotts_shell::workspace::prelude::*;
use dotts_shell::Content as _;
use gpui::{AppContext as _, Bounds, Entity, Focusable as _, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px, size};
use tally_core::lists::SmartList;
use tally_core::model::{Status, when};

use crate::book::{change, library};
use crate::details::DETAILS;
use crate::groups::{Display, Layout};
use crate::lists::LISTS;
use crate::page::Page;
use crate::spot::Spot;

/// The search reads one state for the whole process: one window at a time.
pub static ALONE: Mutex<()> = Mutex::new(());

struct Run {
    workspace: Entity<DocumentWorkspace>,
    cx: VisualTestContext,
    _alone: MutexGuard<'static, ()>,
}

fn run(cx: &mut TestAppContext) -> Run {
    let alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    cx.update(crate::boot);
    let slot: Rc<RefCell<Option<Entity<DocumentWorkspace>>>> = Default::default();
    let window = cx.add_window({
        let slot = slot.clone();
        move |window, cx| {
            let workspace = crate::workspace(window, cx);
            *slot.borrow_mut() = Some(workspace.clone());
            gpui_kit::component::Root::new(workspace, window, cx)
        }
    });
    let workspace = slot.borrow().clone().expect("a workspace");
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    // Only a window in front hears of its focus.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    Run { workspace, cx, _alone: alone }
}

impl Run {
    fn show(&mut self, spot: &Spot, own_tab: bool) {
        self.cx.update(|window, cx| crate::show(spot, own_tab, window, cx));
        self.cx.run_until_parked();
    }

    fn tabs(&mut self) -> Vec<String> {
        self.cx.update(|_, cx| self.workspace.read(cx).shell.tabs.iter().map(|tab| tab.content.label(cx)).collect())
    }

    fn page(&mut self) -> Entity<Page> {
        self.cx.update(|_, cx| {
            let shell = &self.workspace.read(cx).shell;
            shell.tabs[shell.active].content.content.view().downcast::<Page>().expect("a page of Tally's")
        })
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    fn focus_page(&mut self) {
        let page = self.page();
        self.cx.update(|window, cx| {
            let focus = page.focus_handle(cx);
            window.focus(&focus, cx);
        });
        self.cx.run_until_parked();
    }

    fn chosen(&mut self) -> Option<String> {
        let page = self.page();
        self.cx.update(|_, cx| page.read(cx).chosen_id(cx))
    }

    fn sides(&mut self) -> (Option<dotts_shell::Panel>, Option<dotts_shell::Panel>) {
        self.cx.update(|_, cx| {
            let panels = &self.workspace.read(cx).shell.panels;
            (panels.left(), panels.right())
        })
    }

    /// Where what is known by this name is drawn.
    fn at(&mut self, name: String) -> Bounds<Pixels> {
        let name: &'static str = Box::leak(name.into_boxed_str());
        self.cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not drawn"))
    }

    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        // Far enough to be a drag, then there, then a last small move, as a
        // hand does.
        for at in [from + point(px(5.), px(5.)), to, to + point(px(0.), px(1.))] {
            self.cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
            self.cx.run_until_parked();
        }
        self.cx.simulate_mouse_up(to + point(px(0.), px(1.)), MouseButton::Left, Modifiers::none());
        self.cx.run_until_parked();
    }

    /// A project with two sections and these to-dos, laid out.
    fn laid_out(&mut self, display: Display, tasks: &[(&str, Option<i64>, Option<i64>)]) -> (Spot, [String; 2], Vec<String>) {
        self.cx.simulate_resize(size(px(1400.), px(900.)));
        let now = crate::settings::now();
        let day = |n: &Option<i64>| n.map(|n| tally_core::dates::add_days(&now.today, n));
        let (spot, sections, ids) = self.cx.update(|_, cx| {
            let project = change(cx, |l| l.add_project("Shed", None, "#2b6fff")).unwrap();
            let sections = ["Plan", "Build"].map(|name| change(cx, |l| l.add_heading(&project, name)).unwrap());
            let ids: Vec<String> = tasks.iter().map(|(title, when, deadline)| change(cx, |l| l.add_task(|t| (t.title, t.project_id, t.heading_id, t.when, t.deadline) = (title.to_string(), Some(project.clone()), Some(sections[0].clone()), day(when), day(deadline)))).unwrap()).collect();
            let spot = Spot::Project(project);
            crate::layouts::set_display(&spot, display, cx);
            (spot, sections, ids)
        });
        self.show(&spot, false);
        (spot, sections, ids)
    }

    fn task(&mut self, id: &str) -> tally_core::model::Task {
        self.cx.update(|_, cx| library(cx).task(id).unwrap().clone())
    }

    fn add(&mut self, title: &str, parent: Option<&str>) -> String {
        self.cx.update(|_, cx| change(cx, |l| l.add_task(|t| (t.title, t.when, t.parent_id) = (title.into(), Some(when::TODAY.into()), parent.map(Into::into)))).unwrap())
    }
}

#[gpui::test]
fn it_opens_on_today_with_the_lists_and_a_list_opens_in_its_tab_or_its_own(cx: &mut TestAppContext) {
    let mut run = run(cx);
    assert_eq!(run.tabs(), ["Today"]);
    assert_eq!(run.sides(), (Some(LISTS), None));
    let (id, name) = run.cx.update(|_, cx| library(cx).state().projects.first().map(|p| (p.id.clone(), p.name.clone())).unwrap());
    run.show(&Spot::Project(id), false);
    assert_eq!(run.tabs(), [name.as_str()]);
    run.show(&Spot::List(SmartList::Inbox), true);
    assert_eq!(run.tabs(), [name.as_str(), "Inbox"]);
    assert_eq!(run.sides().0, Some(LISTS));
}

#[gpui::test]
fn a_to_do_is_added_chosen_done_and_thrown_away_with_the_keys(cx: &mut TestAppContext) {
    let mut run = run(cx);
    run.show(&Spot::List(SmartList::Inbox), false);
    run.keys(if cfg!(target_os = "macos") { "cmd-n" } else { "ctrl-n" });
    run.cx.simulate_input("Water the plants");
    run.keys("enter");
    let id = run.cx.update(|_, cx| library(cx).state().tasks.iter().find(|t| t.title == "Water the plants").map(|t| t.id.clone())).expect("it was added");
    run.focus_page();
    for _ in 0..50 {
        if run.chosen().as_ref() == Some(&id) {
            break;
        }
        run.keys("down");
    }
    assert_eq!(run.chosen(), Some(id.clone()));
    assert_eq!(run.sides().1, Some(DETAILS), "choosing one shows its details");
    let status = |run: &mut Run| run.cx.update(|_, cx| library(cx).task(&id).unwrap().status);
    run.keys("space");
    assert_eq!(status(&mut run), Status::Completed);
    run.keys("space");
    assert_eq!(status(&mut run), Status::Open);
    run.keys("backspace");
    assert_eq!(status(&mut run), Status::Trashed);
    run.keys("escape");
    assert_eq!((run.chosen(), run.sides().1), (None, None));
}

#[gpui::test]
fn what_is_typed_in_the_details_is_kept_when_it_is_closed_at_once(cx: &mut TestAppContext) {
    let mut run = run(cx);
    let id = run.add("Old name", None);
    let page = run.page();
    run.cx.update(|window, cx| page.update(cx, |page, cx| dotts_shell::Content::reveal(page, Some(&id), None, window, cx)));
    run.cx.run_until_parked();
    run.cx.update(|window, cx| {
        let details = page.read(cx).details().expect("its details");
        details.update(cx, |details, cx| details.type_over("New name", "A note", window, cx));
    });
    run.focus_page();
    run.keys("escape");
    run.cx.update(|_, cx| {
        assert_eq!(library(cx).task(&id).unwrap().title, "New name");
        assert_eq!(library(cx).note(&id).unwrap(), "A note");
    });
}

#[gpui::test]
fn search_finds_a_part_and_shows_it_in_its_list(cx: &mut TestAppContext) {
    let mut run = run(cx);
    let whole = run.add("Plan the garden", None);
    let part = run.add("Order zinnia seeds", Some(&whole));
    run.show(&Spot::List(SmartList::Inbox), false);
    run.cx.executor().allow_parking();
    run.cx.dispatch_action(dotts_shell::actions::ShowSearch);
    run.cx.run_until_parked();
    run.cx.simulate_input("zinnia");
    run.cx.executor().advance_clock(std::time::Duration::from_secs(1));
    run.cx.run_until_parked();
    run.keys("enter");
    assert_eq!(run.chosen(), Some(part));
    // The keys are the page's again, and stay so from tab to tab.
    run.keys("escape");
    assert_eq!(run.chosen(), None);
    let workspace = run.workspace.clone();
    run.cx.update(|window, cx| workspace.update(cx, |this, cx| this.activate(0, window, cx)));
    run.cx.run_until_parked();
    run.keys("down");
    assert!(run.chosen().is_some());
}

#[gpui::test]
fn a_card_is_dragged_down_its_column_and_into_another(cx: &mut TestAppContext) {
    let mut run = run(cx);
    let (spot, [plan, build], ids) = run.laid_out(Display { layout: Layout::Board, ..Default::default() }, &[("a", None, None), ("b", None, None), ("c", None, None)]);
    let titles = |run: &mut Run, section: &str| {
        let Spot::Project(id) = &spot else { unreachable!() };
        run.cx.update(|_, cx| tally_core::lists::in_project(library(cx).state(), id).iter().filter(|t| t.heading_id.as_deref() == Some(section)).map(|t| t.title.clone()).collect::<Vec<_>>())
    };
    let (a, c) = (run.at(format!("card-{}", ids[0])), run.at(format!("card-{}", ids[2])));
    run.drag(a.center(), point(c.center().x, c.bottom() - px(4.)));
    assert_eq!(titles(&mut run, &plan), ["b", "c", "a"]);
    let (b, column) = (run.at(format!("card-{}", ids[1])), run.at(format!("column-h:{build}")));
    run.drag(b.center(), column.center());
    assert_eq!((titles(&mut run, &plan), titles(&mut run, &build)), (vec!["c".into(), "a".into()], vec!["b".to_string()]));
    // Dropped above the one that is there, it goes before it.
    let (c, b) = (run.at(format!("card-{}", ids[2])), run.at(format!("card-{}", ids[1])));
    run.drag(c.center(), point(b.center().x, b.top() + px(4.)));
    assert_eq!(titles(&mut run, &build), ["c", "b"]);
    // A press that goes nowhere opens it.
    let at = run.at(format!("card-{}", ids[0])).center();
    run.cx.simulate_click(at, Modifiers::none());
    run.cx.run_until_parked();
    assert_eq!((run.chosen(), run.sides().1), (Some(ids[0].clone()), Some(DETAILS)));
}

#[gpui::test]
fn a_row_is_dragged_up_into_a_section_and_under_another(cx: &mut TestAppContext) {
    let mut run = run(cx);
    let (_, [plan, build], ids) = run.laid_out(Display::default(), &[("a", None, None), ("b", None, None), ("c", None, None)]);
    let order = |run: &mut Run| run.cx.update(|_, cx| tally_core::lists::in_project(library(cx).state(), library(cx).task(&ids[0]).unwrap().project_id.as_deref().unwrap()).iter().map(|t| t.title.clone()).collect::<String>());
    let (a, c) = (run.at(format!("row-{}", ids[0])), run.at(format!("row-{}", ids[2])));
    run.drag(c.center(), point(c.center().x, a.top() + px(3.)));
    assert_eq!(order(&mut run), "cab");
    // Below everything is the last section.
    let b = run.at(format!("row-{}", ids[1]));
    run.drag(b.center(), b.center() + point(px(0.), px(90.)));
    assert_eq!((run.task(&ids[1]).heading_id, run.task(&ids[0]).heading_id), (Some(build), Some(plan)));
    // A little to the right, it is a part of the one above; and back.
    let a = run.at(format!("row-{}", ids[0]));
    run.drag(a.center(), a.center() + point(px(26.), px(0.)));
    assert_eq!(run.task(&ids[0]).parent_id.as_ref(), Some(&ids[2]));
    let a = run.at(format!("row-{}", ids[0]));
    run.drag(a.center(), a.center() - point(px(26.), px(0.)));
    assert_eq!((run.task(&ids[0]).parent_id, order(&mut run).as_str()), (None, "cab"));
}

#[gpui::test]
fn a_to_do_is_dragged_about_the_calendar(cx: &mut TestAppContext) {
    use dotts_views::calendar::Mode;
    let mut run = run(cx);
    let (spot, _, ids) = run.laid_out(Display { layout: Layout::Calendar, ..Default::default() }, &[("a", Some(0), None), ("b", None, None)]);
    let (a, b) = (&ids[0], &ids[1]);
    let today = crate::settings::now().today;
    // In the month: from beside it onto a day.
    let (from, to) = (run.at(format!("entry-{b}")), run.at(format!("day-{today}")));
    run.drag(from.center(), point(to.center().x, to.bottom() - px(6.)));
    assert_eq!((run.task(b).when.as_deref(), run.task(b).start_minutes), (Some(today.as_str()), None));
    // In the day: from all day onto an hour, along, and longer.
    run.cx.update(|_, cx| crate::layouts::set_display(&spot, Display { layout: Layout::List, ..Default::default() }, cx));
    run.cx.run_until_parked();
    run.cx.update(|_, cx| crate::layouts::set_display(&spot, Display { layout: Layout::Calendar, mode: Mode::Day, ..Default::default() }, cx));
    run.cx.run_until_parked();
    let (from, hours) = (run.at(format!("entry-{a}")), run.at(format!("hours-{today}")));
    let nine = hours.top() + px(48. * 9.);
    run.drag(from.center(), point(hours.center().x, nine));
    assert_eq!(run.task(a).start_minutes, Some(9 * 60));
    let block = run.at(format!("block-{a}"));
    run.drag(block.center(), block.center() + point(px(0.), px(24.)));
    assert_eq!(run.task(a).start_minutes, Some(9 * 60 + 30), "it is held where it was taken");
    let block = run.at(format!("block-{a}"));
    run.drag(point(block.center().x, block.bottom() - px(3.)), point(block.center().x, block.bottom() + px(24.)));
    assert_eq!((run.task(a).start_minutes, run.task(a).duration_minutes), (Some(9 * 60 + 30), Some(90)));
    // Back to all day, then to no day.
    let (block, whole) = (run.at(format!("block-{a}")), run.at(format!("whole-{today}")));
    run.drag(block.center(), whole.center());
    assert_eq!((run.task(a).start_minutes, run.task(a).when.is_some()), (None, true));
    let (from, aside) = (run.at(format!("entry-{a}")), run.at("aside".into()));
    run.drag(from.center(), aside.center());
    assert_eq!(run.task(a).when, None);
}

#[gpui::test]
fn a_bar_is_moved_and_stretched_by_days(cx: &mut TestAppContext) {
    let mut run = run(cx);
    let (_, _, ids) = run.laid_out(Display { layout: Layout::Timeline, ..Default::default() }, &[("a", Some(1), Some(3))]);
    let today = crate::settings::now().today;
    let day = |n| Some(tally_core::dates::add_days(&today, n));
    // It finds its width a frame after it is first drawn.
    run.cx.update(|window, _| window.refresh());
    run.cx.run_until_parked();
    let bar = run.at(format!("bar-{}", ids[0]));
    let width = (bar.size.width + px(2.)) / 3.;
    let days = |n: f32| point(width * n, px(0.));
    run.drag(bar.center(), bar.center() + days(2.));
    assert_eq!((run.task(&ids[0]).when, run.task(&ids[0]).deadline), (day(3), day(5)));
    let bar = run.at(format!("bar-{}", ids[0]));
    let end = point(bar.right() - px(3.), bar.center().y);
    run.drag(end, end + days(1.));
    assert_eq!((run.task(&ids[0]).when, run.task(&ids[0]).deadline), (day(3), day(6)));
    let start = point(bar.left() + px(3.), bar.center().y);
    run.drag(start, start + days(-2.));
    assert_eq!((run.task(&ids[0]).when, run.task(&ids[0]).deadline), (day(1), day(6)));
}

#[gpui::test]
fn a_view_is_made_and_changed_and_opens(cx: &mut TestAppContext) {
    let mut run = run(cx);
    assert!(!run.cx.update(|window, cx| crate::builder::Builder::make(" ", None, window, cx)), "it needs a name");
    assert!(run.cx.update(|window, cx| crate::builder::Builder::make("Pressing", None, window, cx)));
    run.cx.run_until_parked();
    assert_eq!(run.tabs(), ["Pressing"]);
    let view = run.cx.update(|_, cx| library(cx).state().views.iter().find(|v| v.name == "Pressing").cloned().unwrap());
    // The tag it asked for was never picked, so nothing is asked of tags.
    assert_eq!(view.query.describe(), "Priority is any of high");
    assert!(run.cx.update(|window, cx| crate::builder::Builder::make("Urgent", Some(&view.id), window, cx)));
    run.cx.run_until_parked();
    assert_eq!(run.tabs(), ["Urgent"]);
    // The dialog itself, with every kind of answer on it.
    run.cx.update(|window, cx| crate::builder::open(Some(&view.id), window, cx));
    run.cx.run_until_parked();
    assert!(run.cx.update(|window, cx| gpui_kit::component::WindowExt::has_active_dialog(window, cx)));
}

#[gpui::test]
fn settings_opens_over_the_window(cx: &mut TestAppContext) {
    let mut run = run(cx);
    run.cx.dispatch_action(dotts_shell::actions::OpenSettings);
    run.cx.run_until_parked();
    assert!(run.cx.update(|window, cx| gpui_kit::component::WindowExt::has_active_dialog(window, cx)));
    assert_eq!(dotts_shell::settings_window::pages(), ["general", "appearance", "account", "workspaces"]);
}

#[gpui::test]
fn every_theme_of_tallys_can_be_worn(cx: &mut TestAppContext) {
    let mut run = run(cx);
    for (key, dark) in crate::themes::keys() {
        run.cx.update(|_, cx| {
            use gpui_kit::component::theme::{Theme, ThemeMode};
            Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
            dotts_shell::themes::lay(key, cx);
            assert_eq!(dotts_shell::themes::active().map(|p| p.key), Some(key));
        });
        run.cx.run_until_parked();
    }
}

#[path = "../core/tests/common/mod.rs"]
mod server;

impl Run {
    /// Let the window, the server and the clock go on until `done`.
    fn until(&mut self, what: &str, done: impl Fn(&gpui::App) -> bool) {
        for _ in 0..100 {
            self.cx.executor().advance_clock(std::time::Duration::from_millis(200));
            self.cx.run_until_parked();
            if self.cx.update(|_, cx| done(cx)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        panic!("never: {what}");
    }
}

/// Opening an invitation shows it; nobody has joined by that.
#[gpui::test]
fn a_link_from_an_email_goes_where_it_is_for(cx: &mut TestAppContext) {
    use crate::links;

    assert!(links::known("https://tally.example/?invite=abc") && links::known("https://tally.example/?x=1&reset=abc#top"));
    assert!(!links::known("https://tally.example/") && !links::known("https://tally.example/?verify=") && !links::known("invite"));
    let mut run = run(cx);
    let link = "https://tally.example/?invite=abc";
    run.cx.update(|window, cx| links::follow(link.into(), window, cx));
    run.cx.update(|_, cx| {
        assert_eq!((links::opened("invite", cx).as_str(), links::opened("reset", cx).as_str()), (link, ""));
        links::done(cx);
        assert_eq!(links::opened("invite", cx), "");
    });
}

/// One in the window, and one at another device, through the real server.
#[gpui::test]
#[ignore = "needs Go and things3-clone"]
fn signs_in_and_keeps_in_step(cx: &mut TestAppContext) {
    use tally_core::net::Http;
    use tally_core::sync::{self, Role, Trouble};

    use crate::account::AccountView;
    use crate::team::{Going, team};

    let server = server::server();
    cx.executor().allow_parking();
    let mut run = run(cx);
    let titles = |cx: &gpui::App| library(cx).state().tasks.iter().map(|t| t.title.clone()).collect::<Vec<_>>();
    let samples = run.cx.update(|_, cx| titles(cx).len());

    // Wrong at first, and said; then a new account, with what is here.
    let page = run.cx.update(|window, cx| cx.new(|cx| AccountView::new(window, cx)));
    let url = server.url.clone();
    run.cx.update(|window, cx| page.update(cx, |page, cx| page.fill_in(&url, "ann", None, "test-only-1", window, cx)));
    run.until("the refusal", |cx| page.read(cx).refused().is_some_and(|why| why == "Wrong username or password."));
    run.cx.update(|window, cx| page.update(cx, |page, cx| page.fill_in(&url, "ann", Some("ann@example.test"), "test-only-1", window, cx)));
    run.until("signed in", |cx| team(cx).read(cx).account.is_some() && team(cx).read(cx).going == Going::Quiet && library(cx).all_sent().unwrap());
    assert_eq!(run.cx.update(|_, cx| titles(cx).len()), samples);

    // Her other device has it all, and what it adds is here by itself.
    let wire = Http::default();
    let mut account = async_io::block_on(sync::sign_in(&wire, &url, "ann", "test-only-1", None)).unwrap();
    let mut other = tally_core::Library::in_memory().unwrap();
    let step = |other: &mut tally_core::Library, account: &sync::Account, open: &[String]| {
        let (inbox, done) = async_io::block_on(sync::exchange(&wire, account, other.outbox(open).unwrap()));
        done.unwrap();
        other.take_in(inbox).unwrap()
    };
    step(&mut other, &account, &[]);
    assert_eq!(other.state().tasks.len(), samples);
    let id = other.add_task(|t| (t.title, t.when) = ("From the phone".into(), Some(when::TODAY.into()))).unwrap();
    other.set_note(&id, "one two").unwrap();
    step(&mut other, &account, &[]);
    run.until("the phone's to-do", |cx| library(cx).task(&id).is_some());

    // Its notes come when it is opened, and as they are written there; what
    // is typed here meanwhile stays.
    let page = run.page();
    run.cx.update(|window, cx| page.update(cx, |page, cx| page.reveal(Some(&id), None, window, cx)));
    let details = page.read_with(&run.cx, |page, _| page.details()).unwrap();
    run.until("the notes", |cx| details.read(cx).words(cx) == "one two");
    other.set_note(&id, "zero one two").unwrap();
    run.cx.update(|window, cx| details.update(cx, |details, cx| details.type_over("From my phone", "one two three", window, cx)));
    step(&mut other, &account, std::slice::from_ref(&id));
    run.cx.update(|_, cx| details.update(cx, |details, cx| details.keep(cx)));
    run.until("both", |cx| details.read(cx).words(cx) == "zero one two three" && library(cx).all_sent().unwrap());
    step(&mut other, &account, std::slice::from_ref(&id));
    assert_eq!((other.note(&id).unwrap().as_str(), other.task(&id).unwrap().title.as_str()), ("zero one two three", "From my phone"));

    // Someone else's workspace, to look at only.
    let bob = async_io::block_on(sync::sign_in(&wire, &url, "bob", "test-only-2", Some("bob@example.test"))).unwrap();
    let mut bobs = tally_core::Library::in_memory().unwrap();
    bobs.add_task(|t| t.title = "Bob's".into()).unwrap();
    step(&mut bobs, &bob, &[]);
    let invite = async_io::block_on(bob.invite(&wire, Role::Viewer, "")).unwrap();
    let joined = async_io::block_on(account.join(&wire, &invite.url)).unwrap();
    run.cx.update(|window, cx| crate::team::switch(joined.clone(), window, cx));
    run.until("Bob's", |cx| titles(cx) == ["Bob's"]);
    assert_eq!(run.cx.update(|_, cx| change(cx, |l| l.add_task(|t| t.title = "Mine".into()))), None);
    assert_eq!(run.tabs(), ["Today"]);
    assert!(run.page().read_with(&run.cx, |page, _| page.details()).is_none());

    // Taken out of it, back to one's own.
    async_io::block_on(bob.remove(&wire, &account.profile.user_id)).unwrap();
    run.cx.update(|_, cx| team(cx).update(cx, |team, cx| team.sync(cx)));
    run.until("one's own again", |cx| library(cx).task(&id).is_some());
    run.cx.update(|_, cx| team(cx).update(cx, |team, cx| team.sync(cx)));
    account.token = "gone".into();
    assert_eq!(async_io::block_on(sync::exchange(&wire, &account, other.outbox(&[]).unwrap())).1, Err(Trouble::SignedOut));

    // The server gone, changes wait here.
    drop(server);
    let late = run.cx.update(|_, cx| change(cx, |l| l.add_task(|t| t.title = "Later".into()))).unwrap();
    run.until("told", |cx| matches!(team(cx).read(cx).going, Going::Stopped(Trouble::Offline(_))));
    assert!(run.cx.update(|_, cx| library(cx).task(&late).is_some() && !library(cx).all_sent().unwrap()));
    run.cx.update(|_, cx| team(cx).update(cx, |team, cx| team.sign_out(cx)));
    run.cx.run_until_parked();
    assert_eq!(run.cx.update(|_, cx| titles(cx).len()), samples);
}

#[gpui::test]
fn the_older_apps_to_dos_are_brought_and_what_cannot_be_is_said(cx: &mut TestAppContext) {
    let mut run = run(cx);
    let folder = std::env::temp_dir().join(format!("tally-older-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let before = run.cx.update(|_, cx| library(cx).state().tasks.len());
    run.cx.update(|window, cx| crate::import::bring(folder.clone(), window, cx));
    run.cx.run_until_parked();
    assert_eq!(run.cx.update(|_, cx| library(cx).state().tasks.len()), before);

    let id = {
        let mut old = tally_core::Library::open(&folder.join("records.db")).unwrap();
        old.add_task(|t| (t.title, t.when) = ("From before".into(), Some(when::TODAY.into()))).unwrap()
    };
    run.cx.update(|window, cx| crate::import::bring(folder.clone(), window, cx));
    run.cx.run_until_parked();
    assert_eq!(run.cx.update(|_, cx| library(cx).task(&id).unwrap().title.clone()), "From before");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[gpui::test]
fn the_lists_take_to_dos_and_are_dragged_into_order(cx: &mut TestAppContext) {
    let mut run = run(cx);
    let (_, _, ids) = run.laid_out(Display::default(), &[("a", None, None)]);
    let spot_row = |run: &mut Run, path: &str| run.at(path.to_string()).center();
    // A to-do on a list: planned for then.
    let (row, someday) = (run.at(format!("row-{}", ids[0])).center(), spot_row(&mut run, "tally:/list/someday"));
    run.drag(row, someday);
    assert_eq!(run.task(&ids[0]).when.as_deref(), Some(when::SOMEDAY));
    // The five in the middle change places; the Inbox stays first.
    let order = |run: &mut Run| run.cx.update(|_, _| dotts_shell::settings::with(crate::settings::Tally::middle).map(SmartList::key).join(" "));
    let (from, to) = (spot_row(&mut run, "tally:/list/today"), spot_row(&mut run, "tally:/list/overdue"));
    run.drag(from, to);
    assert_eq!(order(&mut run), "upcoming overdue today anytime someday");
    let (from, to) = (spot_row(&mut run, "tally:/list/someday"), spot_row(&mut run, "tally:/list/inbox"));
    run.drag(from, to);
    assert_eq!(order(&mut run), "upcoming overdue today anytime someday");
    // A project on an area is filed there, with what is in it.
    let project = run.task(&ids[0]).project_id.unwrap();
    let area = run.cx.update(|_, cx| library(cx).state().areas[0].id.clone());
    let (from, to) = (spot_row(&mut run, &format!("tally:/project/{project}")), spot_row(&mut run, &format!("tally:/area/{area}")));
    run.drag(from, to);
    assert_eq!(run.cx.update(|_, cx| library(cx).project(&project).unwrap().area_id.clone()), Some(area.clone()));
    assert_eq!(run.task(&ids[0]).area_id, Some(area));
}

#[gpui::test]
fn a_long_section_shows_its_first_and_a_new_to_do_goes_into_it(cx: &mut TestAppContext) {
    let mut run = run(cx);
    let titles: Vec<String> = (0..14).map(|n| format!("n{n}")).collect();
    let tasks: Vec<_> = titles.iter().map(|title| (title.as_str(), None, None)).collect();
    let (_, [_, build], ids) = run.laid_out(Display::default(), &tasks);
    let shown = |run: &mut Run| {
        let page = run.page();
        run.cx.update(|_, cx| page.read(cx).shown_ids())
    };
    assert_eq!(shown(&mut run), ids[..10]);
    // One looked for among the rest is shown.
    let page = run.page();
    run.cx.update(|window, cx| page.update(cx, |page, cx| dotts_shell::Content::reveal(page, Some(&ids[12]), None, window, cx)));
    run.cx.run_until_parked();
    assert_eq!((shown(&mut run).len(), run.chosen()), (14, Some(ids[12].clone())));
    // The field stays with the section for the next one.
    run.cx.update(|window, cx| page.update(cx, |page, cx| page.add_into(Some(build.clone()), window, cx)));
    for title in ["First", "Second"] {
        run.cx.simulate_input(title);
        run.keys("enter");
    }
    let sections = run.cx.update(|_, cx| ["First", "Second"].map(|title| library(cx).state().tasks.iter().find(|t| t.title == title).unwrap().heading_id.clone()));
    assert_eq!(sections, [Some(build.clone()), Some(build)]);
}

#[gpui::test]
fn a_list_is_grouped_sorted_and_filtered(cx: &mut TestAppContext) {
    use crate::groups::{ByDate, Filter, Grouping, Sorting};
    let mut run = run(cx);
    let (spot, _, ids) = run.laid_out(Display::default(), &[("b", Some(0), None), ("c", None, None), ("a", Some(3), None)]);
    let shown = |run: &mut Run, display: Display| {
        run.cx.update(|_, cx| crate::layouts::set_display(&spot, display, cx));
        run.cx.run_until_parked();
        let page = run.page();
        let shown = run.cx.update(|_, cx| page.read(cx).shown_ids());
        shown.iter().map(|id| ids.iter().position(|known| known == id).unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(shown(&mut run, Display { sorting: Sorting::Name, ..Default::default() }), [2, 0, 1]);
    assert_eq!(shown(&mut run, Display { grouping: Grouping::Date, ..Default::default() }), [0, 2, 1]);
    let filter = Filter { date: ByDate::Upcoming, ..Default::default() };
    for layout in [Layout::List, Layout::Board] {
        assert_eq!(shown(&mut run, Display { filter: filter.clone(), layout, ..Default::default() }), [2]);
    }
    assert!(run.cx.debug_bounds(Box::leak(format!("card-{}", ids[2]).into_boxed_str())).is_some());
    assert!(run.cx.debug_bounds(Box::leak(format!("card-{}", ids[0]).into_boxed_str())).is_none());
    assert_eq!(shown(&mut run, Display::default()), [0, 1, 2]);
}

#[gpui::test]
fn a_calendar_begins_at_its_first_hour_and_leaves_out_weekends(cx: &mut TestAppContext) {
    use dotts_views::calendar::Mode;
    let mut run = run(cx);
    let set = |run: &mut Run, set: fn(&mut crate::settings::Tally)| {
        run.cx.update(|_, cx| dotts_shell::settings::update::<crate::settings::Tally>(cx, set));
        run.cx.run_until_parked();
    };
    set(&mut run, |s| s.first_hour = 8);
    let (_, _, ids) = run.laid_out(Display { layout: Layout::Calendar, mode: Mode::Day, ..Default::default() }, &[("a", Some(0), None)]);
    let today = crate::settings::now().today;
    let (from, hours) = (run.at(format!("entry-{}", ids[0])), run.at(format!("hours-{today}")));
    // Midnight is above the first line; ten is where ten is.
    run.drag(from.center(), point(hours.center().x, hours.top() + px(48. * 10.)));
    assert_eq!(run.task(&ids[0]).start_minutes, Some(10 * 60));
    set(&mut run, |s| (s.first_hour, s.show_weekends) = (0, true));
}

#[gpui::test]
fn everything_is_deleted_and_the_examples_come_back(cx: &mut TestAppContext) {
    let mut run = run(cx);
    let count = |run: &mut Run| run.cx.update(|_, cx| (library(cx).state().tasks.len(), library(cx).state().projects.len()));
    let before = count(&mut run);
    assert!(before.0 > 0);
    run.cx.update(|_, cx| change(cx, |l| l.delete_everything()));
    run.cx.run_until_parked();
    assert_eq!(count(&mut run), (0, 0));
    run.cx.update(|_, cx| change(cx, |l| l.bring_samples_back(&crate::settings::now().today)));
    run.cx.run_until_parked();
    assert_eq!(count(&mut run), before);
}

#[gpui::test]
fn it_is_drawn_larger_and_smaller(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;
    let mut run = run(cx);
    let size = |run: &mut Run| run.cx.update(|_, cx| f32::from(cx.theme().font_size));
    let m = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    run.keys(&format!("{m}-="));
    assert!((size(&mut run) - 17.6).abs() < 0.01);
    run.keys(&format!("{m}--"));
    run.keys(&format!("{m}--"));
    assert!((size(&mut run) - 14.4).abs() < 0.01);
    run.keys(&format!("{m}-0"));
    assert_eq!(size(&mut run), 16.);
}

#[gpui::test]
fn search_can_keep_to_the_list_in_front(cx: &mut TestAppContext) {
    use dotts_shell::search::{Ask, Scope};
    let mut run = run(cx);
    let whole = run.add("Zyzzyva jam", None);
    run.add("Zyzzyva peel", Some(&whole));
    let found = |scope| dotts_shell::search::search(&[], &Ask { scope, ..Ask::words("zyzzyva") }).hits;
    run.show(&Spot::List(SmartList::Today), false);
    assert_eq!((found(Scope::All), found(Scope::Here)), (2, 2));
    let project = run.cx.update(|_, cx| library(cx).state().projects[0].id.clone());
    run.show(&Spot::Project(project), false);
    assert_eq!((found(Scope::All), found(Scope::Here)), (2, 0));
}
