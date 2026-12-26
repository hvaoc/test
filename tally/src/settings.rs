//! Tally's settings and the pages they are changed on.

use dotts_shell::icons::FileIcon;
use dotts_shell::settings;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::component::setting::{NumberFieldOptions, SettingField, SettingGroup, SettingItem, SettingPage};
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use tally_core::lists::SmartList;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tally {
    /// Finished to-dos stay in their project.
    pub show_completed: bool,
    /// They stay where they were, not under the open ones.
    pub keep_completed_in_place: bool,
    /// How many to-dos a long section shows before the rest are asked for.
    pub section_count: u32,
    /// The page's words in a column down the middle.
    pub centered_content: bool,
    /// The hour a day begins; before it, it is still yesterday.
    pub day_start_hour: u32,
    /// The areas folded away in the lists.
    pub folded_areas: Vec<String>,
    /// The lists between the Inbox and the Logbook, in the person's order.
    pub list_order: Vec<String>,
    /// How each list that is not a plain list is laid out, by its path.
    pub displays: std::collections::BTreeMap<String, crate::groups::Display>,
}

impl Default for Tally {
    fn default() -> Self {
        Tally { show_completed: true, keep_completed_in_place: false, section_count: 10, centered_content: false, day_start_hour: 0, folded_areas: Vec::new(), list_order: Vec::new(), displays: Default::default() }
    }
}

impl settings::Section for Tally {}

impl Tally {
    /// The lists between the Inbox and the Logbook, in order. Any the order
    /// does not name come last.
    pub fn middle(&self) -> [SmartList; 5] {
        let mut lists = [SmartList::Today, SmartList::Upcoming, SmartList::Overdue, SmartList::Anytime, SmartList::Someday];
        lists.sort_by_key(|list| self.list_order.iter().position(|key| key == list.key()).unwrap_or(usize::MAX));
        lists
    }
}

pub fn current() -> Tally {
    settings::current()
}

/// The moment the lists are worked out for.
pub fn now() -> tally_core::dates::Now {
    let mut now = tally_core::dates::Now::local();
    let start = settings::with(|s: &Tally| s.day_start_hour);
    if now.minutes < start * 60 {
        now.today = tally_core::dates::add_days(&now.today, -1);
    }
    now
}

pub fn register_pages() {
    dotts_shell::settings_window::register_page("general", general);
    dotts_shell::settings_window::register_page("appearance", appearance);
    dotts_shell::settings_window::register_page("account", || page("Account", "user", |window, cx| window.use_keyed_state("account-page", cx, crate::account::AccountView::new).into_any_element()));
    dotts_shell::settings_window::register_page("workspaces", || page("Workspaces", "users", |window, cx| window.use_keyed_state("workspaces-page", cx, crate::workspaces::WorkspacesView::new).into_any_element()));
}

/// A page that is a view of its own.
fn page(title: &'static str, icon: &'static str, view: fn(&mut Window, &mut App) -> AnyElement) -> SettingPage {
    SettingPage::new(title).icon(Icon::new(FileIcon(icon))).groups([SettingGroup::new().items([SettingItem::render(move |_, window, cx| view(window, cx))])])
}

fn switch(title: &'static str, about: &'static str, get: fn(&Tally) -> bool, set: fn(&mut Tally, bool)) -> SettingItem {
    SettingItem::new(title, SettingField::switch(move |_| settings::with(get), move |on, cx| settings::update::<Tally>(cx, |s| set(s, on)))).description(about)
}

fn general() -> SettingPage {
    let hours = NumberFieldOptions { min: 0., max: 12., step: 1. };
    SettingPage::new("General").icon(Icon::new(FileIcon("sliders-horizontal"))).groups([
        SettingGroup::new().title("Finished to-dos").items([
            switch("Show in projects", "Finished to-dos stay in their project, crossed out.", |s| s.show_completed, |s, on| s.show_completed = on),
            switch("Keep in place", "They stay where they were instead of moving below the open ones.", |s| s.keep_completed_in_place, |s, on| s.keep_completed_in_place = on),
        ]),
        SettingGroup::new().title("Sections").items([SettingItem::new(
            "Shown at first",
            SettingField::number_input(NumberFieldOptions { min: 1., max: 100., step: 1. }, |_| settings::with(|s: &Tally| f64::from(s.section_count)), |n, cx| settings::update::<Tally>(cx, |s| s.section_count = n.clamp(1., 100.) as u32)),
        )
        .description("How many to-dos a project's section shows before the rest are asked for.")]),
        SettingGroup::new().title("Days").items([SettingItem::new(
            "Day starts at",
            SettingField::number_input(hours, |_| settings::with(|s: &Tally| f64::from(s.day_start_hour)), |hour, cx| settings::update::<Tally>(cx, |s| s.day_start_hour = hour.clamp(0., 12.) as u32)),
        )
        .description("The hour Today becomes tomorrow, for late nights.")]),
        SettingGroup::new().title("The older app").items([SettingItem::new(
            "Import its to-dos",
            SettingField::render(|_, _, _| Button::new("import").outline().small().label("Import…").on_click(|_, window, cx| crate::import::ask(window, cx))),
        )
        .description("To-dos, projects, notes and views from the Tally that was on this device before.")]),
    ])
}

fn appearance() -> SettingPage {
    SettingPage::new("Appearance").icon(Icon::new(FileIcon("palette"))).groups([
        SettingGroup::new().items([switch("Centre the page", "Lists in a column down the middle of a wide window.", |s| s.centered_content, |s, on| s.centered_content = on)]),
        SettingGroup::new().items([SettingItem::new("Theme", dotts_shell::settings_window::theme_field()).layout(Axis::Vertical)]),
    ])
}
