//! The to-do in hand, down the window's right: its words, its checklist,
//! and when, where and how much it matters.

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
use crate::{looks, menus, settings};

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
    /// Which day is being picked, and the calendar it is picked on.
    when: Entity<CalendarState>,
    deadline: Entity<CalendarState>,
    picking: Option<Picking>,
    /// Typed and not kept yet.
    typed: (bool, bool),
    saving: Option<gpui_kit::Task<()>>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone, Copy, PartialEq)]
enum Picking {
    When,
    Deadline,
}

fn civil(day: Option<&str>) -> Date {
    Date::Single(day.and_then(|day| day.parse().ok()))
}

impl Details {
    pub fn new(id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let task = library(cx).task(&id).cloned().unwrap_or_default();
        let words = library(cx).note(&id).unwrap_or_default();
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("New To-Do").default_value(task.title.clone()));
        let note = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 24).placeholder("Notes").default_value(words));
        let field = |words: &'static str, window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx).placeholder(words));
        let (check, part, tag) = (field("Add an item", window, cx), field("Add a sub-to-do", window, cx), field("New tag", window, cx));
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
                        change(cx, |l| l.add_task(|t| (t.title, t.parent_id, t.project_id, t.area_id) = (words.into(), Some(whole.id), whole.project_id, whole.area_id)));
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
            cx.subscribe(&when, |this: &mut Self, _, event: &CalendarEvent, cx| {
                let CalendarEvent::Selected(date) = event;
                this.picked(*date, menus::set_when, cx);
            }),
            cx.subscribe(&deadline, |this: &mut Self, _, event: &CalendarEvent, cx| {
                let CalendarEvent::Selected(date) = event;
                this.picked(*date, |task, day| task.deadline = day, cx);
            }),
            cx.observe_in(&book::book(cx), window, |this, _, window, cx| this.follow(window, cx)),
            // Its tab closed, or another to-do chosen, with words not kept yet.
            cx.on_release(|this, cx| this.save(cx)),
        ];
        Details { id, title, note, check, part, tag, when, deadline, picking: None, typed: (false, false), saving: None, _subscriptions: subscriptions }
    }

    /// As if typed, for the tests.
    #[cfg(test)]
    pub fn type_over(&mut self, title: &str, note: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |field, cx| field.set_value(title.to_string(), window, cx));
        self.note.update(cx, |field, cx| field.set_value(note.to_string(), window, cx));
        self.typed = (true, true);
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
            change(cx, |l| l.set_note(&self.id, &words));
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
        for (calendar, day) in [(&self.when, task.day()), (&self.deadline, task.deadline.as_deref())] {
            let date = civil(day);
            if calendar.read(cx).date() != date {
                calendar.update(cx, |calendar, cx| calendar.set_date(date, window, cx));
            }
        }
        cx.notify();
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(task) = library(cx).task(&self.id).cloned() else { return div().into_any_element() };
        let now = settings::now();
        let id = task.id.clone();
        let (when, deadline) = (self.day(Picking::When, &task, &now, cx).into_any_element(), self.day(Picking::Deadline, &task, &now, cx).into_any_element());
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
            .child(
                h_flex()
                    .gap_2()
                    .child(Checkbox::new("done").large().checked(!task.is_open()).when_some(home_colour, Checkbox::color).on_click(move |_, _, cx| _ = change(cx, |l| l.toggle_task(&toggle))))
                    .child(Input::new(&self.title).appearance(false).text_lg().font_weight(FontWeight::SEMIBOLD)),
            )
            .child(Textarea::new(&self.note).appearance(false));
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
            .child(line("Deadline", deadline))
            .child(line("Priority", priority.into_any_element()))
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
