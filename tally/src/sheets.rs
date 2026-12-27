//! What comes up from a phone's bottom to change a to-do: when it is, its
//! deadline, its tags, its place, its list, and short lists of choices.

use std::rc::Rc;

use dotts_shell::compact::{self, Sheet};
use dotts_shell::icons::FileIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::calendar::{Calendar, CalendarEvent, CalendarState, Date};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tally_core::dates;
use tally_core::model::{Priority, Status, Task, when};

use crate::add::Adding;
use crate::book::{change, library};
use crate::groups::{ByDate, ByPriority, Display, Filter, Grouping, Layout, Sorting};
use crate::layouts;
use crate::spot::Spot;
use crate::touch::{ROW, pt};
use crate::{looks, menus, settings};

/// What a sheet changes: to-dos there are, or the one being written.
#[derive(Clone)]
pub enum Of {
    Tasks(Vec<String>),
    New(WeakEntity<Adding>),
}

impl Of {
    pub fn one(id: &str) -> Self {
        Of::Tasks(vec![id.into()])
    }

    /// As it is now; the first, of several.
    fn now(&self, cx: &App) -> Task {
        match self {
            Of::Tasks(ids) => ids.first().and_then(|id| library(cx).task(id)).cloned().unwrap_or_default(),
            Of::New(adding) => adding.upgrade().map(|adding| adding.read(cx).task(cx)).unwrap_or_default(),
        }
    }

    pub fn edit(&self, set: impl Fn(&mut Task), cx: &mut App) {
        match self {
            Of::Tasks(ids) => {
                for id in ids {
                    change(cx, |l| l.edit_task(id, |task| set(task)));
                }
            }
            Of::New(adding) => _ = adding.update(cx, |adding, cx| adding.set(set, cx)),
        }
    }

    /// Into `spot`, as if dropped on it.
    fn put(&self, spot: &Spot, cx: &mut App) {
        match self {
            Of::Tasks(ids) => {
                for id in ids {
                    change(cx, |l| crate::drops::put(l, id, spot, &settings::now()));
                }
            }
            Of::New(adding) => _ = adding.update(cx, |adding, cx| adding.put(spot, cx)),
        }
    }
}

/// A sheet's top: something at each side of its name.
pub fn head(name: &'static str, left: Option<Button>, right: Option<Button>, window: &Window) -> AnyElement {
    let side = || h_flex().w(px(88.)).flex_none();
    h_flex()
        .w(window.viewport_size().width - px(28.))
        .h(px(ROW))
        .child(side().children(left))
        .child(div().flex_1().text_center().text_size(pt(17.)).font_weight(FontWeight::SEMIBOLD).child(name))
        .child(side().justify_end().children(right))
        .into_any_element()
}

/// A word that is pressed, in the accent.
pub fn word(id: &'static str, words: &'static str, act: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> Button {
    Button::new(id).ghost().h(px(ROW)).px(px(4.)).text_color(cx.theme().link).child(div().text_size(pt(17.)).child(words)).on_click(move |_, window, cx| act(window, cx))
}

pub fn done(cx: &App) -> Button {
    word("sheet-done", "Done", |window, cx| compact::close_sheet(window, cx), cx).font_weight(FontWeight::SEMIBOLD)
}

/// A row of a sheet.
pub fn row(id: impl Into<ElementId>, sign: Option<Icon>, name: impl Into<SharedString>, about: impl Into<SharedString>, on: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (pressed, about) = (theme.foreground.opacity(0.06), about.into());
    h_flex()
        .id(id)
        .role(Role::Button)
        .w_full()
        .flex_none()
        .min_h(px(ROW))
        .gap(px(14.))
        .px(px(14.))
        .rounded(px(12.))
        .when(on, |this| this.bg(theme.primary.opacity(0.12)))
        .active(|this| this.bg(pressed))
        .children(sign.map(|sign| h_flex().w(px(22.)).flex_none().justify_center().child(sign.size(px(20.)))))
        .child(div().flex_1().min_w_0().truncate().text_size(pt(17.)).child(name.into()))
        .when(!about.is_empty(), |this| this.child(div().text_size(pt(13.)).text_color(theme.muted_foreground).child(about)))
        .when(on, |this| this.child(Icon::new(FileIcon("check")).size(px(18.)).text_color(theme.primary)))
}

/// A field as wide as the sheet.
fn field(state: &Entity<InputState>, icon: &'static str, cx: &App) -> Div {
    div().mb(px(6.)).flex_none().h(px(ROW)).rounded(px(12.)).bg(cx.theme().secondary).flex().items_center().child(Input::new(state).appearance(false).text_size(pt(16.)).prefix(Icon::new(FileIcon(icon)).size(px(18.)).text_color(cx.theme().muted_foreground)))
}

fn body(id: &'static str) -> Stateful<Div> {
    v_flex().id(id).size_full().overflow_y_scroll().pb(px(20.))
}

/// `tall`: of the window's height.
fn show<V: Render>(name: &'static str, tall: f32, view: Entity<V>, clear: Option<Rc<dyn Fn(&mut Window, &mut App)>>, window: &mut Window, cx: &mut App) {
    let sheet = Sheet::new(name, move |_, _| view.clone().into_any_element()).height(tall).without_close_button().head(move |window, cx| {
        let clear = clear.clone().map(|clear| {
            word(
                "sheet-clear",
                "Clear",
                move |window, cx| {
                    clear(window, cx);
                    compact::close_sheet(window, cx);
                },
                cx,
            )
        });
        head(name, clear, Some(done(cx)), window)
    });
    compact::open_sheet(sheet, window, cx);
}

// ---- when, and by when

struct Day {
    of: Of,
    deadline: bool,
    typed: Entity<InputState>,
    calendar: Entity<CalendarState>,
    _subscriptions: Vec<Subscription>,
}

pub fn day(of: Of, deadline: bool, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Day::new(of.clone(), deadline, window, cx));
    let clear: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |_, cx| of.edit(|task| if deadline { task.deadline = None } else { menus::set_when(task, None) }, cx));
    show(if deadline { "Deadline" } else { "When" }, 0.86, view, Some(clear), window, cx);
}

impl Day {
    fn new(of: Of, deadline: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let typed = cx.new(|cx| InputState::new(window, cx).placeholder("Type a date: “fri 3pm”, “in 4 days”"));
        let task = of.now(cx);
        let now = if deadline { task.deadline.clone() } else { task.day().map(String::from) };
        let calendar = cx.new(|cx| {
            let mut calendar = CalendarState::new(window, cx);
            calendar.set_date(Date::Single(now.and_then(|day| day.parse().ok())), window, cx);
            calendar
        });
        let subscriptions = vec![
            cx.subscribe(&calendar, |this: &mut Self, _, event: &CalendarEvent, cx| {
                let CalendarEvent::Selected(date) = event;
                if let Some(day) = date.start() {
                    this.set(Some(day.to_string()), None, cx);
                }
            }),
            cx.subscribe_in(&typed, window, |this: &mut Self, field, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    if let Some((day, minutes)) = tally_core::words::read_when(&field.read(cx).value(), &settings::now()) {
                        this.set(day, minutes, cx);
                        compact::close_sheet(window, cx);
                    }
                }
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.observe(&crate::book::book(cx), |_, _, cx| cx.notify()),
        ];
        Day { of, deadline, typed, calendar, _subscriptions: subscriptions }
    }

    fn set(&mut self, day: Option<String>, minutes: Option<u32>, cx: &mut Context<Self>) {
        let deadline = self.deadline;
        // A deadline is a day of the calendar.
        let day = if deadline { day.map(|day| if matches!(day.as_str(), when::TODAY | when::EVENING) { settings::now().today } else { day }).filter(|day| dates::date(day).is_some()) } else { day };
        self.of.edit(
            |task| {
                if deadline {
                    task.deadline = day.clone();
                } else {
                    menus::set_when(task, day.clone());
                    if minutes.is_some() {
                        task.start_minutes = minutes;
                    }
                }
            },
            cx,
        );
        cx.notify();
    }

    /// The time, and how long it takes: asked for once there is a day.
    fn time(&self, task: &Task, cx: &mut Context<Self>) -> Div {
        let (of, length_of) = (self.of.clone(), self.of.clone());
        let (at, length) = (task.start_minutes, task.duration_minutes);
        h_flex()
            .flex_wrap()
            .gap(px(8.))
            .pt(px(10.))
            .mt(px(6.))
            .border_t_1()
            .border_color(cx.theme().border)
            .child(chip("when-time", "clock", at.map_or("Add a time".into(), dates::clock), None, cx).on_click(move |_, window, cx| {
                let of = of.clone();
                menus::ask_words("Time", "9, 9:30 or 3 pm", &at.map(dates::clock).unwrap_or_default(), true, move |words, _, cx| {
                    let minutes = dates::read_clock(&words);
                    if minutes.is_some() || words.is_empty() {
                        of.edit(|task| crate::details::set_time(task, minutes), cx);
                    }
                }, window, cx);
            }))
            .when(at.is_some(), |this| {
                this.child(chip("when-length", "timer", length.map_or("No length".into(), dates::length), None, cx).on_click(move |_, window, cx| {
                    let choices = [None, Some(15), Some(30), Some(45), Some(60), Some(90), Some(120), Some(180), Some(240)].map(|minutes| {
                        let of = length_of.clone();
                        Choice::new(minutes.map_or("No length".into(), dates::length), "timer", move |_, cx| of.edit(|task| task.duration_minutes = minutes, cx)).on(minutes == length)
                    });
                    choose("How long", choices.into(), window, cx);
                }))
            })
    }
}

impl Render for Day {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (task, now) = (self.of.now(cx), settings::now());
        let is = if self.deadline { task.deadline.clone() } else { task.when.clone() };
        let typed = self.typed.read(cx).value().to_string();
        let read = tally_core::words::read_when(&typed, &now);
        let on = |n: i64| dates::add_days(&now.today, n);
        let short = |day: &str| dates::date(day).map(|_| dates::long(day)[..3].to_string()).unwrap_or_default();
        let monday = tally_core::words::read_when("next week", &now).and_then(|(day, _)| day).unwrap_or_else(|| on(7));
        let mut days: Vec<(&str, &str, Option<String>, String)> = vec![("Today", "star", Some(if self.deadline { now.today.clone() } else { when::TODAY.into() }), short(&now.today)), ("Tomorrow", "sun", Some(on(1)), short(&on(1))), ("Next week", "calendar-days", Some(monday.clone()), dates::relative(&monday, &now))];
        if !self.deadline {
            days.insert(1, ("This Evening", "moon", Some(when::EVENING.into()), String::new()));
            days.push(("Someday", "archive", Some(when::SOMEDAY.into()), String::new()));
        }
        let rows = days.into_iter().enumerate().map(|(n, (name, sign, day, about))| {
            let colour = match name {
                "Today" => looks::list(tally_core::lists::SmartList::Today).1,
                "Someday" => looks::list(tally_core::lists::SmartList::Someday).1,
                _ => cx.theme().muted_foreground,
            };
            row(("day", n), Some(Icon::new(FileIcon(sign)).text_color(colour)), name, about, day.is_some() && day == is, cx).on_click(cx.listener(move |this, _, window, cx| {
                this.set(day.clone(), None, cx);
                // A time may still be wanted with a day; these are the quick ones.
                compact::close_sheet(window, cx);
            }))
        });
        let rows: Vec<_> = rows.collect();
        let found = read.map(|(day, minutes)| {
            let mut words = menus::when_name(day.as_deref(), &now);
            if let Some(minutes) = minutes {
                words = format!("{words}, {}", dates::clock(minutes));
            }
            row("typed", Some(Icon::new(FileIcon("corner-down-left")).text_color(cx.theme().primary)), words, "", true, cx).on_click(cx.listener(move |this, _, window, cx| {
                this.set(day.clone(), minutes, cx);
                compact::close_sheet(window, cx);
            }))
        });
        let timed = !self.deadline;
        body("day-sheet")
            .child(field(&self.typed, "calendar-days", cx))
            .children(found)
            .children(rows)
            .child(div().mt(px(8.)).pt(px(8.)).border_t_1().border_color(cx.theme().border).flex().justify_center().child(Calendar::new(&self.calendar).large().border_0()))
            .when(timed, |this| this.child(self.time(&task, cx)))
    }
}

/// A small rounded button that says what is set.
pub fn chip(id: impl Into<ElementId>, icon: &'static str, words: impl Into<SharedString>, colour: Option<Hsla>, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let pressed = theme.foreground.opacity(0.12);
    h_flex()
        .id(id)
        .role(Role::Button)
        .flex_none()
        .max_w_full()
        .h(px(36.))
        .px(px(13.))
        .gap(px(7.))
        .rounded_full()
        .bg(theme.foreground.opacity(0.06))
        .active(|this| this.bg(pressed))
        .text_size(pt(15.))
        .child(Icon::new(FileIcon(icon)).size(px(16.)).flex_none().text_color(colour.unwrap_or(theme.muted_foreground)))
        .child(div().min_w_0().truncate().child(words.into()))
}

// ---- one of several

pub struct Choice {
    name: SharedString,
    icon: &'static str,
    colour: Option<Hsla>,
    on: bool,
    act: Rc<dyn Fn(&mut Window, &mut App)>,
}

impl Choice {
    pub fn new(name: impl Into<SharedString>, icon: &'static str, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Choice { name: name.into(), icon, colour: None, on: false, act: Rc::new(act) }
    }

    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    pub fn colour(mut self, colour: Hsla) -> Self {
        self.colour = Some(colour);
        self
    }
}

/// A sheet of things to choose from; one chosen puts it away.
pub fn choose(name: &'static str, choices: Vec<Choice>, window: &mut Window, cx: &mut App) {
    // As tall as they are, up to most of the window.
    let tall = (choices.len() as f32 * ROW + 110.) / f32::from(window.viewport_size().height);
    let sheet = Sheet::new(name, move |_, cx| {
        let rows = choices.iter().enumerate().map(|(n, choice)| {
            let act = choice.act.clone();
            let colour = choice.colour.unwrap_or(cx.theme().muted_foreground);
            row(("choice", n), Some(Icon::new(FileIcon(choice.icon)).text_color(colour)), choice.name.clone(), "", choice.on, cx).on_click(move |_, window, cx| {
                compact::close_sheet(window, cx);
                let act = act.clone();
                // What it opens is not to be closed with this.
                window.defer(cx, move |window, cx| window.defer(cx, move |window, cx| act(window, cx)));
            })
        });
        body("choices").children(rows).into_any_element()
    })
    .height(tall.clamp(0.2, 0.86))
    .without_close_button()
    .head(move |window, cx| head(name, None, Some(word("sheet-cancel", "Cancel", |window, cx| compact::close_sheet(window, cx), cx)), window));
    compact::open_sheet(sheet, window, cx);
}

pub fn priority(of: Of, window: &mut Window, cx: &mut App) {
    let now = of.now(cx).priority;
    let choices = Priority::ALL.into_iter().map(Some).chain([None]).map(|priority| {
        let of = of.clone();
        let choice = Choice::new(priority.map_or("No priority", |p| p.label()), "flag", move |_, cx| of.edit(|task| task.priority = priority, cx)).on(priority == now);
        if let Some(priority) = priority { choice.colour(looks::priority(priority)) } else { choice }
    });
    choose("Priority", choices.collect(), window, cx);
}

pub fn list(of: Of, window: &mut Window, cx: &mut App) {
    let now = of.now(cx);
    let library = library(cx);
    let inbox = {
        let of = of.clone();
        let (_, colour) = looks::list(tally_core::lists::SmartList::Inbox);
        Choice::new("Inbox", "inbox", move |_, cx| of.edit(|task| (task.project_id, task.area_id, task.heading_id, task.parent_id) = (None, None, None, None), cx)).colour(colour).on(now.project_id.is_none() && now.area_id.is_none())
    };
    let mut choices = vec![inbox];
    let areas = library.state().areas.iter().map(Some).chain([None]);
    for area in areas {
        let id = area.map(|area| area.id.as_str());
        if let Some(area) = area {
            let (of, spot) = (of.clone(), Spot::Area(area.id.clone()));
            choices.push(Choice::new(area.name.clone(), "box", move |_, cx| of.put(&spot, cx)).colour(looks::colour(&area.color, cx)).on(now.project_id.is_none() && now.area_id.as_deref() == id));
        }
        let mut projects: Vec<_> = library.state().projects.iter().filter(|p| p.area_id.as_deref() == id && p.status == Status::Open).collect();
        projects.sort_by(|a, b| a.order.unwrap_or(0.).total_cmp(&b.order.unwrap_or(0.)));
        for project in projects {
            let (of, spot) = (of.clone(), Spot::Project(project.id.clone()));
            let name = if project.emoji.is_empty() { project.name.clone() } else { format!("{} {}", project.emoji, project.name) };
            choices.push(Choice::new(name, "hash", move |_, cx| of.put(&spot, cx)).colour(looks::colour(&project.color, cx)).on(now.project_id.as_ref() == Some(&project.id)));
        }
    }
    choose("Move to", choices, window, cx);
}

// ---- tags

struct Tags {
    of: Of,
    new: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

pub fn tags(of: Of, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let new = cx.new(|cx| InputState::new(window, cx).placeholder("New tag"));
        let subscriptions = vec![
            cx.subscribe_in(&new, window, |this: &mut Tags, field, event: &InputEvent, window, cx| {
                let name = field.read(cx).value().trim().to_string();
                if matches!(event, InputEvent::PressEnter { .. }) && !name.is_empty() {
                    change(cx, |l| l.add_tag(&name));
                    this.of.edit(|task| if !task.tags.contains(&name) { task.tags.push(name.clone()) }, cx);
                    field.update(cx, |field, cx| field.set_value("", window, cx));
                    cx.notify();
                }
            }),
            cx.observe(&crate::book::book(cx), |_, _, cx| cx.notify()),
        ];
        Tags { of: of.clone(), new, _subscriptions: subscriptions }
    });
    let clear: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |_, cx| of.edit(|task| task.tags.clear(), cx));
    show("Tags", 0.7, view, Some(clear), window, cx);
}

impl Render for Tags {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.of.now(cx).tags;
        let known = library(cx).state().tags.clone();
        let rows: Vec<_> = known
            .into_iter()
            .enumerate()
            .map(|(n, tag)| {
                let has = on.contains(&tag);
                row(("tag", n), Some(Icon::new(FileIcon("tag")).text_color(cx.theme().muted_foreground)), tag.clone(), "", has, cx).on_click(cx.listener(move |this, _, _, cx| {
                    this.of.edit(|task| if has { task.tags.retain(|known| *known != tag) } else if !task.tags.contains(&tag) { task.tags.push(tag.clone()) }, cx);
                    cx.notify();
                }))
            })
            .collect();
        body("tags-sheet").child(field(&self.new, "plus", cx)).children(rows)
    }
}

// ---- where

struct Place {
    of: Of,
    typed: Entity<InputState>,
    found: Vec<String>,
    looking: Option<gpui_kit::Task<()>>,
    _subscription: Subscription,
}

pub fn place(of: Of, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let now = of.now(cx).location;
        let typed = cx.new(|cx| InputState::new(window, cx).placeholder("Add a place").default_value(now));
        let subscription = cx.subscribe_in(&typed, window, |this: &mut Place, field, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                let words = field.read(cx).value().to_string();
                let wire = crate::team::team(cx).read(cx).wire.clone();
                this.of.edit(|task| task.location = words.trim().into(), cx);
                this.looking = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
                    let found = cx.background_spawn(async move { tally_core::places::find(&wire, &words).await }).await.unwrap_or_default();
                    _ = this.update(cx, |this, cx| {
                        this.found = found;
                        cx.notify();
                    });
                }));
            }
            InputEvent::PressEnter { .. } => compact::close_sheet(window, cx),
            _ => {}
        });
        Place { of: of.clone(), typed, found: Vec::new(), looking: None, _subscription: subscription }
    });
    let clear: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |_, cx| of.edit(|task| task.location.clear(), cx));
    show("Place", 0.7, view, Some(clear), window, cx);
}

impl Render for Place {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<_> = self
            .found
            .iter()
            .enumerate()
            .map(|(n, place)| {
                let place = place.clone();
                row(("place", n), Some(Icon::new(FileIcon("map-pin")).text_color(cx.theme().muted_foreground)), place.clone(), "", false, cx).on_click(cx.listener(move |this, _, window, cx| {
                    this.of.edit(|task| task.location = place.clone(), cx);
                    compact::close_sheet(window, cx);
                }))
            })
            .collect();
        let any = !rows.is_empty();
        body("place-sheet").child(field(&self.typed, "map-pin", cx)).children(rows).when(any, |this| this.child(div().pt(px(8.)).text_size(pt(13.)).text_color(cx.theme().muted_foreground).child("Places from OpenStreetMap contributors")))
    }
}

// ---- the rest

/// What else is done to to-dos: from a card, or to several at once.
pub fn more(ids: Vec<String>, window: &mut Window, cx: &mut App) {
    choose("More", crate::details::card::choices(ids, cx), window, cx);
}

struct Displaying {
    spot: Spot,
    _subscription: Subscription,
}

/// How a list is shown: its layout, its groups, their order, and what of it.
pub fn display(spot: &Spot, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Displaying { spot: spot.clone(), _subscription: cx.observe_global::<dotts_shell::settings::SettingsGlobal>(|_, cx| cx.notify()) });
    let spot = spot.clone();
    let tall = if layouts::lays_out(&spot) { 0.8 } else { 0.7 };
    let sheet = Sheet::new("Display", move |_, _| view.clone().into_any_element()).height(tall).without_close_button().head(move |window, cx| {
        let spot = spot.clone();
        head("Display", Some(word("sheet-reset", "Reset", move |_, cx| layouts::set_display(&spot, Display::default(), cx), cx)), Some(done(cx)), window)
    });
    compact::open_sheet(sheet, window, cx);
}

impl Render for Displaying {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (theme, spot) = (cx.theme().clone(), self.spot.clone());
        let was = dotts_shell::settings::with(|s: &settings::Tally| layouts::chosen(s, &spot));
        let shown = layouts::display(&spot);
        let sections = matches!(spot, Spot::Project(_));
        let to = |display: Display| {
            let spot = spot.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| layouts::set_display(&spot, display.clone(), cx)
        };
        let heading = |words: &'static str| div().pt(px(16.)).pb(px(8.)).text_size(pt(13.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.muted_foreground).child(words);
        let pick = |id: SharedString, words: SharedString, on: bool, display: Display| {
            h_flex()
                .id(id)
                .role(Role::Button)
                .flex_none()
                .h(px(36.))
                .px(px(14.))
                .rounded_full()
                .bg(if on { theme.primary } else { theme.foreground.opacity(0.06) })
                .when(on, |this| this.text_color(gpui_kit::white()).font_weight(FontWeight::MEDIUM))
                .text_size(pt(15.))
                .child(words)
                .on_click(to(display))
        };
        let row = || h_flex().flex_wrap().gap(px(8.));
        let by_date = was.layout == Layout::List && was.grouping == Grouping::Date;
        let tiles = [("List", "list", Layout::List), ("Board", "columns-3", Layout::Board), ("Calendar", "calendar-days", Layout::Calendar), ("Timeline", "chart-gantt", Layout::Timeline), ("By date", "calendar-arrow-down", Layout::List)].into_iter().filter(|(name, ..)| layouts::lays_out(&spot) || matches!(*name, "List" | "By date")).map(|(name, icon, layout)| {
            let dated = name == "By date";
            let on = if layout == Layout::List { was.layout == Layout::List && by_date == dated } else { was.layout == layout };
            let grouping = if dated { Grouping::Date } else if by_date && layout == Layout::List { Grouping::Section } else { was.grouping };
            v_flex()
                .id(name)
                .role(Role::Button)
                .flex_1()
                .min_w_0()
                .h(px(68.))
                .items_center()
                .justify_center()
                .gap(px(6.))
                .rounded(px(14.))
                .border_1()
                .border_color(if on { theme.primary } else { theme.border })
                .when(on, |this| this.bg(theme.primary.opacity(0.1)).text_color(theme.link))
                .text_size(pt(12.))
                .font_weight(FontWeight::MEDIUM)
                .child(Icon::new(FileIcon(icon)).size(px(22.)))
                .child(name)
                .on_click(to(Display { layout, grouping, ..was.clone() }))
        });
        let arranged = matches!(shown.layout, Layout::List | Layout::Board);
        let board = shown.layout == Layout::Board;
        let groups = Grouping::ALL.iter().filter(|g| sections || !board || **g != Grouping::Section).map(|&grouping| {
            let own = grouping == Grouping::Section && !sections;
            pick(format!("group-{}", grouping.label()).into(), if own { "As the list is".into() } else { grouping.label().into() }, if board { shown.grouping == grouping } else { was.grouping == grouping }, Display { grouping, ..was.clone() })
        });
        let sorts = Sorting::ALL.iter().map(|&sorting| {
            let own = sorting == Sorting::Manual && !crate::drops::by_hand(&spot);
            pick(format!("sort-{}", sorting.label()).into(), if own { "As the list is".into() } else { sorting.label().into() }, was.sorting == sorting, Display { sorting, ..was.clone() })
        });
        let only = |set: &dyn Fn(&mut Filter)| {
            let mut display = was.clone();
            set(&mut display.filter);
            display
        };
        let dates = ByDate::ALL.iter().map(|&date| pick(format!("date-{}", date.label()).into(), date.label().into(), was.filter.date == date, only(&|f| f.date = date)));
        let priorities = ByPriority::ALL.iter().map(|&priority| pick(format!("priority-{}", priority.label()).into(), priority.label().into(), was.filter.priority == priority, only(&|f| f.priority = priority)));
        let known = library(cx).state().tags.clone();
        let tags = [None].into_iter().chain(known.into_iter().map(Some)).map(|tag| pick(format!("tag-{tag:?}").into(), tag.clone().unwrap_or("All".into()).into(), was.filter.tag == tag, only(&|f| f.tag = tag.clone())));
        let finished = settings::current().show_completed;
        body("display-sheet")
            .child(h_flex().gap(px(8.)).pt(px(4.)).children(tiles))
            .when(arranged, |this| this.child(heading("Group by")).child(row().children(groups)).child(heading("Sort by")).child(row().children(sorts)))
            .child(heading("Only dated"))
            .child(row().children(dates))
            .child(heading("Only priority"))
            .child(row().children(priorities))
            .child(heading("Only tagged"))
            .child(row().children(tags))
            .when(sections, |this| {
                this.child(
                    h_flex()
                        .min_h(px(ROW))
                        .mt(px(14.))
                        .justify_between()
                        .text_size(pt(17.))
                        .child("Show finished to-dos")
                        .child(Switch::new("finished").checked(finished).on_click(|on, _, cx| dotts_shell::settings::update::<settings::Tally>(cx, |s| s.show_completed = *on))),
                )
            })
    }
}
