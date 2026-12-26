//! Tally's window: its lists, pages and settings put into the shared app
//! shell (dotts-shell). The to-dos themselves are `tally-core`'s.

pub mod book;
mod details;
mod builder;
mod drops;
mod groups;
mod layouts;
mod lists;
mod looks;
mod menus;
mod page;
mod rows;
mod search;
mod settings;
mod spot;
mod import;
mod team;
mod account;
mod workspaces;
mod themes;
#[cfg(test)]
mod window_tests;

use dotts_shell::workspace::DocumentWorkspace;
use dotts_shell::workspace::prelude::*;
use dotts_shell::{DocumentType, PanelKind, Side, registry};
use gpui_kit::component::Root;
use gpui_kit::*;

static ASSETS: include_dir::Dir<'static> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/assets");

pub static APP: dotts_shell::AppInfo = dotts_shell::AppInfo {
    name: "Tally",
    config_folder: "tally",
    legacy_config_folders: &[],
    env_prefix: "TALLY",
    persist: !cfg!(test),
    assets: Some(&ASSETS),
};

/// Everything before there is a window.
pub fn boot(cx: &mut App) {
    dotts_shell::app::describe(&APP);
    dotts_shell::init(cx);
    register();
    if let Err(error) = cx.text_system().add_fonts(dotts_shell::assets::fonts()) {
        log::warn!("tally: the fonts would not load: {error}");
    }
    gpui_kit::init(cx);
    dotts_shell::workspace::bind_keys(cx);
    dotts_shell::workspace::bind_document_keys(cx);
    page::bind_keys(cx);
    dotts_shell::themes::lay(&dotts_shell::themes::wanted(), cx);
    book::open(cx);
}

/// What Tally puts into the shell. Once a process.
fn register() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        registry::register_panel(PanelKind { id: lists::LISTS, title: "Lists", icon: "list-todo", side: Side::Left });
        registry::register_panel(PanelKind { id: details::DETAILS, title: "Details", icon: "info", side: Side::Right });
        registry::register_document_type(DocumentType::new("list", "List").icon("list-todo").places(spot::place).first_panels(lists::LISTS, None).opens_with(page::open));
        lists::provide();
        themes::register();
        settings::register_pages();
        search::register();
    });
}

pub fn run() {
    gpui_kit::application().with_assets(dotts_shell::assets::Assets).run(|cx| {
        boot(cx);
        if !dotts_shell::app::in_background() {
            cx.activate(true);
        }
        open_window(cx);
    });
}

fn open_window(cx: &mut App) {
    let bounds = dotts_shell::window::bounds(dotts_shell::window::DEFAULT_SIZE, cx);
    cx.spawn(async move |cx| {
        let window = cx.open_window(dotts_shell::window::options(bounds), |window, cx| {
            let workspace = workspace(window, cx);
            cx.new(|cx| Root::new(workspace, window, cx))
        });
        window.await?.update(cx, |_, window, _| dotts_shell::window::present(window))?;
        anyhow::Ok(())
    })
    .detach();
}

/// The shell's workspace on the lists it was left with, or on Today.
fn workspace(window: &mut Window, cx: &mut App) -> Entity<DocumentWorkspace> {
    let lists_open = dotts_shell::settings::shell(|s| s.sidebar_open);
    let workspace = cx.new(|cx| DocumentWorkspace::new(window, cx));
    cx.set_global(Front(workspace.downgrade()));
    // Other to-dos altogether: what was in front is not among them.
    window.subscribe(&book::book(cx), cx, |_, _: &book::Replaced, window, cx| {
        // Once what was asked for them is over: it may be a page's own.
        window.defer(cx, |window, cx| show(&spot::Spot::List(tally_core::lists::SmartList::Today), false, window, cx));
    })
    .detach();
    // A page brought to the front has the keys, for its list to be
    // moved in: the shell leaves them with the tab that was there, or
    // takes them itself.
    let mut last = None;
    window.observe(&workspace, cx, move |workspace, window, cx| {
        let shell = workspace.read(cx);
        let shell_focus = shell.focus_handle.clone();
        let Ok(page) = shell.front_content(cx).1.view().downcast::<page::Page>() else { return };
        let came = last.replace(page.entity_id()) != Some(page.entity_id());
        let focus = page.focus_handle(cx);
        if (came || shell_focus.is_focused(window)) && !focus.contains_focused(window, cx) {
            window.focus(&focus, cx);
        }
    })
    .detach();
    workspace.update(cx, |_, cx| {
        // After the shell has opened its tabs again.
        cx.defer_in(window, move |workspace, window, cx| {
            if workspace.front_is_blank(cx) {
                workspace.open(spot::Spot::List(tally_core::lists::SmartList::Today).path(), window, cx);
            }
            // The blank tab a window starts on asks for Files, which Tally
            // has none of, and that leaves the left with nothing.
            if lists_open && workspace.shell.panels.left().is_none() {
                workspace.shell.panels.show(lists::LISTS);
                cx.notify();
            }
            // For a capture: `TALLY_SHOW=tally:/project/<id>#<to-do>`.
            if let Some(show) = dotts_shell::app::var("SHOW") {
                let (path, task) = show.split_once('#').map_or((show.as_str(), None), |(path, task)| (path, Some(task)));
                workspace.open_path(path.into(), window, cx);
                let (_, content) = workspace.front_content(cx);
                content.reveal(task, None, window, cx);
            }
        });
    });
    workspace
}

struct Front(WeakEntity<DocumentWorkspace>);
impl Global for Front {}

/// Show `spot`: in the tab in front, or in one of its own.
fn show(spot: &spot::Spot, own_tab: bool, window: &mut Window, cx: &mut App) {
    let Some(workspace) = cx.try_global::<Front>().and_then(|front| front.0.upgrade()) else { return };
    let path = spot.path();
    workspace.update(cx, |workspace, cx| if own_tab { workspace.open_in_tab(path, window, cx) } else { workspace.open_path(path, window, cx) });
}

/// The list in front.
fn front(cx: &App) -> Option<spot::Spot> {
    let workspace = cx.try_global::<Front>()?.0.upgrade()?;
    spot::Spot::from_path(&workspace.read(cx).front_path(cx)?)
}
