//! Bringing the older app's to-dos in: a button in Settings. Nothing looks
//! at the older app's folder before it is pressed.

#[cfg(not(target_family = "wasm"))]
use std::path::PathBuf;

#[cfg(not(target_family = "wasm"))]
use gpui_kit::component::WindowExt as _;
#[cfg(not(target_family = "wasm"))]
use gpui_kit::component::notification::Notification;
use gpui_kit::*;

use crate::book::change;
use crate::{menus, team};

#[cfg(not(target_family = "wasm"))]
/// Where the older app keeps its to-dos. A private instance has one of its
/// own beside its settings, and never sees the person's.
fn folder() -> Option<PathBuf> {
    let private = std::env::var_os("TALLY_CONFIG_DIR").map(PathBuf::from);
    Some(private.or_else(dirs::config_dir)?.join("ThingsClone"))
}

#[cfg(not(target_family = "wasm"))]
pub fn ask(window: &mut Window, cx: &mut App) {
    let to = team::account(cx).map_or("They are added to what is here".to_string(), |account| format!("They are added to the workspace {}, where everyone in it sees them", account.workspace.name));
    let about = format!("{to}. The older app keeps its own copy, unchanged.");
    menus::confirm("Bring in the older app’s to-dos?", about, "Import", |window, cx| match folder() {
        Some(folder) => bring(folder, window, cx),
        None => window.push_notification(Notification::error("This device has no folder the older app could be in."), cx),
    }, window, cx);
}

#[cfg(not(target_family = "wasm"))]
pub fn bring(folder: PathBuf, window: &mut Window, cx: &mut App) {
    // A failure is said by whoever listens to the book.
    let Some(brought) = change(cx, |library| library.bring_old(&folder)) else { return };
    team::take(&brought.settings, cx);
    let many = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    window.push_notification(Notification::success(format!("Brought in {} and {}.", many(brought.tasks, "to-do"), many(brought.projects, "project"))), cx);
}

fn shared(cx: &App) -> String {
    team::account(cx).map_or(String::new(), |account| format!(" This is for everyone in the workspace {}.", account.workspace.name))
}

pub fn ask_samples(window: &mut Window, cx: &mut App) {
    let about = format!("They are added to what is here. Any example you changed is as it was at first again.{}", shared(cx));
    menus::confirm("Add the example to-dos?", about, "Add", |_, cx| _ = change(cx, |l| l.bring_samples_back(&crate::settings::now().today)), window, cx);
}

pub fn ask_wipe(window: &mut Window, cx: &mut App) {
    let about = format!("Every to-do, project, area, view and tag goes, with the Logbook and the Trash.{} This can’t be undone.", shared(cx));
    menus::confirm("Delete everything?", about, "Delete Everything", |_, cx| _ = change(cx, |l| l.delete_everything()), window, cx);
}
