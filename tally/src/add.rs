//! A new to-do on a phone: a card over the keyboard. The days, times,
//! projects and tags typed in it are taken out of its words and shown under
//! them, where a press gives one back as words. It stays for the next one.

use dotts_shell::icons::FileIcon;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tally_core::dates;
use tally_core::model::Task;
use tally_core::words::{self, Kind, Said};

use crate::book::{self, change, library};
use crate::sheets::{self, Of, chip};
use crate::spot::Spot;
use crate::touch::{ROW, pt};
use crate::{looks, menus, settings};

/// What else a place gives the to-dos put in it, such as a column's day.
pub type Gives = std::rc::Rc<dyn Fn(&mut Task)>;

/// Where a new to-do goes: a list, a section of it, and between which
/// others.
#[derive(Clone)]
pub struct Goes {
    pub spot: Spot,
    pub section: Option<String>,
    /// Those it lands among, itself an empty name.
    pub order: Vec<String>,
    pub gives: Option<Gives>,
}

impl Goes {
    pub fn end(spot: Spot) -> Self {
        Goes { spot, section: None, order: Vec::new(), gives: None }
    }
}

/// How dark the page is under it.
pub const SHADE: f32 = 0.28;

pub struct Adding {
    into: Option<Goes>,
    /// Where its shade begins: a page's bar has its own (`Page::shaded`).
    pub under: Pixels,
    title: Entity<InputState>,
    note: Entity<TextareaState>,
    check: Entity<InputState>,
    checks: Vec<String>,
    checking: bool,
    /// What was chosen, over what was typed.
    task: Task,
    /// What was typed that is only words.
    keep: Vec<Kind>,
    said: Said,
    _subscriptions: Vec<Subscription>,
}

impl Adding {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("New To-Do"));
        let note = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 5).placeholder("Notes"));
        let check = cx.new(|cx| InputState::new(window, cx).placeholder("Add an item"));
        let subscriptions = vec![
            cx.subscribe_in(&title, window, |this: &mut Self, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.read(cx),
                InputEvent::PressEnter { .. } => this.add(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&check, window, |this: &mut Self, field, event: &InputEvent, window, cx| {
                let words = field.read(cx).value().trim().to_string();
                if matches!(event, InputEvent::PressEnter { .. }) && !words.is_empty() {
                    this.checks.push(words);
                    field.update(cx, |field, cx| field.set_value("", window, cx));
                    cx.notify();
                }
            }),
        ];
        Adding { into: None, under: px(0.), title, note, check, checks: Vec::new(), checking: false, task: Task::default(), keep: Vec::new(), said: Said::default(), _subscriptions: subscriptions }
    }

    pub fn is_open(&self) -> bool {
        self.into.is_some()
    }

    pub fn open(&mut self, into: Goes, window: &mut Window, cx: &mut Context<Self>) {
        self.file(&into, cx);
        self.into = Some(into);
        self.title.update(cx, |field, cx| field.focus(window, cx));
        self.read(cx);
    }

    /// What its list gives it.
    fn file(&mut self, into: &Goes, cx: &App) {
        self.task = Task::default();
        crate::page::file(&into.spot, &mut self.task, &settings::now(), cx);
        self.task.heading_id = into.section.clone().filter(|_| matches!(into.spot, Spot::Project(_)));
        if into.section.as_deref() == Some(EVENING) {
            self.task.when = Some(tally_core::model::when::EVENING.into());
        }
        if let Some(gives) = &into.gives {
            gives(&mut self.task);
        }
    }

    /// Away; what was typed is kept for the next time.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.into = None;
        window.blur(cx);
        cx.notify();
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let line = self.title.read(cx).value().to_string();
        if line.is_empty() {
            self.keep.clear();
        }
        self.said = words::read(&line, library(cx).state(), &settings::now(), &self.keep);
        cx.notify();
    }

    /// As it would be added now.
    pub fn task(&self, cx: &App) -> Task {
        let (said, mut task) = (&self.said, self.task.clone());
        task.title = said.title.clone();
        if said.when.is_some() {
            task.when = said.when.clone();
        }
        task.start_minutes = said.start_minutes.or(task.start_minutes);
        task.deadline = said.deadline.clone().or(task.deadline);
        if let Some(id) = &said.project {
            if task.project_id.as_ref() != Some(id) {
                task.heading_id = None;
            }
            task.project_id = Some(id.clone());
            task.area_id = library(cx).project(id).and_then(|p| p.area_id.clone());
        }
        for tag in &said.tags {
            if !task.tags.contains(tag) {
                task.tags.push(tag.clone());
            }
        }
        task
    }

    /// Chosen on a sheet: what was typed of the same kind is only words now.
    pub fn set(&mut self, set: impl Fn(&mut Task), cx: &mut Context<Self>) {
        let was = self.task(cx);
        let mut now = was.clone();
        set(&mut now);
        for (changed, kind) in [(was.when != now.when, Kind::When), (was.start_minutes != now.start_minutes, Kind::Time), (was.deadline != now.deadline, Kind::Deadline), (was.project_id != now.project_id, Kind::Project), (was.tags != now.tags, Kind::Tag)] {
            if changed && !self.keep.contains(&kind) && self.said.spans.iter().any(|(_, said)| *said == kind) {
                self.take_out(kind, cx);
            }
        }
        self.task = Task { title: String::new(), ..now };
        cx.notify();
    }

    /// The words of `kind` are dropped from the line without a window to
    /// change the field in: they count for nothing from here.
    fn take_out(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.keep.push(kind);
        self.read(cx);
    }

    pub fn put(&mut self, spot: &Spot, cx: &mut Context<Self>) {
        let place = match spot {
            Spot::Project(id) => (Some(id.clone()), library(cx).project(id).and_then(|p| p.area_id.clone())),
            Spot::Area(id) => (None, Some(id.clone())),
            _ => (None, None),
        };
        self.set(|task| (task.project_id, task.area_id, task.heading_id) = (place.0.clone(), place.1.clone(), None), cx);
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(into) = self.into.clone() else { return };
        let mut task = self.task(cx);
        if task.title.is_empty() {
            task.title = self.title.read(cx).value().trim().to_string();
        }
        if task.title.is_empty() {
            return self.close(window, cx);
        }
        let note = self.note.read(cx).value().to_string();
        let mut checks = std::mem::take(&mut self.checks);
        checks.extend(Some(self.check.read(cx).value().trim().to_string()).filter(|words| !words.is_empty()));
        let tags = task.tags.clone();
        let id = book::add(cx, |l| {
            for tag in &tags {
                l.add_tag(tag)?;
            }
            let id = l.add_task(|t| {
                (t.title, t.when, t.start_minutes, t.duration_minutes, t.deadline) = (task.title, task.when, task.start_minutes, task.duration_minutes, task.deadline);
                (t.project_id, t.area_id, t.heading_id, t.priority, t.tags, t.location) = (task.project_id, task.area_id, task.heading_id, task.priority, task.tags, task.location);
            })?;
            for check in &checks {
                l.add_check(&id, check)?;
            }
            if !note.is_empty() {
                l.set_note(&id, &note)?;
            }
            Ok(id)
        });
        let Some(id) = id else { return };
        if !into.order.is_empty() {
            let order: Vec<&str> = into.order.iter().map(|known| if known.is_empty() { id.as_str() } else { known.as_str() }).collect();
            change(cx, |l| l.reorder_tasks(&order));
        }
        // The next one goes after it.
        let order = into.order.iter().flat_map(|known| if known.is_empty() { vec![id.clone(), String::new()] } else { vec![known.clone()] }).collect();
        let into = Goes { order, ..into };
        self.keep.clear();
        self.checking = false;
        self.file(&into, cx);
        self.into = Some(into);
        for field in [&self.title, &self.check] {
            field.update(cx, |field, cx| field.set_value("", window, cx));
        }
        self.note.update(cx, |field, cx| field.set_value("", window, cx));
        self.title.update(cx, |field, cx| field.focus(window, cx));
        self.read(cx);
    }

    /// As if typed.
    #[cfg(debug_assertions)]
    pub fn type_in(&mut self, line: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |field, cx| field.set_value(line.to_string(), window, cx));
        self.read(cx);
    }

    /// As if typed, for the tests.
    #[cfg(test)]
    pub fn say(&mut self, line: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |field, cx| field.set_value(line.to_string(), window, cx));
        self.read(cx);
        self.add(window, cx);
    }

    fn chips(&self, task: &Task, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (this, now) = (cx.weak_entity(), settings::now());
        let mut chips = Vec::new();
        let mut push = |id: &'static str, icon: &'static str, words: String, colour: Option<Hsla>, open: fn(Of, &mut Window, &mut App)| {
            let of = Of::New(this.clone());
            chips.push(chip(id, icon, words, colour, cx).on_click(move |_, window, cx| open(of.clone(), window, cx)).into_any_element());
        };
        let mut day = task.when.as_deref().map(|when| menus::when_name(Some(when), &now)).unwrap_or("When".into());
        if let Some(minutes) = task.start_minutes {
            day = format!("{day}, {}", dates::clock(minutes));
        }
        push("add-when", "calendar-days", day, task.when.is_some().then(|| looks::list(tally_core::lists::SmartList::Upcoming).1), |of, window, cx| sheets::day(of, false, window, cx));
        if let Some(day) = &task.deadline {
            push("add-deadline", "hourglass", format!("Due {}", dates::relative(day, &now)), None, |of, window, cx| sheets::day(of, true, window, cx));
        }
        let library = library(cx);
        let (home, colour) = match (task.project_id.as_deref().and_then(|id| library.project(id)), task.area_id.as_deref().and_then(|id| library.area(id))) {
            (Some(project), _) => (project.name.clone(), Some(looks::colour(&project.color, cx))),
            (_, Some(area)) => (area.name.clone(), Some(looks::colour(&area.color, cx))),
            _ => ("Inbox".into(), None),
        };
        push("add-list", if colour.is_some() { "hash" } else { "inbox" }, home, colour, sheets::list);
        push("add-priority", "flag", task.priority.map_or("Priority".into(), |p| p.label().into()), task.priority.map(looks::priority), sheets::priority);
        if !task.tags.is_empty() {
            push("add-tags", "tag", task.tags.join(", "), None, sheets::tags);
        }
        if !task.location.is_empty() {
            push("add-place", "map-pin", task.location.split(',').next().unwrap_or_default().into(), None, sheets::place);
        }
        chips
    }
}

/// The evening, where a section is asked for by name.
pub const EVENING: &str = "evening";

impl Render for Adding {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.into.is_none() {
            return div().into_any_element();
        }
        let task = self.task(cx);
        let chips = self.chips(&task, cx);
        let theme = cx.theme().clone();
        let this = cx.weak_entity();
        let tool = |id: &'static str, label: &'static str, icon: &'static str, open: fn(Of, &mut Window, &mut App)| {
            let of = Of::New(this.clone());
            tool(id, label, icon, &theme).on_click(move |_, window, cx| open(of.clone(), window, cx))
        };
        // What was understood, given back as words by a press.
        let line = self.title.read(cx).value().to_string();
        let said = self.said.spans.iter().enumerate().filter_map(|(n, (span, kind))| {
            let (words, kind) = (line.get(span.clone())?.to_string(), *kind);
            Some(
                h_flex()
                    .id(("said", n))
                    .role(Role::Button)
                    .flex_none()
                    .h(px(28.))
                    .px(px(8.))
                    .gap(px(4.))
                    .rounded(px(6.))
                    .bg(theme.primary.opacity(0.14))
                    .text_color(theme.link)
                    .text_size(pt(15.))
                    .child(words)
                    .child(Icon::new(FileIcon("x")).size(px(13.)))
                    .on_click(cx.listener(move |this, _, _, cx| this.take_out(kind, cx))),
            )
        });
        let said: Vec<_> = said.collect();
        let blue = theme.primary;
        let card = v_flex()
            .id("adding")
            .occlude()
            .w_full()
            .max_w(px(600.))
            .p(px(8.))
            .rounded(px(22.))
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .shadow_lg()
            .text_color(theme.foreground)
            .child(h_flex().px(px(8.)).pt(px(4.)).gap(px(12.)).child(div().size(px(20.)).flex_none().rounded(px(6.)).border_1().border_color(theme.muted_foreground.opacity(0.6))).child(Input::new(&self.title).appearance(false).text_size(pt(19.)).px_0()))
            .when(!said.is_empty(), |this| this.child(h_flex().flex_wrap().gap(px(6.)).pl(px(40.)).pb(px(4.)).children(said)))
            .child(div().pl(px(28.)).pb(px(4.)).child(Textarea::new(&self.note).appearance(false).text_size(pt(16.))))
            .children(self.checks.iter().map(|words| h_flex().pl(px(40.)).min_h(px(32.)).gap(px(10.)).child(div().size(px(14.)).rounded_full().border_1().border_color(theme.primary)).child(div().flex_1().min_w_0().text_size(pt(16.)).child(words.clone()))))
            .when(self.checking, |this| this.child(div().pl(px(28.)).child(Input::new(&self.check).appearance(false).text_size(pt(16.)))))
            .child(h_flex().id("add-chips").overflow_x_scroll().gap(px(8.)).px(px(4.)).pb(px(8.)).children(chips))
            .child(
                h_flex()
                    .justify_between()
                    .pt(px(6.))
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .child(tool("add-tool-tags", "Tags", "tag", sheets::tags))
                            .child(tool("add-tool-deadline", "Deadline", "hourglass", |of, window, cx| sheets::day(of, true, window, cx)))
                            .child(self::tool("add-tool-checks", "Checklist", "list-checks", &theme).on_click(cx.listener(|this, _, window, cx| {
                                this.checking = true;
                                this.check.update(cx, |field, cx| field.focus(window, cx));
                                cx.notify();
                            })))
                            .child(tool("add-tool-place", "Place", "map-pin", sheets::place)),
                    )
                    .child(
                        Button::new("add-now")
                            .custom(ButtonCustomVariant::new(cx).color(blue).foreground(gpui_kit::white()).hover(blue).active(blue.opacity(0.85)).shadow(false))
                            .rounded(ButtonRounded::Size(px(20.)))
                            .h(px(40.))
                            .px(px(20.))
                            .bg(blue)
                            .text_color(gpui_kit::white())
                            .child(div().text_size(pt(16.)).font_weight(FontWeight::SEMIBOLD).child("Add"))
                            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                    ),
            );
        div()
            .debug_selector(|| "adding".into())
            .absolute()
            .inset_0()
            .child(div().id("adding-ground").absolute().left_0().right_0().bottom_0().top(self.under).occlude().bg(gpui_kit::black().opacity(SHADE)).on_click(cx.listener(|this, _, window, cx| this.close(window, cx))))
            .child(h_flex().absolute().left(px(8.)).right(px(8.)).bottom(px(8.)).justify_center().child(card))
            .into_any_element()
    }
}

/// A sign to press, 44 points each way.
pub fn tool(id: &'static str, label: &'static str, icon: &'static str, theme: &gpui_kit::component::Theme) -> Button {
    Button::new(id).ghost().size(px(ROW)).p_0().accessibility_label(label).child(Icon::new(FileIcon(icon)).size(px(20.)).text_color(theme.muted_foreground))
}
