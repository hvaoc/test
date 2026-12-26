//! The colours and icons that mean something, the same in every theme.

use gpui_kit::*;
use tally_core::lists::SmartList;
use tally_core::model::Priority;

/// An icon of the shell's set, or of `assets/icons/ui`, and its colour.
pub fn list(list: SmartList) -> (&'static str, Hsla) {
    let (icon, colour) = match list {
        SmartList::Inbox => ("inbox", 0x5b6b7b),
        SmartList::Today => ("star", 0xf5c518),
        SmartList::Upcoming => ("calendar-days", 0xe8554e),
        SmartList::Overdue => ("circle-alert", 0xd0342c),
        SmartList::Anytime => ("layers", 0x1f9d55),
        SmartList::Someday => ("archive", 0xc39a3f),
        SmartList::Logbook => ("list-checks", 0x1f9d55),
        SmartList::Trash => ("trash", 0x9a9aa0),
    };
    (icon, rgb(colour).into())
}

pub fn priority(priority: Priority) -> Hsla {
    rgb(match priority {
        Priority::High => 0xc04f43,
        Priority::Medium => 0xde8d35,
        Priority::Low => 0x3b6ed9,
    })
    .into()
}

pub fn late() -> Hsla {
    rgb(0xe8554e).into()
}

/// What a project or an area can be coloured.
pub const COLOURS: [(&str, &str); 12] = [
    ("Blue", "#2b6fff"),
    ("Sky", "#00b8d4"),
    ("Teal", "#00897b"),
    ("Green", "#1f9d55"),
    ("Lime", "#7cb342"),
    ("Amber", "#f5a623"),
    ("Orange", "#ff8c42"),
    ("Red", "#e8554e"),
    ("Pink", "#e84393"),
    ("Purple", "#9b59b6"),
    ("Indigo", "#3949ab"),
    ("Slate", "#546e7a"),
];

pub fn colour(hex: &str, cx: &App) -> Hsla {
    use gpui_kit::component::ActiveTheme as _;
    dotts_shell::colour::parse_colour(hex).unwrap_or(cx.theme().primary)
}

/// What a saved view can be shown by: the older apps' names for them, which
/// a view keeps, and our own.
pub const VIEW_ICONS: [(&str, &str); 12] = [
    ("bookmark-outline", "bookmark"),
    ("funnel-outline", "funnel"),
    ("filter-outline", "list-filter"),
    ("flash-outline", "zap"),
    ("flame-outline", "flame"),
    ("star-outline", "star"),
    ("flag-outline", "flag"),
    ("pricetag-outline", "tag"),
    ("time-outline", "clock"),
    ("calendar-outline", "calendar-days"),
    ("rocket-outline", "rocket"),
    ("sparkles-outline", "sparkles"),
];

pub fn view(name: &str) -> &'static str {
    VIEW_ICONS.iter().find(|(known, _)| *known == name).map_or("bookmark", |(_, icon)| icon)
}

pub fn hex(colour: Hsla) -> String {
    let [r, g, b] = { let c = Rgba::from(colour); [c.r, c.g, c.b] }.map(|part| (part.clamp(0., 1.) * 255.).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}
