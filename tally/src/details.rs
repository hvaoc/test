//! The to-do in hand, down the window's right: its words, its checklist,
//! and when, where and how much it matters.

pub mod card;

use std::time::Duration;

use dotts_shell::Panel;
use dotts_shell::icons::FileIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::calendar::{Calendar, CalendarEvent, CalendarState, Date};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tally_core::dates::{self, Now};
use tally_core::lists;
use tally_core::model::{Status, Task};

use crate::book::{self, change, library};
use crate::{looks, menus, settings, team};

pub const DETAILS: Panel = Panel("details");

/// How long after the last key what was typed is kept.
const PAUSE: Duration = Duration::from_millis(400);

pub struct Details {
    pub id: String,
    title: Entity<InputState>,
    note: Entity<TextareaState>,
    check: Entity<InputState>,
    part: Entity<InputState>,
    tag: Entity<InputState>,
    time: Entity<InputState>,
    place: Entity<InputState>,
    /// Places like the one being typed, and the asking for them.
    places: Vec<String>,
    looking: Option<gpui_kit::Task<()>>,
    /// Which day is being picked, and the calendar it is picked on.
    when: Entity<CalendarState>,
    deadline: Entity<CalendarState>,
    picking: Option<Picking>,
    /// The notes the field was last given, for what others write meanwhile
    /// to be told from what is typed.
    base: Vec<u8>,
    /// Where I was last said to write.
    caret: Option<usize>,
    /// Typed and not kept yet.
    typed: (bool, bool),
    saving: Option<gpui_kit::Task<()>>,
    /// Asked for in the card a phone shows, though there are none yet.
    adding: Option<card::Adding>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone, Copy, PartialEq)]
enum Picking {
    When,
    Deadline,
}

fn from_utf16(text: &str, at: usize) -> usize {
    text.char_indices().scan(0, |units, (byte, c)| (*units < at).then(|| (*units += c.len_utf16(), byte + c.len_utf8()).1)).last().unwrap_or(0)
}

/// Where the place `at` in `before` is in `now`: with the words it was
/// among, wherever others wrote.
fn moved(at: usize, before: &str, now: &str) -> usize {
    let start: usize = before.chars().zip(now.chars()).take_while(|(a, b)| a == b).map(|(c, _)| c.len_utf8()).sum();
    if at <= start {
        return at;
    }
    let end: usize = before[start..].chars().rev().zip(now[start..].chars().rev()).take_while(|(a, b)| a == b).map(|(c, _)| c.len_utf8()).sum();
    if at >= before.len() - end { now.len() - (before.len() - at) } else { now.len() - end }
}

fn clock(task: &Task) -> String {
    task.start_minutes.map(dates::clock).unwrap_or_default()
}

/// A time is of a day: of today, when there was none.
pub fn set_time(task: &mut Task, minutes: Option<u32>) {
    if minutes.is_some() && task.when.as_deref().is_none_or(|when| when == tally_core::model::when::SOMEDAY) {
        task.when = Some(tally_core::model::when::TODAY.into());
    }
    if minutes.is_none() {
        task.duration_minutes = None;
    }
    task.start_minutes = minutes;
}

fn civil(day: Option<&str>) -> Date {
    Date::Single(day.and_then(|day| day.parse().ok()))
}

impl Details {
    pub fn new(id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let task = library(cx).task(&id).cloned().unwrap_or_default();
        let words = library(cx).note(&id).unwrap_or_default();
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("New To-Do").default_value(task.title.clone()));
        let note = cx.new(|cx| TextareaState::new(window, cx).auto_grow(if crate::touch::in_place(window, cx) { 1 } else { 3 }, 24).placeholder("Notes").default_value(words));
        let field = |words: &'static str, window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx).placeholder(words));
        let (check, part, tag) = (field("Add an item", window, cx), field("Add a sub-to-do", window, cx), field("New tag", window, cx));
        let (time, place) = (field("Add a time", window, cx), field("Add a place", window, cx));
        time.update(cx, |field, cx| field.set_value(clock(&task), window, cx));
        place.update(cx, |field, cx| field.set_value(task.location.clone(), window, cx));
        let calendar = |day: Option<&str>, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut calendar = CalendarState::new(window, cx);
                calendar.set_date(civil(day), window, cx);
                calendar
            })
        };
        let when = calendar(task.day(), window, cx);
        let deadline = calendar(task.deadline.as_deref(), window, cx);
        let subscriptions = vec![
            cx.subscribe(&title, |this: &mut Self, _, event: &InputEvent, cx| this.typing(event, |typed| typed.0 = true, cx)),
            cx.subscribe(&note, |this: &mut Self, _, event: &InputEvent, cx| this.typing(event, |typed| typed.1 = true, cx)),
            cx.subscribe_in(&check, window, |this: &mut Self, field, event: &InputEvent, window, cx| {
                this.entered(field, event, |id, words, cx| _ = change(cx, |l| l.add_check(id, words)), window, cx);
            }),
            cx.subscribe_in(&part, window, |this: &mut Self, field, event: &InputEvent, window, cx| {
                this.entered(
                    field,
                    event,
                    |id, words, cx| {
                        let Some(whole) = library(cx).task(id).cloned() else { return };
                        book::add(cx, |l| l.add_task(|t| (t.title, t.parent_id, t.project_id, t.area_id) = (words.into(), Some(whole.id), whole.project_id, whole.area_id)));
                    },
                    window,
                    cx,
                );
            }),
            cx.subscribe_in(&tag, window, |this: &mut Self, field, event: &InputEvent, window, cx| {
                this.entered(
                    field,
                    event,
                    |id, words, cx| {
                        change(cx, |l| {
                            l.add_tag(words)?;
                            l.edit_task(id, |t| if !t.tags.iter().any(|tag| tag == words) { t.tags.push(words.into()) })
                        });
                    },
                    window,
                    cx,
                );
            }),
            cx.subscribe_in(&time, window, |this: &mut Self, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.keep_time(window, cx);
                }
            }),
            cx.subscribe_in(&place, window, |this: &mut Self, field, event: &InputEvent, window, cx| match event {
                // Not for what was put there by the app.
                InputEvent::Change if field.read(cx).focus_handle(cx).is_focused(window) => this.look_for_places(window, cx),
                InputEvent::Blur | InputEvent::PressEnter { .. } => this.keep_place(cx),
                _ => {}
            }),
            cx.subscribe(&when, |this: &mut Self, _, event: &CalendarEvent, cx| {
                let CalendarEvent::Selected(date) = event;
                this.picked(*date, menus::set_when, cx);
            }),
            cx.subscribe(&deadline, |this: &mut Self, _, event: &CalendarEvent, cx| {
                let CalendarEvent::Selected(date) = event;
                this.picked(*date, |task, day| task.deadline = day, cx);
            }),
            cx.observe_in(&book::book(cx), window, |this, _, window, cx| this.follow(window, cx)),
            cx.observe_in(&note, window, |this, _, window, cx| this.say_caret(window, cx)),
            cx.observe(&team::team(cx), |_, _, cx| cx.notify()),
            // Its tab closed, or another to-do chosen, with words not kept yet.
            cx.on_release(|this, cx| {
                this.save(cx);
                team::team(cx).update(cx, |team, _| team.look_away(&this.id));
            }),
        ];
        team::team(cx).update(cx, |team, cx| team.look_at(&id, cx));
        let base = library(cx).note_base(&id).unwrap_or_default();
        Details { id, title, note, check, part, tag, time, place, places: Vec::new(), looking: None, when, deadline, picking: None, base, caret: None, typed: (false, false), saving: None, adding: None, _subscriptions: subscriptions }
    }

    /// As if typed, for the tests.
    #[cfg(test)]
    pub fn type_over(&mut self, title: &str, note: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |field, cx| field.set_value(title.to_string(), window, cx));
        self.note.update(cx, |field, cx| field.set_value(note.to_string(), window, cx));
        self.typed = (true, true);
    }

    #[cfg(test)]
    pub fn words(&self, cx: &App) -> String {
        self.note.read(cx).value().to_string()
    }

    /// What was typed, written now.
    pub fn keep(&mut self, cx: &mut Context<Self>) {
        self.save(cx);
    }

    fn typing(&mut self, event: &InputEvent, mark: fn(&mut (bool, bool)), cx: &mut Context<Self>) {
        match event {
            InputEvent::Change => {
                mark(&mut self.typed);
                self.saving = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(PAUSE).await;
                    let _ = this.update(cx, |this, cx| this.save(cx));
                }));
            }
            InputEvent::Blur | InputEvent::PressEnter { .. } => self.save(cx),
            InputEvent::Focus => {}
        }
    }

    fn save(&mut self, cx: &mut App) {
        let (title, note) = std::mem::take(&mut self.typed);
        if title {
            let words = self.title.read(cx).value().to_string();
            change(cx, |l| l.edit_task(&self.id, |t| t.title = words));
        }
        if note {
            let words = self.note.read(cx).value().to_string();
            let base = std::mem::take(&mut self.base);
            match change(cx, |l| l.edit_note(&self.id, &base, &words)) {
                // What others wrote is given to the field by `follow`.
                Some(now) if now == words => self.base = library(cx).note_base(&self.id).unwrap_or_default(),
                _ => self.base = base,
            }
        }
    }

    fn entered(&mut self, field: &Entity<InputState>, event: &InputEvent, add: impl FnOnce(&str, &str, &mut App), window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(event, InputEvent::PressEnter { .. }) {
            return;
        }
        let words = field.read(cx).value().trim().to_string();
        if !words.is_empty() {
            add(&self.id, &words, cx);
            field.update(cx, |field, cx| field.set_value("", window, cx));
        }
    }

    /// The time as typed. One that is none is put back as it was.
    fn keep_time(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let words = self.time.read(cx).value().trim().to_string();
        let Some(task) = library(cx).task(&self.id).cloned() else { return };
        let minutes = dates::read_clock(&words);
        if (minutes.is_some() || words.is_empty()) && minutes != task.start_minutes {
            change(cx, |l| l.edit_task(&self.id, |t| set_time(t, minutes)));
        }
        let now = library(cx).task(&self.id).map(clock).unwrap_or_default();
        self.time.update(cx, |field, cx| field.set_value(now, window, cx));
    }

    fn keep_place(&mut self, cx: &mut Context<Self>) {
        let words = self.place.read(cx).value().trim().to_string();
        if library(cx).task(&self.id).is_some_and(|task| task.location != words) {
            change(cx, |l| l.edit_task(&self.id, |t| t.location = words));
        }
    }

    /// Ask for places once the typing pauses; without the network there are
    /// none, and what is typed is the place.
    fn look_for_places(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let words = self.place.read(cx).value().to_string();
        let wire = team::team(cx).read(cx).wire.clone();
        self.looking = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let found = cx.background_spawn(async move { tally_core::places::find(&wire, &words).await }).await.unwrap_or_default();
            _ = this.update(cx, |this, cx| {
                this.places = found;
                cx.notify();
            });
        }));
    }

    fn time(&self, task: &Task, cx: &App) -> AnyElement {
        let (id, now) = (task.id.clone(), task.duration_minutes);
        h_flex()
            .child(div().w(px(96.)).child(Input::new(&self.time).small().appearance(false).disabled(book::locked(cx))))
            .when(task.start_minutes.is_some(), |this| {
                this.child(Button::new("length").ghost().small().label(now.map_or("No length".into(), dates::length)).dropdown_menu(move |menu, _, _| {
                    [None, Some(15), Some(30), Some(45), Some(60), Some(90), Some(120), Some(180), Some(240)].into_iter().fold(menu, |menu, length| {
                        let id = id.clone();
                        menu.item(PopupMenuItem::new(length.map_or("No length".into(), dates::length)).checked(length == now).on_click(move |_, _, cx| _ = change(cx, |l| l.edit_task(&id, |t| t.duration_minutes = length))))
                    })
                }))
            })
            .into_any_element()
    }

    /// The places found, under the field while one is being typed.
    fn found(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if self.places.is_empty() || !self.place.read(cx).focus_handle(cx).is_focused(window) {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        Some(
            v_flex()
                .children(self.places.iter().enumerate().map(|(n, place)| {
                    let to = place.clone();
                    // On the press: the click would come after the field is left.
                    h_flex().id(("place", n)).gap_2().px_2().py_1().rounded(cx.theme().radius).text_sm().hover(|this| this.bg(cx.theme().accent)).child(Icon::new(FileIcon("map-pin")).size(px(14.)).flex_none().text_color(muted)).child(div().flex_1().min_w_0().child(place.clone())).on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                        (this.places, this.looking) = (Vec::new(), None);
                        this.place.update(cx, |field, cx| field.set_value(to.clone(), window, cx));
                        this.looking = None;
                        this.keep_place(cx);
                        cx.notify();
                    }))
                }))
                .child(div().px_2().text_xs().text_color(muted).child("Places from OpenStreetMap contributors")),
        )
    }

    fn picked(&mut self, date: Date, set: impl FnOnce(&mut Task, Option<String>), cx: &mut Context<Self>) {
        let day = date.start().map(|day| day.to_string());
        change(cx, |l| l.edit_task(&self.id, |task| set(task, day)));
        self.picking = None;
        cx.notify();
    }

    /// The to-do changed elsewhere: what is not being typed follows it.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = library(cx).task(&self.id).cloned() else { return };
        if !self.typed.0 && self.title.read(cx).value() != task.title {
            self.title.update(cx, |title, cx| title.set_value(task.title.clone(), window, cx));
        }
        for (field, words) in [(&self.time, clock(&task)), (&self.place, task.location.clone())] {
            if !field.read(cx).focus_handle(cx).is_focused(window) && field.read(cx).value() != words {
                field.update(cx, |field, cx| field.set_value(words, window, cx));
            }
        }
        if !self.typed.1 && let Ok(now) = library(cx).note(&self.id) {
            let shown = self.note.read(cx).value().to_string();
            if shown != now {
                self.note.update(cx, |note, cx| {
                    let selected = note.selected_range();
                    note.set_value(now.clone(), window, cx);
                    note.set_selections(vec![(moved(selected.start, &shown, &now)..moved(selected.end, &shown, &now), false)], cx);
                });
            }
            self.base = library(cx).note_base(&self.id).unwrap_or_default();
        }
        for (calendar, day) in [(&self.when, task.day()), (&self.deadline, task.deadline.as_deref())] {
            let date = civil(day);
            if calendar.read(cx).date() != date {
                calendar.update(cx, |calendar, cx| calendar.set_date(date, window, cx));
            }
        }
        cx.notify();
    }

    /// Tell the others where in the notes I write.
    fn say_caret(&mut self, window: &Window, cx: &mut Context<Self>) {
        let note = self.note.read(cx);
        let caret = note.focus_handle(cx).is_focused(window).then(|| note.value().get(..note.cursor()).map_or(0, |before| before.encode_utf16().count()));
        if caret != self.caret {
            self.caret = caret;
            team::team(cx).read(cx).i_am(Some(&self.id), caret);
        }
    }

    /// The others who have this to-do open.
    fn others(&self, cx: &App) -> Option<Div> {
        let there = team::team(cx).read(cx).at(&self.id);
        let names: Vec<&str> = there.iter().map(|p| p.user.as_str()).collect();
        let words = match names.as_slice() {
            [] => return None,
            [one] if there[0].cursor.is_some() => format!("{one} is writing in the notes"),
            [one] => format!("{one} is here too"),
            [first, second] => format!("{first} and {second} are here too"),
            [first, rest @ ..] => format!("{first} and {} others are here too", rest.len()),
        };
        Some(h_flex().gap_2().child(h_flex().gap_1().children(there.iter().take(4).map(|p| crate::workspaces::face(&p.user, &p.color, cx).xsmall()))).child(div().text_xs().text_color(cx.theme().muted_foreground).child(words)))
    }

    /// The others' carets, over the notes.
    fn carets(&self, cx: &App) -> impl IntoElement + use<> {
        let there: Vec<(usize, SharedString, Hsla)> = team::team(cx).read(cx).at(&self.id).into_iter().filter_map(|p| Some((p.cursor?, p.user.into(), team::colour(&p.color, cx)))).collect();
        let note = self.note.clone();
        let font = cx.theme().font_family.clone();
        canvas(
            |_, _, _| {},
            move |_, (), window, cx| {
                let words = note.read(cx).value().to_string();
                for (at, name, colour) in there {
                    // Under white words, whatever the hue.
                    let under = Hsla { l: 0.36, ..colour };
                    let colour = team::readable(colour, cx);
                    let at = from_utf16(&words, at);
                    let Some(place) = note.read(cx).range_to_bounds(&(at..at)) else { continue };
                    window.paint_quad(fill(Bounds::new(place.origin, size(px(2.), place.size.height)), colour));
                    let run = TextRun { len: name.len(), font: gpui_kit::font(font.clone()), color: gpui_kit::white(), background_color: None, underline: None, strikethrough: None };
                    let line = window.text_system().shape_line(name, px(10.), &[run], None);
                    let tag = Bounds::new(place.origin - point(px(0.), px(13.)), size(line.width() + px(8.), px(13.)));
                    window.paint_quad(fill(tag, under).corner_radii(px(3.)));
                    _ = line.paint(tag.origin + point(px(4.), px(0.)), px(13.), TextAlign::Left, None, window, cx);
                }
            },
        )
        .absolute()
        .inset_0()
    }

    /// A day's button and what opens under it: the usual days, and a
    /// calendar for any other.
    fn day(&self, which: Picking, task: &Task, now: &Now, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (id, name, icon, colour, calendar) = match which {
            Picking::When => {
                let icon = menus::whens(now).into_iter().find(|(_, _, when)| when.is_some() && *when == task.when).map_or("calendar-days", |(_, icon, _)| icon);
                ("when", menus::when_name(task.when.as_deref(), now), icon, None, self.when.clone())
            }
            Picking::Deadline => {
                let late = task.deadline.as_deref().is_some_and(|day| task.is_open() && (now.is_past(day) || now.is_today(day)));
                ("deadline", task.deadline.as_deref().map_or("No deadline".into(), |day| dates::relative(day, now)), "hourglass", late.then(looks::late), self.deadline.clone())
            }
        };
        let choices = match which {
            Picking::When => menus::whens(now),
            Picking::Deadline => vec![("Today", "star", Some(now.today.clone())), ("Tomorrow", "sun", Some(dates::add_days(&now.today, 1))), ("No deadline", "x", None)],
        };
        let this = cx.entity().downgrade();
        let opens = this.clone();
        Popover::new(id)
            .open(self.picking == Some(which))
            .on_open_change(move |open, _, cx| {
                let open = *open;
                let _ = opens.update(cx, |this, cx| {
                    this.picking = open.then_some(which);
                    cx.notify();
                });
            })
            .trigger(Button::new(SharedString::from(format!("{id}-button"))).ghost().small().icon(Icon::new(FileIcon(icon))).label(name).when_some(colour, |this, colour| this.text_color(colour)))
            .content(move |_, _, _| {
                v_flex()
                    .gap_2()
                    .child(h_flex().gap_1().flex_wrap().max_w(px(252.)).children(choices.iter().enumerate().map(|(n, (name, icon, day))| {
                        let (this, day) = (this.clone(), day.clone());
                        Button::new(("choice", n)).outline().xsmall().icon(Icon::new(FileIcon(icon))).label(*name).on_click(move |_, _, cx| {
                            let day = day.clone();
                            let _ = this.update(cx, |this, cx| {
                                change(cx, |l| l.edit_task(&this.id, |task| if which == Picking::When { menus::set_when(task, day) } else { task.deadline = day }));
                                this.picking = None;
                                cx.notify();
                            });
                        })
                    })))
                    .child(Calendar::new(&calendar).small())
            })
    }

    fn label(words: &'static str, cx: &App) -> Div {
        div().w(px(76.)).flex_none().text_sm().text_color(cx.theme().muted_foreground).child(words)
    }

    fn heading(words: &'static str, cx: &App) -> Div {
        div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().muted_foreground).child(words)
    }
}

impl Render for Details {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(task) = library(cx).task(&self.id).cloned() else { return div().into_any_element() };
        if crate::touch::in_place(window, cx) {
            return self.card(&task, cx);
        }
        let (now, locked) = (settings::now(), book::locked(cx));
        let id = task.id.clone();
        let (when, deadline) = (self.day(Picking::When, &task, &now, cx).into_any_element(), self.day(Picking::Deadline, &task, &now, cx).into_any_element());
        let (time, found) = (self.time(&task, cx), self.found(window, cx));
        let library = library(cx);
        let project = task.project_id.as_deref().and_then(|id| library.project(id));
        let area = task.area_id.as_deref().and_then(|id| library.area(id));
        let (home, home_icon, home_colour) = match (project, area) {
            (Some(project), _) => (project.name.clone(), "hash", Some(looks::colour(&project.color, cx))),
            (_, Some(area)) => (area.name.clone(), "box", Some(looks::colour(&area.color, cx))),
            _ => ("Inbox".into(), "inbox", None),
        };
        let parts: Vec<Task> = lists::parts(library.state(), &id).into_iter().cloned().collect();
        let known: Vec<String> = library.state().tags.clone();
        let toggle = id.clone();
        let words = v_flex()
            .gap_2()
            .children(self.others(cx))
            .child(
                h_flex()
                    .gap_2()
                    .child(Checkbox::new("done").large().checked(!task.is_open()).when_some(home_colour, Checkbox::color).on_click(move |_, _, cx| _ = change(cx, |l| l.toggle_task(&toggle))))
                    .child(Input::new(&self.title).appearance(false).disabled(locked).text_lg().font_weight(FontWeight::SEMIBOLD)),
            )
            .child(div().relative().child(Textarea::new(&self.note).appearance(false).disabled(locked)).child(self.carets(cx)));
        let line = |label: &'static str, field: AnyElement| h_flex().gap_2().min_h(px(30.)).child(Self::label(label, cx)).child(field);
        let (for_priority, for_move, for_tags) = (task.clone(), task.clone(), id.clone());
        let priority = Button::new("priority")
            .ghost()
            .small()
            .icon(Icon::new(FileIcon("flag")).when_some(task.priority, |icon, p| icon.text_color(looks::priority(p))))
            .label(task.priority.map_or("None", |p| p.label()))
            .dropdown_menu(move |menu, _, _| menus::priorities(menu, &for_priority));
        let home = Button::new("home")
            .ghost()
            .small()
            .icon(Icon::new(FileIcon(home_icon)).when_some(home_colour, |icon, colour| icon.text_color(colour)))
            .label(home)
            .dropdown_menu(move |menu, _, cx| menus::moves(menu, &for_move, cx));
        let on = task.tags.clone();
        let tags = Button::new("tags").ghost().small().icon(Icon::new(FileIcon("tag"))).label(if task.tags.is_empty() { "None".to_string() } else { task.tags.join(", ") }).dropdown_menu(move |mut menu, _, _| {
            menu = menu.scrollable(true).max_h(px(360.));
            for tag in &known {
                let (id, name) = (for_tags.clone(), tag.clone());
                menu = menu.item(PopupMenuItem::new(tag.clone()).checked(on.contains(tag)).on_click(move |_, _, cx| {
                    change(cx, |l| {
                        l.edit_task(&id, |t| match t.tags.iter().position(|tag| *tag == name) {
                            Some(at) => _ = t.tags.remove(at),
                            None => t.tags.push(name.clone()),
                        })
                    });
                }));
            }
            menu
        });
        let fields = v_flex()
            .child(line("When", when))
            .child(line("Time", time))
            .child(line("Deadline", deadline))
            .child(line("Priority", priority.into_any_element()))
            .child(line("Place", div().flex_1().child(Input::new(&self.place).small().appearance(false).disabled(locked)).into_any_element()))
            .children(found)
            .child(line("List", home.into_any_element()))
            .child(line("Tags", tags.into_any_element()))
            .child(line("", Input::new(&self.tag).xsmall().appearance(false).into_any_element()));
        let checks = v_flex().gap_1().child(Self::heading("Checklist", cx)).children(task.checklist.iter().enumerate().map(|(n, check)| {
            let (task, item) = (id.clone(), check.id.clone());
            let (gone_from, gone) = (id.clone(), check.id.clone());
            h_flex()
                .group("check")
                .gap_2()
                .min_h(px(26.))
                .child(Checkbox::new(("check", n)).checked(check.done).on_click(move |_, _, cx| _ = change(cx, |l| l.toggle_check(&task, &item))))
                .child(div().flex_1().min_w_0().text_sm().when(check.done, |this| this.line_through().text_color(cx.theme().muted_foreground)).child(check.title.clone()))
                .child(
                    div()
                        .invisible()
                        .group_hover("check", |this| this.visible())
                        .child(Button::new(("uncheck", n)).ghost().xsmall().icon(Icon::new(FileIcon("x"))).tooltip("Remove").on_click(move |_, _, cx| _ = change(cx, |l| l.delete_check(&gone_from, &gone)))),
                )
        }));
        let parts = v_flex().gap_1().child(Self::heading("Sub-to-dos", cx)).children(parts.into_iter().enumerate().map(|(n, part)| {
            let done = !part.is_open();
            h_flex()
                .gap_2()
                .min_h(px(26.))
                .child(Checkbox::new(("part", n)).checked(done).on_click(move |_, _, cx| _ = change(cx, |l| l.toggle_task(&part.id))))
                .child(div().flex_1().min_w_0().text_sm().when(done, |this| this.line_through().text_color(cx.theme().muted_foreground)).child(part.title.clone()))
        }));
        let canceled = task.status == Status::Canceled;
        let (cancel, trash) = (menus::status(&id, if canceled { Status::Open } else { Status::Canceled }), menus::status(&id, if task.is_trashed() { Status::Open } else { Status::Trashed }));
        let foot = h_flex()
            .gap_2()
            .p_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(Button::new("cancel").ghost().small().icon(Icon::new(FileIcon("circle-slash"))).label(if canceled { "Not canceled" } else { "Cancel" }).on_click(move |_, window, cx| cancel(window, cx)))
            .child(Button::new("trash").ghost().small().icon(Icon::new(FileIcon("trash"))).label(if task.is_trashed() { "Put back" } else { "Trash" }).on_click(move |_, window, cx| trash(window, cx)));
        let rule = || div().h(px(1.)).bg(cx.theme().border);
        v_flex()
            .size_full()
            .text_color(cx.theme().foreground)
            .child(
                div().flex_1().min_h_0().child(
                    v_flex()
                        .size_full()
                        .gap_4()
                        .p_4()
                        .overflow_y_scrollbar()
                        .child(words)
                        .child(rule())
                        .child(fields)
                        .child(rule())
                        .child(checks.child(Input::new(&self.check).small().appearance(false)))
                        .child(parts.child(Input::new(&self.part).small().appearance(false))),
                ),
            )
            .child(foot)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_time_is_of_a_day() {
        let mut task = Task::default();
        set_time(&mut task, Some(540));
        assert_eq!((task.when.as_deref(), task.start_minutes), (Some("today"), Some(540)));
        task.duration_minutes = Some(30);
        set_time(&mut task, None);
        assert_eq!((task.when.as_deref(), task.start_minutes, task.duration_minutes), (Some("today"), None, None));
    }

    #[test]
    fn a_caret_stays_with_its_words() {
        // Before, after and inside what someone else changed.
        assert_eq!(moved(3, "one two three", "one 2 three"), 3);
        assert_eq!(moved(13, "one two three", "one 2 three"), 11);
        assert_eq!(moved(5, "one two three", "one 2 three"), 5);
        assert_eq!(moved(4, "abcd", "éabcd"), 6);
        assert_eq!(moved(2, "ab", ""), 0);
        assert_eq!((from_utf16("🎒 ab", 3), from_utf16("🎒 ab", 0), from_utf16("ab", 9)), (5, 0, 2));
    }
}
