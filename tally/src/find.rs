//! Search on a phone, over the screen it was asked for from: the lists and
//! the to-dos the words are in, fewer with each filter, and kept as a view.

use dotts_shell::icons::FileIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tally_core::dates::{self, Now};
use tally_core::lists;
use tally_core::model::{State, Status, Task};
use tally_core::query::Query;

use crate::book::{self, change, library};
use crate::groups::{ByDate, ByPriority, Filter};
use crate::sheets::{self, Choice, chip};
use crate::spot::Spot;
use crate::touch::{ROW, pt};
use crate::{looks, menus, settings};

const MOST: usize = 100;

pub struct Finding {
    on: bool,
    words: Entity<InputState>,
    only: Filter,
    deadline: bool,
    _subscriptions: Vec<Subscription>,
}

/// A list the words are in the name of.
fn places(words: &str, state: &State) -> Vec<Spot> {
    let words = words.trim().to_lowercase();
    if words.is_empty() {
        return Vec::new();
    }
    let has = |name: &str| words.split_whitespace().all(|word| name.to_lowercase().contains(word));
    let mut found: Vec<Spot> = lists::SmartList::ALL.iter().filter(|list| has(list.title())).map(|list| Spot::List(*list)).collect();
    found.extend(state.projects.iter().filter(|p| p.status == Status::Open && has(&p.name)).map(|p| Spot::Project(p.id.clone())));
    found.extend(state.areas.iter().filter(|a| has(&a.name)).map(|a| Spot::Area(a.id.clone())));
    found.extend(state.views.iter().filter(|v| has(&v.name)).map(|v| Spot::View(v.id.clone())));
    found
}

impl Finding {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let words = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let subscriptions = vec![
            cx.subscribe(&words, |_: &mut Self, _, event: &InputEvent, cx| if matches!(event, InputEvent::Change) { cx.notify() }),
            cx.observe(&book::book(cx), |_, _, cx| cx.notify()),
        ];
        Finding { on: false, words, only: Filter::default(), deadline: false, _subscriptions: subscriptions }
    }

    pub fn is_open(&self) -> bool {
        self.on
    }

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.on = true;
        self.words.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        cx.notify();
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.on = false;
        window.blur(cx);
        cx.notify();
    }

    /// As if typed.
    #[cfg(debug_assertions)]
    pub fn type_in(&mut self, line: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.words.update(cx, |field, cx| field.set_value(line.to_string(), window, cx));
        cx.notify();
    }

    fn found<'a>(&self, state: &'a State, now: &Now, cx: &App) -> Vec<&'a Task> {
        let words = self.words.read(cx).value().to_string();
        let filtered = self.only.is_on() || self.deadline;
        if words.trim().is_empty() && !filtered {
            return Vec::new();
        }
        let query = Query { text: words, include_completed: true, ..Query::default() };
        // No words with a filter: all that the filter keeps.
        let tasks: Vec<&Task> = if query.is_empty() { state.tasks.iter().filter(|t| t.is_open()).collect() } else { query.run(state, now) };
        tasks.into_iter().filter(|t| self.only.keeps(t, now) && (!self.deadline || t.deadline.is_some())).collect()
    }

    fn go(&mut self, spot: Spot, task: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
        window.defer(cx, move |window, cx| crate::show_task(&spot, task.as_deref(), window, cx));
    }

    fn filters(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        let theme = cx.theme().clone();
        let on = |chip: Stateful<Div>, on: bool| chip.when(on, |this| this.bg(theme.primary.opacity(0.16)).text_color(theme.link));
        fn pick(name: &'static str, choices: Vec<(SharedString, bool, Box<dyn Fn(&mut Finding)>)>, this: &WeakEntity<Finding>, window: &mut Window, cx: &mut App) {
            let choices = choices.into_iter().map(|(label, on, set)| {
                let this = this.clone();
                Choice::new(label, "list-filter", move |_, cx| {
                    _ = this.update(cx, |this, cx| {
                        set(this);
                        cx.notify();
                    });
                })
                .on(on)
            });
            sheets::choose(name, choices.collect(), window, cx);
        }
        let (by_priority, by_date, by_tag) = (self.only.priority, self.only.date, self.only.tag.clone());
        let (one, two, three, tag) = (this.clone(), this.clone(), this, by_tag.clone());
        h_flex()
            .id("find-filters")
            .flex_none()
            .overflow_x_scroll()
            .gap(px(8.))
            .px(px(16.))
            .py(px(8.))
            .child(on(chip("find-priority", "flag", if by_priority == ByPriority::All { "Priority".into() } else if by_priority == ByPriority::None { "No priority".into() } else { format!("{} priority", by_priority.label()) }, None, cx), by_priority != ByPriority::All).on_click(move |_, window, cx| {
                pick("Priority", ByPriority::ALL.iter().map(|&to| (to.label().into(), to == by_priority, Box::new(move |this: &mut Finding| this.only.priority = to) as Box<dyn Fn(&mut Finding)>)).collect(), &one, window, cx);
            }))
            .child(on(chip("find-date", "calendar-days", if by_date == ByDate::All { "Date" } else { by_date.label() }, None, cx), by_date != ByDate::All).on_click(move |_, window, cx| {
                pick("Date", ByDate::ALL.iter().map(|&to| (to.label().into(), to == by_date, Box::new(move |this: &mut Finding| this.only.date = to) as Box<dyn Fn(&mut Finding)>)).collect(), &two, window, cx);
            }))
            .child(on(chip("find-tag", "tag", tag.clone().unwrap_or("Tag".into()), None, cx), tag.is_some()).on_click(move |_, window, cx| {
                let known = library(cx).state().tags.clone();
                let all = [None].into_iter().chain(known.into_iter().map(Some));
                pick("Tag", all.map(|to| (to.clone().unwrap_or("All".into()).into(), to == by_tag, Box::new(move |this: &mut Finding| this.only.tag = to.clone()) as Box<dyn Fn(&mut Finding)>)).collect(), &three, window, cx);
            }))
            .child(on(chip("find-deadline", "hourglass", "Deadline", None, cx), self.deadline).on_click(cx.listener(|this, _, _, cx| {
                this.deadline = !this.deadline;
                cx.notify();
            })))
    }

    /// The same search as a view that stays.
    fn as_view(&self, cx: &App) -> Query {
        use serde_json::json;
        use tally_core::query::Condition;
        let mut conditions = Vec::new();
        let mut add = |field: &str, op: &str, value: serde_json::Value| conditions.push(Condition { field: field.into(), op: op.into(), value });
        match self.only.priority {
            ByPriority::All => {}
            ByPriority::High => add("priority", "is", json!(["high"])),
            ByPriority::Medium => add("priority", "is", json!(["medium"])),
            ByPriority::Low => add("priority", "is", json!(["low"])),
            ByPriority::None => add("priority", "none", json!(null)),
        }
        match self.only.date {
            ByDate::All => {}
            ByDate::Overdue => add("when", "state", json!("overdue")),
            ByDate::Today => add("when", "state", json!("today")),
            ByDate::Upcoming => add("when", "state", json!("scheduled")),
            ByDate::None => add("when", "state", json!("unscheduled")),
        }
        if let Some(tag) = &self.only.tag {
            add("label", "hasAny", json!([tag]));
        }
        if self.deadline {
            add("deadline", "exists", json!(null));
        }
        Query { text: self.words.read(cx).value().trim().to_string(), conditions, include_completed: false, ..Query::default() }
    }
}

/// `title` with the words looked for in the accent.
fn marked(title: &str, words: &str, cx: &App) -> StyledText {
    let style = HighlightStyle { color: Some(cx.theme().link), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
    StyledText::new(title.to_string()).with_highlights(crate::search::ranges(title, words).into_iter().map(|range| (range, style)))
}

impl Render for Finding {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.on {
            return div().into_any_element();
        }
        let (theme, now) = (cx.theme().clone(), settings::now());
        let (muted, pressed) = (theme.muted_foreground, theme.foreground.opacity(0.05));
        let words = self.words.read(cx).value().to_string();
        let library = library(cx);
        let state = library.state();
        let found = self.found(state, &now, cx);
        let all = found.len();
        let heading = |name: &'static str, n: usize| h_flex().px(px(20.)).pt(px(14.)).pb(px(4.)).gap(px(8.)).text_size(pt(13.)).font_weight(FontWeight::SEMIBOLD).text_color(muted).child(name).child(n.to_string());
        let spots = places(&words, state);
        let lists: Vec<_> = spots
            .iter()
            .enumerate()
            .map(|(n, spot)| {
                let (name, sign, count) = match spot {
                    Spot::List(list) => {
                        let (icon, colour) = looks::list(*list);
                        (list.title().to_string(), Icon::new(FileIcon(icon)).size(px(20.)).text_color(colour).into_any_element(), String::new())
                    }
                    Spot::Project(id) => {
                        let project = library.project(id);
                        let tasks = lists::in_project(state, id);
                        let done = tasks.iter().filter(|t| !t.is_open()).count();
                        let ring = ProgressCircle::new(("find-ring", n)).size(px(18.)).color(looks::colour(project.map_or("", |p| &p.color), cx)).value(if tasks.is_empty() { 0. } else { done as f32 * 100. / tasks.len() as f32 });
                        (project.map(|p| p.name.clone()).unwrap_or_default(), ring.into_any_element(), if tasks.is_empty() { String::new() } else { format!("{done}/{}", tasks.len()) })
                    }
                    Spot::Area(id) => (library.area(id).map(|a| a.name.clone()).unwrap_or_default(), Icon::new(FileIcon("box")).size(px(20.)).text_color(muted).into_any_element(), String::new()),
                    Spot::View(id) => library.view(id).map(|v| (v.name.clone(), Icon::new(FileIcon(looks::view(&v.icon))).size(px(20.)).text_color(looks::colour(&v.color, cx)).into_any_element(), String::new())).unwrap_or((String::new(), div().into_any_element(), String::new())),
                };
                let to = spot.clone();
                h_flex()
                    .id(("find-list", n))
                    .role(Role::Button)
                    .h(px(ROW))
                    .px(px(20.))
                    .gap(px(14.))
                    .active(|this| this.bg(pressed))
                    .child(h_flex().w(px(22.)).flex_none().justify_center().child(sign))
                    .child(div().flex_1().min_w_0().truncate().text_size(pt(17.)).child(marked(&name, &words, cx)))
                    .child(div().text_size(pt(13.)).text_color(muted).child(count))
                    .on_click(cx.listener(move |this, _, window, cx| this.go(to.clone(), None, window, cx)))
            })
            .collect();
        let tasks: Vec<_> = found
            .into_iter()
            .take(MOST)
            .enumerate()
            .map(|(n, task)| {
                let mut about = Vec::new();
                if let Some(when) = task.when.as_deref() {
                    about.push(menus::when_name(Some(when), &now));
                }
                if let Some(day) = task.deadline.as_deref() {
                    about.push(format!("due {}", dates::relative(day, &now)));
                }
                about.extend(task.project_id.as_deref().and_then(|id| library.project(id)).map(|p| p.name.clone()));
                let (spot, id, toggle, done) = (Spot::of(task, state, &now), task.id.clone(), task.id.clone(), !task.is_open());
                h_flex()
                    .id(("find-task", n))
                    .role(Role::Button)
                    .items_start()
                    .pl(px(9.))
                    .pr(px(16.))
                    .active(|this| this.bg(pressed))
                    .child(h_flex().size(px(ROW)).flex_none().justify_center().child(Checkbox::new(("find-done", n)).large().checked(done).on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        change(cx, |l| l.toggle_task(&toggle));
                    })))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .min_h(px(ROW))
                            .py(px(10.))
                            .child(div().text_size(pt(17.)).line_height(pt(23.)).when(done, |this| this.text_color(muted)).child(marked(&task.title, &words, cx)))
                            .when(!about.is_empty(), |this| this.child(div().text_size(pt(13.)).line_height(pt(19.)).text_color(muted).child(about.join(" · ")))),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.go(spot.clone(), Some(id.clone()), window, cx)))
            })
            .collect();
        let asked = !words.trim().is_empty() || self.only.is_on() || self.deadline;
        let nothing = asked && lists.is_empty() && all == 0;
        v_flex()
            .id("finding")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                h_flex()
                    .flex_none()
                    .h(px(62.))
                    .pl(px(16.))
                    .pr(px(8.))
                    .gap(px(4.))
                    .child(h_flex().flex_1().min_w_0().h(px(ROW)).rounded(px(22.)).bg(theme.foreground.opacity(0.06)).child(Input::new(&self.words).appearance(false).cleanable(true).text_size(pt(17.)).prefix(Icon::new(FileIcon("search")).size(px(18.)).text_color(muted))))
                    .child(Button::new("find-cancel").ghost().h(px(ROW)).px(px(8.)).text_color(theme.link).child(div().text_size(pt(17.)).child("Cancel")).on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))),
            )
            .child(self.filters(cx))
            .child(
                v_flex()
                    .id("find-results")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pb(px(20.))
                    .when(!lists.is_empty(), |this| this.child(heading("Lists", lists.len())).children(lists))
                    .when(all > 0, |this| this.child(heading("To-dos", all)).children(tasks))
                    .when(all > MOST, |this| this.child(div().px(px(20.)).py(px(8.)).text_size(pt(13.)).text_color(muted).child(format!("The first {MOST} are shown. Type more to find fewer."))))
                    .when(nothing, |this| this.child(div().pt(px(60.)).text_center().text_size(pt(15.)).text_color(muted).child("Nothing found.")))
                    .when(asked && all > 0 && !book::locked(cx), |this| {
                        this.child(h_flex().justify_center().pt(px(16.)).child(chip("find-save", "bookmark", "Save as a view", None, cx).h(px(ROW)).on_click(cx.listener(|this, _, window, cx| {
                            let query = this.as_view(cx);
                            crate::builder::open_with(query, window, cx);
                        }))))
                    }),
            )
            .into_any_element()
    }
}
