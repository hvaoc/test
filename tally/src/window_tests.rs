//! The window, headless: Tally's lists and pages in the shell's workspace,
//! worked with keys as a person does.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard};

use dotts_shell::workspace::DocumentWorkspace;
use dotts_shell::workspace::prelude::*;
use gpui::{Entity, Focusable as _, TestAppContext, VisualTestContext};
use tally_core::lists::SmartList;
use tally_core::model::{Status, when};

use crate::book::{change, library};
use crate::details::DETAILS;
use crate::lists::LISTS;
use crate::page::Page;
use crate::spot::Spot;

/// The search reads one state for the whole process: one window at a time.
static ALONE: Mutex<()> = Mutex::new(());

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
fn settings_opens_over_the_window(cx: &mut TestAppContext) {
    let mut run = run(cx);
    run.cx.dispatch_action(dotts_shell::actions::OpenSettings);
    run.cx.run_until_parked();
    assert!(run.cx.update(|window, cx| gpui_kit::component::WindowExt::has_active_dialog(window, cx)));
    assert_eq!(dotts_shell::settings_window::pages(), ["general", "appearance"]);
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
