//! What a phone's screens share: their sizes, their round buttons, and the
//! pair of buttons that float over every list, Search and a new to-do.

use dotts_shell::compact::{self, Layout, Look, Section, Sections};
use dotts_shell::icons::FileIcon;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex};
use gpui_kit::*;

/// A size in points, which grows with how large everything is drawn.
pub fn pt(points: f32) -> Rems {
    rems(points / 16.)
}

/// A row's height, and the least a finger is given.
pub const ROW: f32 = compact::TOUCH;
/// What the floating buttons cover of a list's end.
pub const FOOT: f32 = 92.;

/// Whether this window is a phone's: narrow, wherever it is.
pub fn is_phone(window: &Window, cx: &App) -> bool {
    compact::is_compact(window, cx)
}

/// A test's window is a tablet's.
#[cfg(test)]
pub static TABLET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether it is used with a finger: a phone, or a tablet at any size.
pub fn is_touch(window: &Window, cx: &App) -> bool {
    #[cfg(test)]
    if TABLET.load(std::sync::atomic::Ordering::Relaxed) {
        return true;
    }
    cfg!(any(target_os = "ios", target_os = "android")) || dotts_shell::app::has("PHONE") || is_phone(window, cx)
}

/// Narrower than this, a tablet has no room for the lists or the details
/// beside a page: it is held upright, or shares the screen.
pub const UPRIGHT: f32 = 900.;

/// Whether a to-do opens in its place among the others, and not beside them.
pub fn in_place(window: &Window, cx: &App) -> bool {
    is_phone(window, cx) || is_touch(window, cx) && window.viewport_size().width < px(UPRIGHT)
}

/// The phone layout: Home, and what is opened over it.
pub fn layout() -> Layout {
    let home = Section::new("home", "Home", Icon::new(FileIcon("list-todo")), |window, cx| crate::lists::home::open(window, cx));
    Layout::default().sections(Sections::none().with(home)).without_sections_bar().without_settings_button().section_back(crate::lists::home::back).look(look)
}

/// Tally's bars are the page's own colour, lifted off it.
fn look(cx: &App) -> Look {
    let theme = cx.theme();
    let surface = if theme.is_dark() { theme.background.blend(gpui_kit::white().opacity(0.06)) } else { theme.background };
    Look { surface, on_surface: theme.foreground, edge: theme.foreground.opacity(if theme.is_dark() { 0.12 } else { 0.08 }), ..Look::of_theme(cx) }
}

/// A round button of the layout's own kind, for a screen that draws its own
/// top.
pub fn round(id: &'static str, label: &'static str, icon: &'static str, cx: &App) -> Button {
    let look = look(cx);
    let size = px(look.sizes.circle);
    Button::new(id)
        // Over a list: a tap is not also the row's under it.
        .occlude()
        .custom(ButtonCustomVariant::new(cx).color(look.surface).foreground(look.on_surface).hover(look.surface).active(look.pressed).shadow(false))
        .rounded(ButtonRounded::Size(size / 2.))
        .size(size)
        .flex_none()
        .p_0()
        .bg(look.surface)
        .text_color(look.on_surface)
        .border_1()
        .border_color(look.edge)
        .shadow_md()
        .accessibility_label(label)
        .child(Icon::new(FileIcon(icon)).size(px(22.)))
}

/// Search at the left, a new to-do at the right, over the end of a list.
pub fn foot(add: Option<AnyElement>, search: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> Div {
    h_flex()
        .absolute()
        .left(px(20.))
        .right(px(20.))
        .bottom(px(10.))
        .items_end()
        .justify_between()
        .child(round("phone-search", "Search", "search", cx).on_click(move |_, window, cx| search(window, cx)))
        .children(add)
}

/// The blue button a new to-do comes from.
pub fn plus(cx: &App) -> Button {
    let blue = cx.theme().primary;
    Button::new("phone-add")
        .custom(ButtonCustomVariant::new(cx).color(blue).foreground(cx.theme().primary_foreground).hover(blue).active(blue.opacity(0.85)).shadow(false))
        .rounded(ButtonRounded::Size(px(28.)))
        .size(px(56.))
        .bg(blue)
        .text_color(gpui_kit::white())
        .flex_none()
        .p_0()
        .shadow_lg()
        .accessibility_label("New To-Do")
        .child(Icon::new(FileIcon("plus")).size(px(26.)))
}
