//! The dialog a saved view is made and changed in: its name and colour, and
//! what a to-do must be to show in it.

use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariants as _};
use gpui_kit::component::calendar::Date;
use gpui_kit::component::date_picker::{DatePicker, DatePickerEvent, DatePickerState, DateTime};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};
use tally_core::dates::clock;
use tally_core::model::Priority;
use tally_core::query::{Condition, FIELDS, Field, Match, Query, Scope, Takes, WHEN_STATES};

use crate::book::{change, library};
use crate::spot::Spot;
use crate::{looks, settings};
use dotts_shell::icons::FileIcon;

/// A condition, and the day field that asks for its days.
struct Line {
    condition: Condition,
    days: Option<(Entity<DatePickerState>, Subscription)>,
}

pub struct Builder {
    /// The view changed; a new one when none.
    view: Option<String>,
    name: Entity<InputState>,
    text: Entity<InputState>,
    colour: String,
    icon: String,
    any: Entity<ColorPickerState>,
    query: Query,
    lines: Vec<Line>,
    _heard: [Subscription; 2],
}

const LENGTHS: [u32; 10] = [5, 10, 15, 30, 45, 60, 90, 120, 180, 240];

fn field(key: &str) -> &'static Field {
    FIELDS.iter().find(|f| f.key == key).unwrap_or(&FIELDS[0])
}

fn takes(condition: &Condition) -> Takes {
    field(&condition.field).ops.iter().find(|(key, ..)| *key == condition.op).map_or(Takes::Nothing, |(.., takes)| *takes)
}

/// What a condition asks for to begin with.
fn first(takes: Takes, today: &str) -> Value {
    match takes {
        Takes::Nothing => Value::Null,
        Takes::Tags | Takes::Priorities => json!([]),
        Takes::WhenState => json!("today"),
        Takes::Date => json!(today),
        Takes::DateRange => json!([today, today]),
        Takes::Time => json!(9 * 60),
        Takes::TimeRange => json!([9 * 60, 17 * 60]),
        Takes::Minutes => json!(30),
        Takes::MinutesRange => json!([15, 60]),
    }
}

/// Whether it asks anything: not when nothing is picked of many.
fn asks(condition: &Condition) -> bool {
    !matches!(takes(condition), Takes::Tags | Takes::Priorities) || condition.value.as_array().is_some_and(|picked| !picked.is_empty())
}

/// `item` in what is picked if it was not, and out if it was.
fn flip(value: &mut Value, item: &str) {
    let mut picked: Vec<Value> = value.as_array().cloned().unwrap_or_default();
    match picked.iter().position(|known| known == item) {
        Some(at) => _ = picked.remove(at),
        None => picked.push(item.into()),
    }
    *value = Value::Array(picked);
}

/// Ask for a new view, or change `view`.
pub fn open(view: Option<&str>, window: &mut Window, cx: &mut App) {
    let builder = cx.new(|cx| Builder::new(view, window, cx));
    show(if view.is_some() { "Edit View" } else { "New View" }, builder, window, cx);
}

/// A new view that starts from `query`.
pub fn open_with(query: Query, window: &mut Window, cx: &mut App) {
    let builder = cx.new(|cx| Builder::of(None, query, window, cx));
    show("New View", builder, window, cx);
}

fn show(title: &'static str, builder: Entity<Builder>, window: &mut Window, cx: &mut App) {
    let shown = builder.clone();
    dotts_shell::wake::open_dialog(window, cx, move |dialog, _, _| {
        let builder = shown.clone();
        dialog.title(title).w(px(560.)).child(shown.clone()).footer(dotts_shell::wake::ok_cancel_footer("Save")).on_ok(move |_, window, cx| Builder::save(&builder, window, cx))
    });
    let name = builder.read(cx).name.clone();
    name.update(cx, |name, cx| name.focus(window, cx));
}

impl Builder {
    fn new(view: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::of(view, Query::default(), window, cx)
    }

    fn of(view: Option<&str>, start: Query, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let known = view.and_then(|id| library(cx).view(id)).cloned();
        let (name, colour, icon, query) = known.map_or_else(|| (String::new(), looks::COLOURS[0].1.to_string(), looks::VIEW_ICONS[0].0.to_string(), start), |v| (v.name, v.color, v.icon, v.query));
        let start = looks::colour(&colour, cx);
        let any = cx.new(|cx| ColorPickerState::new(window, cx).default_value(start));
        let picked = cx.subscribe(&any, |this: &mut Self, _, event: &ColorPickerEvent, cx| {
            let ColorPickerEvent::Change(Some(colour)) = event else { return };
            this.colour = looks::hex(*colour);
            cx.notify();
        });
        let words = query.text.clone();
        let text = cx.new(|cx| InputState::new(window, cx).default_value(words).placeholder("Any words"));
        let heard = cx.subscribe(&text, |this: &mut Self, text, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.query.text = text.read(cx).value().to_string();
                cx.notify();
            }
        });
        let conditions = query.conditions.clone();
        let mut builder = Builder { view: view.map(Into::into), name: cx.new(|cx| InputState::new(window, cx).default_value(name).placeholder("Name")), text, colour, icon, any, query, lines: Vec::new(), _heard: [heard, picked] };
        for condition in conditions {
            let line = builder.line(condition, window, cx);
            builder.lines.push(line);
        }
        builder
    }

    fn line(&self, condition: Condition, window: &mut Window, cx: &mut Context<Self>) -> Line {
        let day = |value: &Value| value.as_str().and_then(|day| day.parse::<jiff::civil::Date>().ok());
        let date = match takes(&condition) {
            Takes::Date => Date::Single(day(&condition.value)),
            Takes::DateRange => Date::Range(day(&condition.value[0]), day(&condition.value[1])),
            _ => return Line { condition, days: None },
        };
        let picker = cx.new(|cx| {
            let mut picker = if matches!(date, Date::Range(..)) { DatePickerState::range(window, cx) } else { DatePickerState::new(window, cx) };
            picker.set_date(date, window, cx);
            picker
        });
        let heard = cx.subscribe(&picker, |this, picker, event: &DatePickerEvent, cx| {
            let DatePickerEvent::Change(picked) = event;
            let day = |at: jiff::civil::DateTime| at.date().to_string();
            let value = match picked {
                DateTime::Single(Some(on)) => json!(day(*on)),
                DateTime::Range(Some(from), Some(to)) => json!([day(*from), day(*to)]),
                _ => return,
            };
            if let Some(line) = this.lines.iter_mut().find(|line| line.days.as_ref().is_some_and(|(known, _)| *known == picker)) {
                line.condition.value = value;
                cx.notify();
            }
        });
        Line { condition, days: Some((picker, heard)) }
    }

    /// Ask `key` `op` at this line, or in a new one at the end.
    fn ask(&mut self, at: usize, key: &str, op: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut condition = Condition { field: key.into(), op: op.into(), value: Value::Null };
        let kind = takes(&condition);
        // What was picked is kept where it still answers.
        condition.value = match self.lines.get(at) {
            Some(line) if line.condition.field == key && takes(&line.condition) == kind => line.condition.value.clone(),
            _ => first(kind, &settings::now().today),
        };
        let line = self.line(condition, window, cx);
        if at < self.lines.len() { self.lines[at] = line } else { self.lines.push(line) }
        cx.notify();
    }

    /// Everywhere, or in one area or project.
    fn place(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity().downgrade();
        let state = library(cx).state();
        let mut places = vec![("Everywhere".to_string(), Scope::default())];
        let of = |kind: &str, id: &str| Scope { kind: kind.into(), id: Some(id.into()) };
        let projects = |area: Option<&str>| state.projects.iter().filter(|p| p.area_id.as_deref() == area).map(|p| (p.name.clone(), of("project", &p.id))).collect::<Vec<_>>();
        places.extend(projects(None));
        for area in &state.areas {
            places.push((area.name.clone(), of("area", &area.id)));
            places.extend(projects(Some(&area.id)));
        }
        let now = self.query.scope.clone();
        let name = places.iter().find(|(_, scope)| *scope == now).map_or("Somewhere deleted".to_string(), |(name, _)| name.clone());
        Button::new("where").outline().small().label(name).dropdown_caret(true).dropdown_menu(move |menu, _, _| {
            places.iter().fold(menu.scrollable(true).max_h(px(360.)), |menu, (name, scope)| {
                let (this, scope) = (this.clone(), scope.clone());
                let icon = match scope.kind.as_str() { "area" => "box", "project" => "hash", _ => "layers" };
                menu.item(PopupMenuItem::new(name.clone()).icon(Icon::new(FileIcon(icon))).checked(scope == now).on_click(move |_, _, cx| {
                    _ = this.update(cx, |this, cx| {
                        this.query.scope = scope.clone();
                        cx.notify();
                    });
                }))
            })
        })
    }

    /// What is asked for now.
    fn asked(&self) -> Query {
        Query { conditions: self.lines.iter().map(|line| line.condition.clone()).filter(asks).collect(), text: self.query.text.trim().into(), ..self.query.clone() }
    }

    fn save(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        let builder = this.read(cx);
        let (name, colour, icon, query, view) = (builder.name.read(cx).value().trim().to_string(), builder.colour.clone(), builder.icon.clone(), builder.asked(), builder.view.clone());
        if name.is_empty() {
            builder.name.clone().update(cx, |name, cx| name.focus(window, cx));
            return false;
        }
        match view {
            Some(id) => change(cx, |l| l.edit_view(&id, |v| (v.name, v.color, v.icon, v.query) = (name, colour, icon, query))).is_some(),
            None => {
                let Some(id) = change(cx, |l| l.add_view(&name, &icon, &colour, query)) else { return false };
                crate::show(&Spot::View(id), false, window, cx);
                true
            }
        }
    }

    fn set(&mut self, at: usize, set: impl FnOnce(&mut Value), cx: &mut Context<Self>) {
        if let Some(line) = self.lines.get_mut(at) {
            set(&mut line.condition.value);
            cx.notify();
        }
    }

    /// A number of the condition, picked from a menu; `end` of a range.
    fn number(&self, at: usize, end: Option<usize>, choices: Vec<u32>, words: fn(u32) -> String, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let value = &self.lines[at].condition.value;
        let now = end.map_or(value, |end| &value[end]).as_f64().unwrap_or_default() as u32;
        let this = cx.entity().downgrade();
        Button::new(SharedString::from(format!("number-{at}-{end:?}"))).outline().small().label(words(now)).dropdown_caret(true).dropdown_menu(move |menu, _, _| {
            choices.iter().fold(menu.scrollable(true).max_h(px(300.)), |menu, &choice| {
                let this = this.clone();
                menu.item(PopupMenuItem::new(words(choice)).checked(choice == now).on_click(move |_, _, cx| {
                    _ = this.update(cx, |this, cx| {
                        this.set(at, |value| {
                            match end {
                                None => *value = choice.into(),
                                // The other end gives way.
                                Some(end) => {
                                    value[end] = choice.into();
                                    let other = value[1 - end].as_f64().unwrap_or_default() as u32;
                                    value[1 - end] = if end == 0 { other.max(choice) } else { other.min(choice) }.into();
                                }
                            }
                        }, cx)
                    })
                }))
            })
        })
    }

    fn picks(&self, at: usize, choices: Vec<(String, String)>, many: bool, cx: &mut Context<Self>) -> Div {
        let value = &self.lines[at].condition.value;
        h_flex().flex_wrap().gap_1().children(choices.into_iter().enumerate().map(|(n, (key, words))| {
            let on = if many { value.as_array().is_some_and(|picked| picked.iter().any(|known| *known == *key)) } else { *value == *key };
            Button::new(SharedString::from(format!("pick-{at}-{n}"))).small().map(|this| if on { this.primary() } else { this.outline() }).label(words).on_click(cx.listener(move |this, _, _, cx| {
                this.set(at, |value| if many { flip(value, &key) } else { *value = json!(key) }, cx);
            }))
        }))
    }

    fn answer(&self, at: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let hours = || (0..48).map(|half| half * 30).collect::<Vec<u32>>();
        let length = |minutes: u32| format!("{minutes} min");
        let two = |from: AnyElement, to: AnyElement| h_flex().gap_2().child(from).child("and").child(to).into_any_element();
        let line = &self.lines[at];
        Some(match takes(&line.condition) {
            Takes::Nothing => return None,
            Takes::Tags => {
                let tags: Vec<(String, String)> = library(cx).state().tags.iter().map(|tag| (tag.clone(), tag.clone())).collect();
                if tags.is_empty() {
                    return Some(div().text_sm().text_color(cx.theme().muted_foreground).child("There are no tags yet.").into_any_element());
                }
                self.picks(at, tags, true, cx).into_any_element()
            }
            Takes::Priorities => self.picks(at, Priority::ALL.map(|p| (p.key().into(), p.label().into())).into(), true, cx).into_any_element(),
            Takes::WhenState => self.picks(at, WHEN_STATES.iter().map(|(key, words)| (key.to_string(), words.to_string())).collect(), false, cx).into_any_element(),
            Takes::Date | Takes::DateRange => div().max_w(px(280.)).children(line.days.as_ref().map(|(picker, _)| DatePicker::new(picker).small())).into_any_element(),
            Takes::Time => self.number(at, None, hours(), clock, cx).into_any_element(),
            Takes::TimeRange => two(self.number(at, Some(0), hours(), clock, cx).into_any_element(), self.number(at, Some(1), hours(), clock, cx).into_any_element()),
            Takes::Minutes => self.number(at, None, LENGTHS.into(), length, cx).into_any_element(),
            Takes::MinutesRange => two(self.number(at, Some(0), LENGTHS.into(), length, cx).into_any_element(), self.number(at, Some(1), LENGTHS.into(), length, cx).into_any_element()),
        })
    }

    fn condition(&self, at: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let condition = &self.lines[at].condition;
        let of = field(&condition.field);
        let op = of.ops.iter().find(|(key, ..)| *key == condition.op).unwrap_or(&of.ops[0]).0;
        let words = of.ops.iter().find(|(key, ..)| *key == op).map_or("", |(_, words, _)| words);
        let (fields, ops) = (cx.entity().downgrade(), cx.entity().downgrade());
        v_flex()
            .gap_2()
            .p_2()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .gap_2()
                    .child(Button::new(("field", at)).outline().small().label(of.label).dropdown_caret(true).dropdown_menu(move |menu, _, _| {
                        FIELDS.iter().fold(menu, |menu, field| {
                            let this = fields.clone();
                            menu.item(PopupMenuItem::new(field.label).checked(field.key == of.key).on_click(move |_, window, cx| _ = this.update(cx, |this, cx| this.ask(at, field.key, field.ops[0].0, window, cx))))
                        })
                    }))
                    .child(Button::new(("op", at)).outline().small().label(words).dropdown_caret(true).dropdown_menu(move |menu, _, _| {
                        of.ops.iter().fold(menu, |menu, (key, words, _)| {
                            let this = ops.clone();
                            menu.item(PopupMenuItem::new(*words).checked(*key == op).on_click(move |_, window, cx| _ = this.update(cx, |this, cx| this.ask(at, of.key, key, window, cx))))
                        })
                    }))
                    .child(div().flex_1())
                    .child(Button::new(("remove", at)).ghost().xsmall().icon(Icon::new(FileIcon("x"))).tooltip("Remove").on_click(cx.listener(move |this, _, _, cx| {
                        this.lines.remove(at);
                        cx.notify();
                    }))),
            )
            .children(self.answer(at, cx))
    }
}

impl Render for Builder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let found = self.asked().run(library(cx).state(), &settings::now()).len();
        let label = |words: &'static str| div().w(px(80.)).flex_none().text_sm().text_color(theme.muted_foreground).child(words);
        let any = self.query.matching == Match::Any;
        let lines: Vec<_> = (0..self.lines.len()).map(|at| self.condition(at, cx).into_any_element()).collect();
        v_flex()
            .gap_3()
            .child(h_flex().child(label("Name")).child(div().flex_1().child(Input::new(&self.name))))
            .child(h_flex().child(label("Colour")).child(h_flex().gap_1p5().children(looks::COLOURS.iter().map(|(name, hex)| {
                let on = self.colour == *hex;
                div().id(*name).size(px(20.)).rounded_full().border_2().border_color(if on { theme.foreground } else { gpui_kit::transparent_black() }).p(px(2.)).cursor_pointer().child(div().size_full().rounded_full().bg(looks::colour(hex, cx))).on_click(cx.listener(move |this, _, _, cx| {
                    this.colour = hex.to_string();
                    cx.notify();
                }))
            })).child(ColorPicker::new(&self.any).xsmall().accessibility_label("Another colour"))))
            .child(h_flex().child(label("Icon")).child(h_flex().gap_1().flex_wrap().children(looks::VIEW_ICONS.iter().map(|(name, icon)| {
                let on = looks::view(&self.icon) == *icon;
                Button::new(*name).ghost().small().selected(on).icon(Icon::new(FileIcon(icon)).when(on, |icon| icon.text_color(looks::colour(&self.colour, cx)))).on_click(cx.listener(move |this, _, _, cx| {
                    this.icon = name.to_string();
                    cx.notify();
                }))
            }))))
            .child(h_flex().child(label("Title has")).child(div().flex_1().child(Input::new(&self.text))))
            .child(h_flex().child(label("Where")).child(self.place(cx)))
            .child(
                h_flex()
                    .child(label("Match"))
                    .child(ButtonGroup::new("match").outline().small().child(Button::new("all").label("All").selected(!any)).child(Button::new("any").label("Any").selected(any)).on_click(cx.listener(|this, picked: &Vec<usize>, _, cx| {
                        this.query.matching = if picked.first() == Some(&1) { Match::Any } else { Match::All };
                        cx.notify();
                    })))
                    .child(div().pl_2().text_sm().text_color(theme.muted_foreground).child("of these")),
            )
            .child(v_flex().id("conditions").max_h(px(300.)).overflow_y_scroll().gap_2().children(lines).child(h_flex().child(Button::new("add-condition").ghost().small().icon(Icon::new(FileIcon("plus"))).label("Add a condition").on_click(cx.listener(|this, _, window, cx| {
                let at = this.lines.len();
                this.ask(at, FIELDS[1].key, FIELDS[1].ops[0].0, window, cx);
            })))))
            .child(
                h_flex()
                    .justify_between()
                    .child(Switch::new("completed").small().label("Finished ones too").checked(self.query.include_completed).on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.query.include_completed = *on;
                        cx.notify();
                    })))
                    .child(div().text_sm().text_color(theme.muted_foreground).child(if found == 1 { "1 to-do fits".to_string() } else { format!("{found} to-dos fit") })),
            )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn every_condition_offered_begins_with_an_answer_it_takes() {
        for field in FIELDS {
            for (op, _, kind) in field.ops {
                let condition = Condition { field: field.key.into(), op: (*op).into(), value: first(*kind, "2026-12-26") };
                assert_eq!(takes(&condition), *kind);
                assert_eq!(asks(&condition), !matches!(kind, Takes::Tags | Takes::Priorities), "{} {op}", field.key);
                // It can be said, days and hours and all.
                assert!(!Query { conditions: vec![condition], ..Query::default() }.describe().is_empty());
            }
        }
        let mut value = json!([]);
        flip(&mut value, "high");
        flip(&mut value, "low");
        flip(&mut value, "high");
        assert_eq!(value, json!(["low"]));
    }
}

#[cfg(test)]
impl Builder {
    pub fn fill(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |field, cx| field.set_value(name.to_string(), window, cx));
        self.ask(0, "priority", "is", window, cx);
        self.set(0, |value| flip(value, "high"), cx);
        self.ask(1, "label", "hasAny", window, cx);
    }

    pub fn make(name: &str, view: Option<&str>, window: &mut Window, cx: &mut App) -> bool {
        let builder = cx.new(|cx| Builder::new(view, window, cx));
        builder.update(cx, |builder, cx| builder.fill(name, window, cx));
        Builder::save(&builder, window, cx)
    }
}
