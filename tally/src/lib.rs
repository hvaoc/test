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
// Only a browser opens one so far.
#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
mod links;
mod workspaces;
#[cfg(target_family = "wasm")]
mod web;
mod themes;
mod add;
mod find;
mod sheets;
mod touch;
#[cfg(any(target_os = "ios", target_os = "android"))]
mod phone;
#[cfg(test)]
mod phone_tests;
#[cfg(test)]
mod window_tests;

use dotts_shell::compact::{self, AdaptiveWorkspace};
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
    dotts_shell::app::keep_in_browser();
    dotts_shell::init(cx);
    register();
    #[cfg(target_family = "wasm")]
    web::add_fonts(cx);
    if let Err(error) = cx.text_system().add_fonts(dotts_shell::assets::fonts()) {
        log::warn!("tally: the fonts would not load: {error}");
    }
    gpui_kit::init(cx);
    dotts_shell::workspace::bind_keys(cx);
    dotts_shell::workspace::bind_document_keys(cx);
    page::bind_keys(cx);
    view_menu(cx);
    dotts_shell::app::keys_of_this_machine(cx);
    if dotts_shell::app::in_background() {
        // A window behind others is not drawn again, so what fades in for a
        // capture would stay unseen.
        cx.set_reduce_motion(true);
    }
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

actions!(tally, [ZoomIn, ZoomOut, ActualSize]);

/// How large everything is, under View and on ⌘+, ⌘− and ⌘0.
fn view_menu(cx: &mut App) {
    let [larger, plus, smaller, actual] = if cfg!(target_os = "macos") { ["cmd-=", "cmd-+", "cmd--", "cmd-0"] } else { ["ctrl-=", "ctrl-+", "ctrl--", "ctrl-0"] };
    cx.bind_keys([
        KeyBinding::new(larger, ZoomIn, None),
        KeyBinding::new(plus, ZoomIn, None),
        KeyBinding::new(smaller, ZoomOut, None),
        KeyBinding::new(actual, ActualSize, None),
    ]);
    cx.on_action(|_: &ZoomIn, cx| settings::zoom(Some(0.1), cx));
    cx.on_action(|_: &ZoomOut, cx| settings::zoom(Some(-0.1), cx));
    cx.on_action(|_: &ActualSize, cx| settings::zoom(None, cx));
    let mut menus = dotts_shell::workspace::document_menus();
    if let Some(view) = menus.iter_mut().find(|menu| menu.name == "View") {
        view.items.extend([MenuItem::separator(), MenuItem::action("Zoom In", ZoomIn), MenuItem::action("Zoom Out", ZoomOut), MenuItem::action("Actual Size", ActualSize)]);
    }
    cx.set_menus(menus);
}

/// Draw everything as large as was chosen.
fn draw_at_size(cx: &mut App) {
    use gpui_kit::component::theme::Theme;
    let size = px(16. * dotts_shell::settings::with(|s: &settings::Tally| s.zoom));
    if Theme::global(cx).font_size != size {
        Theme::global_mut(cx).font_size = size;
        cx.refresh_windows();
    }
}

#[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
pub fn run() {
    gpui_kit::application().with_assets(dotts_shell::assets::Assets).run(|cx| {
        boot(cx);
        if !dotts_shell::app::in_background() {
            cx.activate(true);
        }
        open_window(cx);
    });
}

/// Whether a narrow window is a phone's: in a browser it may be one, and on
/// a computer `TALLY_PHONE=1` tries it out.
fn narrows() -> bool {
    cfg!(target_family = "wasm") || dotts_shell::app::has("PHONE")
}

#[cfg_attr(any(target_os = "ios", target_os = "android"), allow(dead_code))]
fn open_window(cx: &mut App) {
    let mut bounds = dotts_shell::window::bounds(dotts_shell::window::DEFAULT_SIZE, cx);
    let (opens, was) = dotts_shell::settings::with(|s: &settings::Tally| (s.window, s.window_was));
    // A capture says how large it is.
    let opens = if dotts_shell::window::forced_size().is_some() { settings::Opens::Usual } else { opens };
    if let (settings::Opens::Last, Some([x, y, w, h])) = (opens, was) {
        let last = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        // Not on a display that is no longer there.
        if cx.displays().iter().any(|display| display.bounds().intersects(&last)) {
            bounds = last;
        }
    }
    cx.spawn(async move |cx| {
        let mut options = dotts_shell::window::options(bounds);
        if narrows() {
            options.window_min_size = None;
        }
        if opens == settings::Opens::Full {
            options.window_bounds = Some(WindowBounds::Maximized(bounds));
        }
        let window = cx.open_window(options, |window, cx| {
            draw_at_size(cx);
            let root: AnyView = if narrows() {
                let (workspace, layout) = (workspace(window, cx), touch::layout());
                cx.new(|cx| AdaptiveWorkspace::over(workspace, layout, window, cx)).into()
            } else {
                workspace(window, cx).into()
            };
            cx.new(|cx| Root::new(root, window, cx))
        });
        window.await?.update(cx, |_, window, _cx| {
            dotts_shell::window::present(window);
            #[cfg(target_family = "wasm")]
            window.on_next_frame(|window, _| window.on_next_frame(|_, _| web::ready()));
            #[cfg(target_family = "wasm")]
            if let Some(link) = web::link() {
                links::follow(link, window, _cx);
            }
        })?;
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
    cx.observe_global::<dotts_shell::settings::SettingsGlobal>(draw_at_size).detach();
    if touch::is_touch(window, cx) {
        workspace.update(cx, |workspace, _| workspace.shell_mut().left_over_under = touch::UPRIGHT);
    }
    workspace.update(cx, |_, cx| {
        let mut keeping: Option<gpui_kit::Task<()>> = None;
        cx.observe_window_bounds(window, move |_, window, cx| {
            let WindowBounds::Windowed(now) = window.window_bounds() else { return };
            let now = [now.origin.x, now.origin.y, now.size.width, now.size.height].map(f32::from);
            // Once it has come to rest.
            drop(keeping.take());
            keeping = Some(cx.spawn(async move |_, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                cx.update(|cx| {
                    if dotts_shell::settings::with(|s: &settings::Tally| s.window_was) != Some(now) {
                        dotts_shell::settings::update::<settings::Tally>(cx, |s| s.window_was = Some(now));
                    }
                });
            }));
        })
        .detach();
    });
    let mut last = None;
    window.observe(&workspace, cx, move |workspace, window, cx| {
        let shell = workspace.read(cx);
        let shell_focus = shell.focus_handle.clone();
        let Ok(page) = shell.front_content(cx).1.view().downcast::<page::Page>() else { return };
        search::in_front(&page.read(cx).spot);
        let came = last.replace(page.entity_id()) != Some(page.entity_id());
        let focus = page.focus_handle(cx);
        // On a phone what is on show has the keys: a sheet, a new to-do.
        let keys = !dotts_shell::compact::is_compact(window, cx);
        if keys && (came || shell_focus.is_focused(window)) && !focus.contains_focused(window, cx) {
            window.focus(&focus, cx);
        }
    })
    .detach();
    workspace.update(cx, |_, cx| {
        // After the shell has opened its tabs again.
        cx.defer_in(window, move |workspace, window, cx| {
            // A phone starts on Home.
            if workspace.front_is_blank(cx) && !compact::is_compact(window, cx) {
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
    if compact::is_compact(window, cx) {
        return compact::open(path, window, cx);
    }
    workspace.update(cx, |workspace, cx| if own_tab { workspace.open_in_tab(path, window, cx) } else { workspace.open_path(path, window, cx) });
}

/// The list in front.
fn front(cx: &App) -> Option<spot::Spot> {
    let workspace = cx.try_global::<Front>()?.0.upgrade()?;
    spot::Spot::from_path(&workspace.read(cx).front_path(cx)?)
}

/// Show `spot` with one of its to-dos in hand.
fn show_task(spot: &spot::Spot, task: Option<&str>, window: &mut Window, cx: &mut App) {
    show(spot, false, window, cx);
    let Some(task) = task.map(String::from) else { return };
    // Once it is the page in front.
    window.defer(cx, move |window, cx| {
        let Some(workspace) = cx.try_global::<Front>().and_then(|front| front.0.upgrade()) else { return };
        let content = workspace.update(cx, |workspace, cx| workspace.front_content(cx).1);
        content.reveal(Some(&task), None, window, cx);
    });
}
