//! Bringing the older app's to-dos in: a button in Settings. Nothing looks
//! at the older app's folder before it is pressed.

use std::path::PathBuf;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;

use crate::book::change;
use crate::{menus, team};

/// Where the older app keeps its to-dos. A private instance has one of its
/// own beside its settings, and never sees the person's.
fn folder() -> Option<PathBuf> {
    let private = std::env::var_os("TALLY_CONFIG_DIR").map(PathBuf::from);
    Some(private.or_else(dirs::config_dir)?.join("ThingsClone"))
}

pub fn ask(window: &mut Window, cx: &mut App) {
    let to = team::account(cx).map_or("They are added to what is here".to_string(), |account| format!("They are added to the workspace {}, where everyone in it sees them", account.workspace.name));
    let about = format!("{to}. The older app keeps its own copy, unchanged.");
    menus::confirm("Bring in the older app’s to-dos?", about, "Import", |window, cx| match folder() {
        Some(folder) => bring(folder, window, cx),
        None => window.push_notification(Notification::error("This device has no folder the older app could be in."), cx),
    }, window, cx);
}

pub fn bring(folder: PathBuf, window: &mut Window, cx: &mut App) {
    // A failure is said by whoever listens to the book.
    let Some(brought) = change(cx, |library| library.bring_old(&folder)) else { return };
    team::take(&brought.settings, cx);
    let many = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    window.push_notification(Notification::success(format!("Brought in {} and {}.", many(brought.tasks, "to-do"), many(brought.projects, "project"))), cx);
}
