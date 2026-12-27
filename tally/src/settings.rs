//! Tally's settings and the pages they are changed on.

use dotts_shell::icons::FileIcon;
use dotts_shell::settings;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::component::{Icon, IndexPath, Sizable as _};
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
    /// The time zone "today" is in; none is this device's.
    pub time_zone: String,
    /// How a day is written in full, one of [`DATES`].
    pub date_format: String,
    /// The first hour a calendar's day and week show.
    pub first_hour: u32,
    pub show_weekends: bool,
    /// How large everything is drawn.
    pub zoom: f32,
    pub window: Opens,
    /// The window's place and size when it was last moved.
    pub window_was: Option<[f32; 4]>,
    /// The areas folded away in the lists.
    pub folded_areas: Vec<String>,
    /// The lists between the Inbox and the Logbook, in the person's order.
    pub list_order: Vec<String>,
    /// How each list that is not a plain list is laid out, by its path.
    pub displays: std::collections::BTreeMap<String, crate::groups::Display>,
}

impl Default for Tally {
    fn default() -> Self {
        Tally { show_completed: true, keep_completed_in_place: false, section_count: 10, centered_content: false, day_start_hour: 0, time_zone: String::new(), date_format: DATES[0].0.into(), first_hour: 0, show_weekends: true, zoom: 1., window: Opens::Usual, window_was: None, folded_areas: Vec::new(), list_order: Vec::new(), displays: Default::default() }
    }
}

/// How large the window opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Opens {
    #[default]
    Usual,
    Full,
    Last,
}

/// The ways to write a day, by the older apps' names.
const DATES: [(&str, &str); 5] = [("weekday-long", "%A, %B %-d"), ("weekday-short", "%a, %b %-d"), ("month-day-year", "%b %-d, %Y"), ("us", "%m/%d/%Y"), ("iso", "%Y-%m-%d")];

/// `day` in full, as the person writes days.
pub fn day_title(day: &str) -> String {
    let format = settings::with(|s: &Tally| DATES.iter().find(|(name, _)| *name == s.date_format).unwrap_or(&DATES[0]).1);
    day.parse::<jiff::civil::Date>().map(|day| day.strftime(format).to_string()).unwrap_or_default()
}

pub const ZOOMS: std::ops::RangeInclusive<f32> = 0.7..=2.;

/// Larger or smaller by a step, or as it was made.
pub fn zoom(by: Option<f32>, cx: &mut App) {
    settings::update::<Tally>(cx, |s| s.zoom = by.map_or(1., |by| ((s.zoom + by) * 10.).round() / 10.).clamp(*ZOOMS.start(), *ZOOMS.end()));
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
    let (start, zone) = settings::with(|s: &Tally| (s.day_start_hour, s.time_zone.clone()));
    let mut now = match jiff::tz::TimeZone::get(&zone) {
        Ok(zone) if !zone_is_own(&zone) => {
            let time = zone.to_datetime(jiff::Timestamp::now());
            tally_core::dates::Now { today: time.date().to_string(), minutes: time.hour() as u32 * 60 + time.minute() as u32 }
        }
        _ => tally_core::dates::Now::local(),
    };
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
    let page = SettingPage::new("General").icon(Icon::new(FileIcon("sliders-horizontal"))).groups([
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
        .description("The hour Today becomes tomorrow, for late nights."),
        SettingItem::new(
            "Written as",
            SettingField::dropdown(
                DATES.iter().map(|(name, format)| ((*name).into(), jiff::civil::date(2026, 7, 2).strftime(format).to_string().into())).collect(),
                |_| settings::with(|s: &Tally| s.date_format.clone()).into(),
                |name, cx| settings::update::<Tally>(cx, |s| s.date_format = name.to_string()),
            ),
        )
        .description("At the top of Today, and of a calendar's day."),
        SettingItem::new("Time zone", SettingField::render(|_, window, cx| Select::new(&zones(window, cx)).small().w(px(240.)))).description("What “now” and “today” mean, wherever you are.")]),
        SettingGroup::new().title("Calendar").items([
            SettingItem::new(
                "First hour",
                SettingField::number_input(NumberFieldOptions { min: 0., max: 12., step: 1. }, |_| settings::with(|s: &Tally| f64::from(s.first_hour)), |hour, cx| settings::update::<Tally>(cx, |s| s.first_hour = hour.clamp(0., 12.) as u32)),
            )
            .description("Where a day and a week begin. Anything earlier still shows."),
            switch("Weekends", "Saturday and Sunday in the week.", |s| s.show_weekends, |s, on| s.show_weekends = on),
        ]),
        SettingGroup::new().title("All to-dos").items([
            SettingItem::new("Example to-dos", SettingField::render(|_, _, _| Button::new("samples").outline().small().label("Add…").on_click(|_, window, cx| crate::import::ask_samples(window, cx))))
                .description("Projects and to-dos to try things out on."),
            SettingItem::new("Delete everything", SettingField::render(|_, _, _| Button::new("wipe").outline().danger().small().label("Delete…").on_click(|_, window, cx| crate::import::ask_wipe(window, cx))))
                .description("Every to-do, project, area, view and tag."),
        ]),
    ]);
    // A page can't look into another app's folder.
    #[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
    let page = page.group(
        SettingGroup::new().title("The older app").items([SettingItem::new(
            "Import its to-dos",
            SettingField::render(|_, _, _| Button::new("import").outline().small().label("Import…").on_click(|_, window, cx| crate::import::ask(window, cx))),
        )
        .description("To-dos, projects, notes and views from the Tally that was on this device before.")]),
    );
    page
}

fn zone_is_own(zone: &jiff::tz::TimeZone) -> bool {
    *zone == jiff::tz::TimeZone::system()
}

type Zones = SelectState<SearchableVec<SharedString>>;

const OWN: &str = "This device’s";

/// The time zones to choose from, by typing some of one.
fn zones(window: &mut Window, cx: &mut App) -> Entity<Zones> {
    let state = window.use_keyed_state("zones", cx, |window, cx| {
        let names: Vec<SharedString> = std::iter::once(OWN.into()).chain(jiff::tz::db().available().map(|name| name.to_string().into())).collect();
        let now = settings::with(|s: &Tally| s.time_zone.clone());
        let at = names.iter().position(|name| *name == now).unwrap_or(0);
        let state = cx.new(|cx| SelectState::new(SearchableVec::new(names), Some(IndexPath::default().row(at)), window, cx).searchable(true));
        let heard = cx.subscribe(&state, |_, _, event: &SelectEvent<SearchableVec<SharedString>>, cx| {
            let SelectEvent::Confirm(Some(name)) = event else { return };
            let name = if name == OWN { String::new() } else { name.to_string() };
            settings::update::<Tally>(cx, |s| s.time_zone = name);
        });
        (state, heard)
    });
    state.read(cx).0.clone()
}

fn appearance() -> SettingPage {
    let page = SettingPage::new("Appearance").icon(Icon::new(FileIcon("palette")));
    let theme = SettingGroup::new().items([SettingItem::new("Theme", dotts_shell::settings_window::theme_field()).layout(Axis::Vertical)]);
    // A phone's window is the screen, and its own settings size the words.
    if cfg!(any(target_os = "ios", target_os = "android")) {
        return page.groups([theme]);
    }
    page.groups([
        SettingGroup::new().items([switch("Centre the page", "Lists in a column down the middle of a wide window.", |s| s.centered_content, |s, on| s.centered_content = on)]),
        SettingGroup::new().items([
            SettingItem::new(
                "Zoom",
                SettingField::number_input(NumberFieldOptions { min: 70., max: 200., step: 10. }, |_| settings::with(|s: &Tally| f64::from((s.zoom * 100.).round())), |n, cx| settings::update::<Tally>(cx, |s| s.zoom = (n as f32 / 100.).clamp(*ZOOMS.start(), *ZOOMS.end()))),
            )
            .description("In percent. Also in the View menu."),
            SettingItem::new(
                "Window opens",
                SettingField::dropdown(
                    vec![("usual".into(), "At its usual size".into()), ("full".into(), "Filling the screen".into()), ("last".into(), "As it was left".into())],
                    |_| settings::with(|s: &Tally| match s.window { Opens::Usual => "usual", Opens::Full => "full", Opens::Last => "last" }).into(),
                    |to, cx| settings::update::<Tally>(cx, |s| s.window = match to.as_ref() { "full" => Opens::Full, "last" => Opens::Last, _ => Opens::Usual }),
                ),
            ),
        ]),
        theme,
    ])
}
