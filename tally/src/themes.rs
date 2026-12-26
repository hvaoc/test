//! Tally's fifteen themes, the older app's colours. System follows Light
//! and Dark.

use dotts_shell::themes::{Colours, Own, Palette};
use gpui_kit::component::theme::Theme;
use gpui_kit::*;

pub fn register() {
    dotts_shell::themes::set_own(Own { palettes: &THEMES, finish: Some(finish) });
}

/// A dark sidebar beside a light page: menus, cards and what the pointer is
/// over belong to the page.
fn finish(palette: &Palette, theme: &mut Theme) {
    let card = CARDS.iter().find(|(key, _)| *key == palette.key).map_or(palette.page(), |(_, card)| rgb(*card).into());
    theme.popover = card;
    theme.group_box = card;
    theme.accordion = card;
    if palette.dark || palette.side_words() == palette.title() {
        return;
    }
    let ink = theme.foreground;
    theme.accent = palette.page().blend(ink.opacity(0.07));
    theme.sidebar_accent_foreground = palette.side_words();
    theme.sidebar_border = palette.sidebar().blend(palette.side_words().opacity(0.13));
}

const THEMES: [Palette; 15] = [
    Palette::new("light", "Light", "Light · calm white, one blue", false, Colours { page: "#ffffff", sidebar: "#f5f6f8", side_words: "#1c1c1e", selected: "#e8f0ff", title: "#1c1c1e", tag: "#f5f6f8", tag_words: "#5c5c62", words: "#8a8a8e", accent: "#2b6fff", rule: "#ececec" }),
    Palette::new("dark", "Dark", "Dark · the same calm, at night", true, Colours { page: "#1e1e20", sidebar: "#161618", side_words: "#ececed", selected: "#22344f", title: "#ececed", tag: "#2b2b2f", tag_words: "#b4b4ba", words: "#9a9aa0", accent: "#4c86ff", rule: "#323234" }),
    Palette::new("tangerine", "Tangerine", "Light · warm orange", false, Colours { page: "#fffbf7", sidebar: "#fbeede", side_words: "#1c1c1e", selected: "#f8ddc4", title: "#1c1c1e", tag: "#f2eeeb", tag_words: "#5c5c62", words: "#7c7c82", accent: "#e8730c", rule: "#ede9e6" }),
    Palette::new("kale", "Kale", "Light · leaf green", false, Colours { page: "#f8fcf9", sidebar: "#e6f2e8", side_words: "#1c1c1e", selected: "#d3ecda", title: "#1c1c1e", tag: "#ecefed", tag_words: "#5c5c62", words: "#7c7c82", accent: "#2f8f4e", rule: "#e7eae8" }),
    Palette::new("blueberry", "Blueberry", "Light · soft blue", false, Colours { page: "#f8faff", sidebar: "#e8eefb", side_words: "#1c1c1e", selected: "#dbe3fb", title: "#1c1c1e", tag: "#eceef2", tag_words: "#5c5c62", words: "#7c7c82", accent: "#3a5bd9", rule: "#e7e8ed" }),
    Palette::new("lavender", "Lavender", "Light · pale violet", false, Colours { page: "#faf8ff", sidebar: "#efeafb", side_words: "#1c1c1e", selected: "#e6dcf9", title: "#1c1c1e", tag: "#eeecf2", tag_words: "#5c5c62", words: "#7c7c82", accent: "#7a54cf", rule: "#e8e7ed" }),
    Palette::new("rose", "Rose", "Light · blush pink", false, Colours { page: "#fff8fb", sidebar: "#fce8ef", side_words: "#1c1c1e", selected: "#f8d9e4", title: "#1c1c1e", tag: "#f2ecee", tag_words: "#5c5c62", words: "#7c7c82", accent: "#d6467a", rule: "#ede7e9" }),
    Palette::new("midnight", "Midnight", "Dark · deep blue", true, Colours { page: "#171d33", sidebar: "#12162a", side_words: "#eceef2", selected: "#233258", title: "#eceef2", tag: "#272d41", tag_words: "#b9bdc8", words: "#9aa0ad", accent: "#5b8cff", rule: "#2a2f43" }),
    Palette::new("forest", "Forest", "Dark · deep green", true, Colours { page: "#152318", sidebar: "#0f1c15", side_words: "#eceef2", selected: "#1d3626", title: "#eceef2", tag: "#253228", tag_words: "#b9bdc8", words: "#9aa0ad", accent: "#4bbf78", rule: "#28352a" }),
    Palette::new("navy", "Navy", "Light · navy sidebar", false, Colours { page: "#eef1fb", sidebar: "#1e2a55", side_words: "#f2f4fb", selected: "#424c70", title: "#20222c", tag: "#e0e3ec", tag_words: "#50535e", words: "#6c6f7a", accent: "#3a5bd9", rule: "#dde0e9" }),
    Palette::new("pine", "Pine", "Light · pine sidebar", false, Colours { page: "#ecf6f1", sidebar: "#123a2e", side_words: "#f2f4fb", selected: "#385a4f", title: "#20222c", tag: "#dee7e3", tag_words: "#50535e", words: "#6c6f7a", accent: "#12946a", rule: "#dbe5e0" }),
    Palette::new("plum", "Plum", "Light · plum sidebar", false, Colours { page: "#f4eefb", sidebar: "#361f52", side_words: "#f2f4fb", selected: "#56436e", title: "#20222c", tag: "#e5e0ec", tag_words: "#50535e", words: "#6c6f7a", accent: "#8a4fd0", rule: "#e3dde9" }),
    Palette::new("espresso", "Espresso", "Light · coffee sidebar", false, Colours { page: "#f8f3ec", sidebar: "#382a1e", side_words: "#f2f4fb", selected: "#584c42", title: "#20222c", tag: "#e9e4de", tag_words: "#50535e", words: "#6c6f7a", accent: "#b5762e", rule: "#e7e2db" }),
    Palette::new("crimson", "Crimson", "Light · wine sidebar", false, Colours { page: "#fbeef1", sidebar: "#4a1f29", side_words: "#f2f4fb", selected: "#67434b", title: "#20222c", tag: "#ece0e3", tag_words: "#50535e", words: "#6c6f7a", accent: "#d6455f", rule: "#e9dde0" }),
    Palette::new("teal", "Teal", "Light · teal sidebar", false, Colours { page: "#ecf6f7", sidebar: "#0e3a40", side_words: "#f2f4fb", selected: "#355a5f", title: "#20222c", tag: "#dee7e8", tag_words: "#50535e", words: "#6c6f7a", accent: "#0f8f9e", rule: "#dbe5e6" }),
];

/// What lies over the page in each: menus, sheets, Settings' cards.
const CARDS: [(&str, u32); 15] = [
    ("light", 0xffffff),
    ("dark", 0x262629),
    ("tangerine", 0xfffffe),
    ("kale", 0xffffff),
    ("blueberry", 0xffffff),
    ("lavender", 0xffffff),
    ("rose", 0xffffff),
    ("midnight", 0x1e2542),
    ("forest", 0x1b2c20),
    ("navy", 0xf5f8ff),
    ("pine", 0xf3fdf8),
    ("plum", 0xfbf5ff),
    ("espresso", 0xfffaf3),
    ("crimson", 0xfff5f8),
    ("teal", 0xf3fdfe),
];

/// Each theme's key, and whether it is dark.
#[cfg(test)]
pub fn keys() -> impl Iterator<Item = (&'static str, bool)> {
    THEMES.iter().map(|palette| (palette.key, palette.dark))
}
