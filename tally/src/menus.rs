//! The menus a to-do has, on its row and in its details, and the small
//! dialogs that ask for a name or for a yes.

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, WindowExt as _};
use gpui_kit::*;
use tally_core::dates::{self, Now};
use tally_core::lists::SmartList;
use tally_core::model::{Priority, Status, Task, when};

use crate::book::{change, library};
use crate::spot::Spot;
use crate::{looks, settings};
use dotts_shell::icons::FileIcon;

pub fn item(label: impl Into<SharedString>, icon: &'static str, act: impl Fn(&mut Window, &mut App) + 'static) -> PopupMenuItem {
    PopupMenuItem::new(label).icon(Icon::new(FileIcon(icon))).on_click(move |_, window, cx| act(window, cx))
}

fn edit(id: &str, set: impl Fn(&mut Task) + 'static) -> impl Fn(&mut Window, &mut App) + 'static {
    let id = id.to_string();
    move |_, cx| {
        change(cx, |library| library.edit_task(&id, |task| set(task)));
    }
}

/// A day or a bucket. A time of day goes with the day it was for.
fn plan(id: &str, when: Option<String>) -> impl Fn(&mut Window, &mut App) + 'static {
    edit(id, move |task| set_when(task, when.clone()))
}

pub fn set_when(task: &mut Task, when: Option<String>) {
    if when.as_deref().is_none_or(|w| w == when::SOMEDAY) {
        (task.start_minutes, task.duration_minutes) = (None, None);
    }
    task.when = when;
}

pub fn when_name(when: Option<&str>, now: &Now) -> String {
    match when {
        None => "No date".into(),
        Some(when::TODAY) => "Today".into(),
        Some(when::EVENING) => "This Evening".into(),
        Some(when::SOMEDAY) => "Someday".into(),
        Some(day) => dates::relative(day, now),
    }
}

/// Today, This Evening, Tomorrow, Next Week, Someday, no date.
pub fn whens(now: &Now) -> Vec<(&'static str, &'static str, Option<String>)> {
    vec![
        ("Today", looks::list(SmartList::Today).0, Some(when::TODAY.into())),
        ("This Evening", "moon", Some(when::EVENING.into())),
        ("Tomorrow", "sun", Some(dates::add_days(&now.today, 1))),
        ("In a week", "calendar-days", Some(dates::add_days(&now.today, 7))),
        ("Someday", looks::list(SmartList::Someday).0, Some(when::SOMEDAY.into())),
        ("No date", "x", None),
    ]
}

pub fn priorities(mut menu: PopupMenu, task: &Task) -> PopupMenu {
    for priority in Priority::ALL {
        menu = menu.item(
            PopupMenuItem::new(priority.label())
                .icon(Icon::new(FileIcon("flag")).text_color(looks::priority(priority)))
                .checked(task.priority == Some(priority))
                .on_click({
                    let set = edit(&task.id, move |task| task.priority = Some(priority));
                    move |_, window, cx| set(window, cx)
                }),
        );
    }
    menu.item(item("No priority", "x", edit(&task.id, |task| task.priority = None)))
}

/// The Inbox, and every project under its area.
pub fn moves(mut menu: PopupMenu, task: &Task, cx: &App) -> PopupMenu {
    let library = library(cx);
    // It keeps its day, which only the Inbox itself has none of.
    let out = edit(&task.id, |task| (task.project_id, task.area_id, task.heading_id, task.parent_id) = (None, None, None, None));
    menu = menu.scrollable(true).max_h(px(420.)).item(item("Inbox", "inbox", out));
    let areas = library.state().areas.iter().map(Some).chain([None]);
    for area in areas {
        let id = area.map(|a| a.id.as_str());
        let mut projects: Vec<_> = library.state().projects.iter().filter(|p| p.area_id.as_deref() == id && p.status == Status::Open).collect();
        projects.sort_by(|a, b| a.order.unwrap_or(0.).total_cmp(&b.order.unwrap_or(0.)));
        if projects.is_empty() {
            continue;
        }
        menu = menu.separator();
        if let Some(area) = area {
            menu = menu.label(area.name.clone());
        }
        for project in projects {
            let (id, spot) = (task.id.clone(), Spot::Project(project.id.clone()));
            let go = move |_: &mut Window, cx: &mut App| _ = change(cx, |l| crate::drops::put(l, &id, &spot, &settings::now()));
            let name = if project.emoji.is_empty() { project.name.clone() } else { format!("{} {}", project.emoji, project.name) };
            menu = menu.item(PopupMenuItem::new(name).icon(Icon::new(FileIcon("hash")).text_color(looks::colour(&project.color, cx))).checked(task.project_id.as_ref() == Some(&project.id)).on_click(move |_, window, cx| go(window, cx)));
        }
    }
    menu
}

/// Everything that can be done to a to-do in one go: its row's right click.
pub fn task(menu: PopupMenu, id: &str, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let Some(task) = library(cx).task(id).cloned() else { return menu };
    let now = settings::now();
    let mut menu = menu;
    if task.is_trashed() {
        return menu.item(item("Put back", "undo-2", status(id, Status::Open)));
    }
    for (name, icon, when) in whens(&now) {
        menu = menu.item(item(name, icon, plan(id, when)));
    }
    let (first, second) = (task.clone(), task.clone());
    let canceled = task.status == Status::Canceled;
    menu.separator()
        .submenu("Priority", window, cx, move |menu, _, _| priorities(menu, &first))
        .submenu("Move to", window, cx, move |menu, _, cx| moves(menu, &second, cx))
        .separator()
        .item(item(if canceled { "Not canceled" } else { "Cancel" }, "circle-slash", status(id, if canceled { Status::Open } else { Status::Canceled })))
        .item(item("Move to Trash", "trash", status(id, Status::Trashed)))
}

pub fn status(id: &str, status: Status) -> impl Fn(&mut Window, &mut App) + 'static {
    let id = id.to_string();
    move |_, cx| {
        change(cx, |library| library.set_status(&id, status));
    }
}

/// Ask for a name; nothing happens for none.
pub fn ask_name(title: &'static str, now: &str, done: impl Fn(String, &mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) {
    ask_words(title, "Name", now, false, done, window, cx);
}

/// Ask for a line of words, or for none where that means something.
pub fn ask_words(title: &'static str, about: &'static str, now: &str, or_none: bool, done: impl Fn(String, &mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) {
    let input = cx.new(|cx| InputState::new(window, cx).default_value(now.to_string()).placeholder(about));
    let done = std::rc::Rc::new(done);
    let field = input.clone();
    dotts_shell::wake::open_dialog(window, cx, move |dialog, _, _| {
        let (field, done) = (field.clone(), done.clone());
        dialog.title(title).w(px(380.)).child(Input::new(&field)).footer(dotts_shell::wake::ok_cancel_footer("Save")).on_ok(move |_, window, cx| {
            let name = field.read(cx).value().trim().to_string();
            if name.is_empty() && !or_none {
                return false;
            }
            done(name, window, cx);
            true
        })
    });
    input.update(cx, |input, cx| {
        input.focus(window, cx);
        input.select_all(window, cx);
    });
}

/// The first sign of `words`: an emoji is often several characters.
pub fn one_sign(words: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation as _;
    words.graphemes(true).next().unwrap_or_default().into()
}

/// Ask for any colour at all, as `#rrggbb`.
pub fn ask_colour(now: &str, done: impl Fn(String, &mut App) + 'static, window: &mut Window, cx: &mut App) {
    let start = looks::colour(now, cx);
    let state = cx.new(|cx| ColorPickerState::new(window, cx).default_value(start));
    let featured: Vec<Hsla> = looks::COLOURS.iter().map(|(_, hex)| looks::colour(hex, cx)).collect();
    let done = std::rc::Rc::new(done);
    dotts_shell::wake::open_dialog(window, cx, move |dialog, _, _| {
        let (state, done) = (state.clone(), done.clone());
        dialog.title("Colour").w(px(320.)).child(ColorPicker::new(&state).featured_colors(featured.clone()).label("Choose a colour")).footer(dotts_shell::wake::ok_cancel_footer("Save")).on_ok(move |_, _, cx| {
            if let Some(colour) = state.read(cx).value() {
                done(looks::hex(colour), cx);
            }
            true
        })
    });
}

/// What can be done to a saved view.
pub fn view(menu: PopupMenu, id: &str) -> PopupMenu {
    let (edit, delete) = (id.to_string(), id.to_string());
    menu.item(item("Edit View", "pencil", move |window, cx| crate::builder::open(Some(&edit), window, cx))).separator().item(item("Delete View", "trash", move |window, cx| {
        delete_view(&delete, window, cx);
    }))
}

pub fn delete_view(id: &str, window: &mut Window, cx: &mut App) {
    let id = id.to_string();
    confirm("Delete this view?", "The to-dos in it are kept. This can’t be undone.", "Delete View", move |_, cx| _ = change(cx, |l| l.delete_view(&id)), window, cx);
}

/// Ask before what cannot be undone.
pub fn confirm(title: impl Into<SharedString>, about: impl Into<SharedString>, act: &'static str, done: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) {
    let (title, about, done) = (title.into(), about.into(), std::rc::Rc::new(done));
    dotts_shell::wake::open_dialog(window, cx, move |dialog, _, _| {
        let done = done.clone();
        dialog.title(title.clone()).w(px(400.)).child(about.clone()).footer(dotts_shell::wake::ok_cancel_footer(act)).on_ok(move |_, window, cx| {
            done(window, cx);
            true
        })
    });
}

/// Say what went wrong when a change is not kept.
pub fn say_failures(window: &mut Window, cx: &mut App) -> Subscription {
    let book = crate::book::book(cx);
    window.subscribe(&book, cx, |_, failed: &crate::book::Failed, window, cx| window.push_notification(failed.0.clone(), cx))
}
