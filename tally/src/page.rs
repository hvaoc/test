//! One tab: a list, a project, an area or a saved view, with its to-dos.

mod touch;

use std::collections::HashSet;
use std::path::Path;

use dotts_shell::icons::FileIcon;
use dotts_shell::panels::PanelRequest;
use dotts_shell::{AnyContent, Content, Offer, Panel, settings as kept};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tally_core::dates::{self, Now};
use tally_core::lists::SmartList;
use tally_core::model::{Status, Task, when};

use crate::book::{self, change, library};
use crate::details::{DETAILS, Details};
use crate::drops::{self, Landing};
use crate::groups::{ByDate, ByPriority, Display, Filter, Grouping, Layout, Sorting};
use crate::layouts::{self, Chosen, Shown, Wanted};
use crate::rows::{Row, Section, rows};
use crate::spot::Spot;
use crate::{looks, menus, settings};

actions!(tally, [NewToDo, SelectNext, SelectPrevious, ToggleDone, OpenParts, CloseParts, TrashToDo, Deselect]);

const CONTEXT: &str = "TallyPage";
const COLUMN: f32 = 760.;

pub fn bind_keys(cx: &mut App) {
    // Not while words are being typed.
    let list = Some("TallyPage && !Input");
    cx.bind_keys([
        KeyBinding::new(if cfg!(target_os = "macos") { "cmd-n" } else { "ctrl-n" }, NewToDo, Some(CONTEXT)),
        KeyBinding::new("down", SelectNext, list),
        KeyBinding::new("up", SelectPrevious, list),
        KeyBinding::new("space", ToggleDone, list),
        KeyBinding::new("right", OpenParts, list),
        KeyBinding::new("left", CloseParts, list),
        KeyBinding::new("backspace", TrashToDo, list),
        KeyBinding::new("escape", Deselect, list),
    ]);
}

pub struct Page {
    pub(crate) spot: Spot,
    rows: Vec<Row>,
    now: Now,
    /// The to-dos whose parts are shown.
    opened: HashSet<String>,
    chosen: Option<Entity<Details>>,
    adding: Entity<InputState>,
    /// The section it adds to, when that was asked for.
    into: Option<String>,
    /// The board, calendar or timeline in the list's place.
    shown: Shown,
    _heard: Option<Subscription>,
    list: ListState,
    /// Where the pointer took hold, and where what it drags would land.
    grab: Pixels,
    landing: Option<Landing>,
    touch: touch::Touch,
    focus: FocusHandle,
    _clock: gpui_kit::Task<()>,
    _subscriptions: Vec<Subscription>,
}

/// A to-do dragged in its list.
#[derive(Clone)]
pub struct Held {
    pub id: String,
    title: String,
    depth: usize,
    of: EntityId,
}

impl Render for Held {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        in_hand(self.title.clone().into(), cx)
    }
}

/// What the pointer holds while something is dragged.
pub fn in_hand(name: SharedString, cx: &App) -> Div {
    let theme = cx.theme();
    div().max_w(px(320.)).px_3().py_1p5().rounded(theme.radius).border_1().border_color(theme.border).bg(theme.popover).text_color(theme.popover_foreground).shadow_lg().truncate().child(name)
}

/// How far in a part is drawn.
const INDENT: Pixels = px(24.);

impl EventEmitter<PanelRequest> for Page {}
impl EventEmitter<Chosen> for Page {}
impl EventEmitter<Wanted> for Page {}

/// What a new to-do in `spot` starts with, so that it stays there.
pub fn file(spot: &Spot, task: &mut Task, now: &Now, cx: &App) {
    match spot {
        Spot::List(SmartList::Today) => task.when = Some(when::TODAY.into()),
        Spot::List(SmartList::Someday) => task.when = Some(when::SOMEDAY.into()),
        Spot::List(SmartList::Upcoming) => task.when = Some(dates::add_days(&now.today, 1)),
        Spot::Project(id) => {
            task.area_id = library(cx).project(id).and_then(|project| project.area_id.clone());
            task.project_id = Some(id.clone());
        }
        Spot::Area(id) => task.area_id = Some(id.clone()),
        _ => {}
    }
}

pub fn open(path: &Path, window: &mut Window, cx: &mut App) -> anyhow::Result<AnyContent> {
    let spot = Spot::from_path(path).ok_or_else(|| anyhow::anyhow!("there is no such list"))?;
    let page = cx.new(|cx| Page::new(spot, window, cx));
    let focus = page.focus_handle(cx);
    window.focus(&focus, cx);
    Ok(AnyContent::asking(page))
}

impl Page {
    fn new(spot: Spot, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let adding = cx.new(|cx| InputState::new(window, cx).placeholder("New To-Do"));
        let subscriptions = vec![
            cx.observe(&book::book(cx), |this: &mut Self, _, cx| this.refresh(cx)),
            cx.observe(&crate::team::team(cx), |_: &mut Self, _, cx| cx.notify()),
            cx.observe_global_in::<kept::SettingsGlobal>(window, |this: &mut Self, window, cx| this.lay_out(window, cx)),
            cx.subscribe_in(&cx.entity(), window, |this: &mut Self, _, chosen: &Chosen, window, cx| this.select(&chosen.0, window, cx)),
            cx.subscribe_in(&cx.entity(), window, |this: &mut Self, _, wanted: &Wanted, window, cx| this.touch_wanted(wanted, window, cx)),
            cx.subscribe_in(&adding, window, |this: &mut Self, field, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.add(field, window, cx);
                }
                // Left with nothing typed, it is the whole list's again.
                if matches!(event, InputEvent::Blur) && this.into.is_some() && field.read(cx).value().trim().is_empty() {
                    this.add_into(None, window, cx);
                }
            }),
        ];
        // Midnight, or the hour the day starts at, passes with the window open.
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(30)).await;
                let still = this.update(cx, |this: &mut Self, cx| {
                    if settings::now().today != this.now.today {
                        this.refresh(cx);
                    }
                });
                if still.is_err() {
                    break;
                }
            }
        });
        let mut page = Page {
            spot,
            rows: Vec::new(),
            now: settings::now(),
            opened: HashSet::new(),
            chosen: None,
            adding,
            into: None,
            shown: Shown::List,
            _heard: None,
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            grab: px(0.),
            landing: None,
            touch: touch::Touch::new(window, cx),
            focus: cx.focus_handle(),
            _clock: clock,
            _subscriptions: subscriptions,
        };
        page.lay_out(window, cx);
        page
    }

    /// Take the layout chosen for this list.
    fn lay_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layout = layouts::display(&self.spot).layout;
        if !self.shown.is(layout) {
            (self.shown, self._heard) = Shown::new(layout, &self.spot, window, cx);
        }
        self.refresh(cx);
    }

    /// Work the rows out again, the page left where it was.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.now = settings::now();
        self.shown.fill(&self.spot, &self.now, cx);
        let rows = rows(&self.spot, library(cx), &settings::current(), &self.now, &self.opened);
        if rows.len() != self.rows.len() {
            let top = self.list.logical_scroll_top();
            self.list.reset(rows.len());
            self.list.scroll_to(top);
        } else {
            self.list.remeasure();
        }
        self.rows = rows;
        if self.chosen_id(cx).is_some_and(|id| library(cx).task(&id).is_none()) {
            self.choose(None, cx);
        }
        cx.notify();
    }

    #[cfg(test)]
    pub fn shown_ids(&self) -> Vec<String> {
        self.rows.iter().filter_map(|row| if let Row::Task { id, .. } = row { Some(id.clone()) } else { None }).collect()
    }

    #[cfg(test)]
    pub fn details(&self) -> Option<Entity<Details>> {
        self.chosen.clone()
    }

    pub fn chosen_id(&self, cx: &App) -> Option<String> {
        self.chosen.as_ref().map(|details| details.read(cx).id.clone())
    }

    fn choose(&mut self, details: Option<Entity<Details>>, cx: &mut Context<Self>) {
        let asks = match (&self.chosen, &details) {
            (None, Some(_)) => Some(PanelRequest::Show(DETAILS)),
            (Some(_), None) => Some(PanelRequest::Hide(DETAILS)),
            _ => None,
        };
        self.chosen = details;
        // A phone opens it in its place.
        if let Some(asks) = asks.filter(|_| !self.touch.card) {
            cx.emit(asks);
        }
        cx.notify();
    }

    fn select(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.chosen_id(cx).as_deref() != Some(id) {
            let details = cx.new(|cx| Details::new(id.into(), window, cx));
            self.choose(Some(details), cx);
            self.touch_chosen(id, window, cx);
        }
    }

    /// Choose the to-do `by` rows on, past the sections.
    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let tasks: Vec<(usize, String)> = self.rows.iter().enumerate().filter_map(|(at, row)| if let Row::Task { id, .. } = row { Some((at, id.clone())) } else { None }).collect();
        let chosen = self.chosen_id(cx);
        let next = match tasks.iter().position(|(_, id)| Some(id) == chosen.as_ref()) {
            Some(at) => at.saturating_add_signed(by).min(tasks.len() - 1),
            None => 0,
        };
        if let Some((at, id)) = tasks.get(next) {
            self.bring_up(*at);
            self.select(id, window, cx);
        }
    }

    /// Scroll to the row `at`, clear of the section held at the top.
    fn bring_up(&self, at: usize) {
        // Not drawn yet, the list cannot tell what is in sight.
        if self.list.viewport_bounds().size.height > px(0.) {
            self.list.scroll_to_reveal_item(at);
            if self.list.logical_scroll_top().item_ix < at {
                return;
            }
        }
        self.list.scroll_to(ListOffset { item_ix: at.saturating_sub(2), offset_in_item: px(0.) });
    }

    fn unfold(&mut self, id: &str, open: bool, cx: &mut Context<Self>) {
        if open {
            self.opened.insert(id.into());
        } else {
            self.opened.remove(id);
        }
        self.refresh(cx);
    }

    /// Deleted, here or by someone else, or left behind in another
    /// workspace.
    fn gone(&self, cx: &App) -> bool {
        let library = library(cx);
        match &self.spot {
            Spot::List(_) => false,
            Spot::Project(id) => library.project(id).is_none(),
            Spot::Area(id) => library.area(id).is_none(),
            Spot::View(id) => library.view(id).is_none(),
        }
    }

    /// Nothing is added by hand to what is done, deleted, late or searched for.
    fn takes_new(&self) -> bool {
        !matches!(self.spot, Spot::List(SmartList::Logbook | SmartList::Trash | SmartList::Overdue | SmartList::Anytime) | Spot::View(_))
    }

    fn add(&mut self, field: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let title = field.read(cx).value().trim().to_string();
        if title.is_empty() {
            return;
        }
        let mut filed = Task::default();
        file(&self.spot, &mut filed, &self.now, cx);
        let into = self.into.clone().filter(|id| library(cx).state().headings.iter().any(|h| h.id == *id));
        book::add(cx, |library| library.add_task(|task| (task.title, task.when, task.project_id, task.area_id, task.heading_id) = (title, filed.when, filed.project_id, filed.area_id, into)));
        field.update(cx, |field, cx| field.set_value("", window, cx));
    }

    /// The field for a new to-do, for one in the section `into`. It stays
    /// for the next one.
    pub fn add_into(&mut self, into: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let named = into.as_deref().and_then(|id| library(cx).state().headings.iter().find(|h| h.id == id)).map(|h| h.title.clone());
        self.into = into;
        self.adding.update(cx, |field, cx| {
            field.set_placeholder(named.map_or("New To-Do".into(), |name| format!("New To-Do in {name}")), window, cx);
        });
        if self.into.is_some() {
            self.adding.update(cx, |field, cx| field.focus(window, cx));
        }
        cx.notify();
    }

    /// Its name, its sign and its colour.
    fn named(&self, cx: &App) -> (String, &'static str, Hsla) {
        let library = library(cx);
        match &self.spot {
            Spot::List(list) => {
                let (icon, colour) = looks::list(*list);
                (list.title().to_string(), icon, colour)
            }
            Spot::Project(id) => library.project(id).map(|p| (if p.emoji.is_empty() { p.name.clone() } else { format!("{} {}", p.emoji, p.name) }, "hash", looks::colour(&p.color, cx))).unwrap_or_default(),
            Spot::Area(id) => library.area(id).map(|a| (if a.emoji.is_empty() { a.name.clone() } else { format!("{} {}", a.emoji, a.name) }, "box", looks::colour(&a.color, cx))).unwrap_or_default(),
            Spot::View(id) => library.view(id).map(|v| (v.name.clone(), looks::view(&v.icon), looks::colour(&v.color, cx))).unwrap_or_default(),
        }
    }

    /// What is said under its name.
    fn about(&self, cx: &App) -> String {
        let library = library(cx);
        match &self.spot {
            Spot::List(SmartList::Today) => settings::day_title(&self.now.today),
            Spot::Project(id) => library.project(id).map(|p| p.notes.clone()).unwrap_or_default(),
            Spot::View(id) => library.view(id).map(|v| v.query.describe()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let library = library(cx);
        let muted = cx.theme().muted_foreground;
        let ((name, icon, colour), about) = (self.named(cx), self.about(cx));
        let counted = matches!(self.spot, Spot::Project(_)).then(|| {
            let Spot::Project(id) = &self.spot else { return (0, 0) };
            let tasks = tally_core::lists::in_project(library.state(), id);
            (tasks.iter().filter(|t| !t.is_open()).count(), tasks.len())
        });
        let touch = self.touch.on;
        let has_trash = self.spot == Spot::List(SmartList::Trash) && !self.rows.is_empty();
        v_flex()
            .px_6()
            .pt_6()
            .pb_2()
            .gap_1()
            .child(
                h_flex()
                    .gap_3()
                    .child(Icon::new(FileIcon(icon)).size(px(24.)).text_color(colour))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(24.)).font_weight(FontWeight::BOLD).child(name))
                    .when_some(counted.filter(|(_, all)| *all > 0), |this, (done, all)| {
                        this.child(div().text_sm().text_color(muted).child(format!("{done}/{all}"))).child(ProgressCircle::new("done").small().color(colour).value(done as f32 * 100. / all as f32))
                    })
                    .when(has_trash, |this| {
                        this.child(Button::new("empty-trash").outline().small().label("Empty Trash").on_click(|_, window, cx| empty_trash(window, cx)))
                    })
                    .when(touch && !book::locked(cx) && self.shown.view().is_none() && !self.rows.is_empty(), |this| {
                        this.child(Button::new("select").ghost().h(px(crate::touch::ROW)).label("Select").on_click(cx.listener(|this, _, _, cx| this.pick(Some(HashSet::new()), cx))))
                    })
                    .when(!matches!(self.spot, Spot::List(SmartList::Logbook | SmartList::Trash)), |this| this.child(display_menu(self.spot.clone(), self.touch.on, cx)))
                    .when_some(if let Spot::Project(id) = &self.spot { Some(id.clone()) } else { None }, |this, id| this.child(project_menu(id, touch)))
                    .when_some(if let Spot::View(id) = &self.spot { Some(id.clone()) } else { None }, |this, id| {
                        this.child(Button::new("view-menu").ghost().map(|this| if touch { this.size(px(crate::touch::ROW)) } else { this.small() }).icon(Icon::new(FileIcon("ellipsis"))).tooltip("View").dropdown_menu(move |menu, _, _| menus::view(menu, &id)))
                    }),
            )
            .when(!about.is_empty(), |this| this.child(div().pl(px(36.)).text_sm().text_color(muted).child(about)))
    }

    fn row(&mut self, at: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match self.rows.get(at).cloned() {
            Some(Row::Section(section)) if self.touch.on => self.touch_section(at, section, cx).into_any_element(),
            Some(Row::Section(section)) => self.section(at, section, cx).into_any_element(),
            Some(Row::Task { id, depth, folded }) => match library(cx).task(&id).cloned() {
                Some(task) if self.touch.on => self.touch_task(at, task, depth, folded, cx),
                Some(task) => self.task(at, task, depth, folded, cx).into_any_element(),
                None => div().into_any_element(),
            },
            Some(Row::More { section, left }) => {
                let label = if left > 0 { format!("Show {left} more") } else { "Show fewer".into() };
                h_flex()
                    .px_6()
                    .pt_1()
                    .child(Button::new(("more", at)).ghost().small().text_color(cx.theme().muted_foreground).icon(Icon::new(FileIcon(if left > 0 { "chevron-down" } else { "chevron-up" }))).label(label).on_click(cx.listener(move |this, _, _, cx| this.unfold(&section, left > 0, cx))))
                    .into_any_element()
            }
            None => div().into_any_element(),
        }
    }

    /// The section what is at the top belongs to, once its own row is
    /// scrolled away.
    fn held_section(&self, cx: &mut Context<Self>) -> Option<Div> {
        let top = self.list.logical_scroll_top();
        let at = (0..self.rows.len().min(top.item_ix + 1)).rev().find(|at| matches!(self.rows[*at], Row::Section(_)))?;
        if at == top.item_ix && top.offset_in_item <= px(0.) {
            return None;
        }
        let Row::Section(section) = self.rows[at].clone() else { return None };
        Some(self.section(at, section, cx).pt_2())
    }

    fn section(&self, at: usize, section: Section, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let accent = section.list.map(looks::list);
        h_flex()
            .mx_6()
            .pt_5()
            .pb_1()
            .gap_2()
            .border_b_1()
            .border_color(theme.border)
            .when_some(section.heading.clone(), |this, id| {
                let fold = id.clone();
                this.child(
                    Button::new(("fold", at))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(FileIcon(if section.folded { "chevron-right" } else { "chevron-down" })))
                        .tooltip(if section.folded { "Show" } else { "Hide" })
                        .on_click(move |_, _, cx| _ = change(cx, |l| l.edit_heading(&fold, |h| h.collapsed = !h.collapsed))),
                )
            })
            .when_some(accent, |this, (icon, colour)| this.child(Icon::new(FileIcon(icon)).size(px(16.)).text_color(colour)))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(section.title.clone()))
            .child(div().flex_1().min_w_0().truncate().text_sm().text_color(theme.muted_foreground).child(section.note.clone()))
            .when(section.all > 0, |this| {
                this.child(div().text_xs().text_color(theme.muted_foreground).child(format!("{}/{}", section.done, section.all)))
                    .child(ProgressCircle::new(("section", at)).xsmall().value(section.done as f32 * 100. / section.all as f32))
            })
            .when_some(section.heading.clone().filter(|_| !book::locked(cx)), |this, id| {
                this.child(Button::new(("section-add", at)).ghost().xsmall().icon(Icon::new(FileIcon("plus"))).tooltip("New to-do in this section").on_click(cx.listener(move |this, _, window, cx| this.add_into(Some(id.clone()), window, cx))))
            })
            .when_some(section.heading, |this, id| {
                let (title, note) = (section.title, section.note);
                this.child(Button::new(("section-menu", at)).ghost().xsmall().icon(Icon::new(FileIcon("ellipsis"))).tooltip("Section").dropdown_menu(move |menu, _, _| {
                    section_menu(menu, &id, &title, &note)
                }))
            })
    }

    /// The colour of a to-do's box: its priority's, or its project's.
    fn tint(&self, task: &Task, cx: &App) -> Option<Hsla> {
        let project = task.project_id.as_deref().and_then(|id| library(cx).project(id));
        task.priority.map(looks::priority).or_else(|| project.map(|p| looks::colour(&p.color, cx)))
    }

    /// What a row says under a to-do's title; `parts` when it has some.
    fn said(&self, task: &Task, parts: bool, cx: &App) -> Vec<AnyElement> {
        let library = library(cx);
        let done = !task.is_open();
        let project = task.project_id.as_deref().and_then(|id| library.project(id));
        let area = task.area_id.as_deref().filter(|_| project.is_none()).and_then(|id| library.area(id));
        let in_project = matches!(self.spot, Spot::Project(_));
        let muted = cx.theme().muted_foreground;
        let small = |icon: &'static str, words: String, colour: Hsla| h_flex().gap_1().child(Icon::new(FileIcon(icon)).size(px(12.)).text_color(colour)).when(!words.is_empty(), |this| this.child(words));
        let mut about: Vec<AnyElement> = Vec::new();
        if !in_project && let Some(project) = project {
            about.push(small("hash", project.name.clone(), looks::colour(&project.color, cx)).into_any_element());
        }
        if let Some(area) = area {
            about.push(small("box", area.name.clone(), looks::colour(&area.color, cx)).into_any_element());
        }
        // The day, where the page does not already say it.
        let told = matches!(self.spot, Spot::List(SmartList::Today | SmartList::Upcoming | SmartList::Someday));
        if let Some(when) = task.when.as_deref().filter(|_| !told) {
            let late = !done && task.day().is_some_and(|day| self.now.is_past(day));
            about.push(small("calendar-days", menus::when_name(Some(when), &self.now), if late { looks::late() } else { muted }).into_any_element());
        }
        if let Some(minutes) = task.start_minutes {
            about.push(small("clock", dates::clock(minutes), muted).into_any_element());
        }
        if !task.location.is_empty() {
            about.push(small("map-pin", task.location.split(',').next().unwrap_or_default().to_string(), muted).into_any_element());
        }
        if library.has_note(&task.id) {
            about.push(small("text-align-start", String::new(), muted).into_any_element());
        }
        if !task.checklist.is_empty() {
            about.push(small("list-checks", format!("{}/{}", task.checklist.iter().filter(|c| c.done).count(), task.checklist.len()), muted).into_any_element());
        }
        if parts {
            let all = tally_core::lists::parts(library.state(), &task.id);
            about.push(small("list-tree", format!("{}/{}", all.iter().filter(|t| !t.is_open()).count(), all.len()), muted).into_any_element());
        }
        if let Some(day) = task.deadline.as_deref() {
            let late = !done && (self.now.is_past(day) || self.now.is_today(day));
            let colour = if late { looks::late() } else { muted };
            about.push(small("hourglass", dates::relative(day, &self.now), colour).text_color(colour).into_any_element());
        }
        if let Some((user, colour)) = crate::team::team(cx).read(cx).added_by(&task.id) {
            let colour = crate::team::colour(colour, cx);
            about.push(h_flex().gap_1().px_1p5().rounded_full().border_1().border_color(colour).child(div().size(px(6.)).rounded_full().bg(colour)).child(format!("added by {user}")).into_any_element());
        }
        about.extend(task.tags.iter().map(|tag| Tag::secondary().small().child(tag.clone()).into_any_element()));
        about
    }

    fn task(&self, at: usize, task: Task, depth: usize, folded: Option<bool>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let done = !task.is_open();
        let muted = theme.muted_foreground;
        let tint = self.tint(&task, cx);
        let about = self.said(&task, folded.is_some(), cx);

        let chosen = self.chosen_id(cx).as_ref() == Some(&task.id);
        let title = if task.title.is_empty() { "New To-Do".to_string() } else { task.title.clone() };
        let (toggle, fold, menu) = (task.id.clone(), task.id.clone(), task.id.clone());
        let id = task.id.clone();
        let item = ListItem::new(("task", at))
            .selected(chosen)
            .px_2()
            .py_1p5()
            .rounded(theme.radius)
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.select(&id, window, cx);
            }))
            .child(
                h_flex()
                    .w_full()
                    .items_start()
                    .gap_2()
                    .pl(INDENT * depth as f32)
                    .child(div().w(px(20.)).flex_none().when_some(folded, |this, folded| {
                        this.child(Button::new(("parts", at)).ghost().xsmall().icon(Icon::new(FileIcon(if folded { "chevron-right" } else { "chevron-down" }))).tooltip("Sub-to-dos").on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.unfold(&fold, folded, cx);
                        })))
                    }))
                    .child(div().pt(px(4.)).child(Checkbox::new(("done", at)).accessibility_label(title.clone()).checked(done).when_some(tint, Checkbox::color).on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        change(cx, |l| l.toggle_task(&toggle));
                    })))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().truncate().when(done, |this| this.line_through().text_color(muted)).child(title.clone()))
                            .when(!about.is_empty(), |this| this.child(h_flex().flex_wrap().gap_x_3().gap_y_1().text_xs().text_color(muted).children(about))),
                    )
                    .when_some(task.priority, |this, priority| this.child(div().pt(px(3.)).child(Icon::new(FileIcon("flag")).size(px(14.)).text_color(looks::priority(priority))))),
            );
        let held = Held { id: task.id.clone(), title, depth, of: cx.entity_id() };
        let row = div().id(("row", at)).debug_selector(|| format!("row-{}", task.id)).when(!book::locked(cx), |this| this.on_drag(held, |held, _, _, cx| {
            cx.stop_propagation();
            cx.new(|_| held.clone())
        }));
        div().px_4().child(row.child(item).context_menu(move |popup, window, cx| menus::task(popup, &menu, window, cx)))
    }

    fn drag_over(&mut self, event: &DragMoveEvent<Held>, cx: &mut Context<Self>) {
        let held = event.drag(cx).clone();
        let at = event.event.position;
        if held.of != cx.entity_id() || !drops::by_hand(&self.spot) || !layouts::display(&self.spot).plain() {
            return;
        }
        let landing = event.bounds.contains(&at).then(|| {
            // Held near an edge, the list goes along.
            const EDGE: Pixels = px(36.);
            if at.y < event.bounds.top() + EDGE {
                self.list.scroll_by(px(-14.));
            } else if at.y > event.bounds.bottom() - EDGE {
                self.list.scroll_by(px(14.));
            }
            let gap = self.gap_at(at.y);
            let wanted = held.depth as isize + ((at.x - self.grab) / INDENT).round() as isize;
            drops::landing(&self.rows, &held.id, gap, wanted)
        });
        self.landing = landing.flatten();
        cx.notify();
    }

    fn drop_held(&mut self, held: &Held, cx: &mut Context<Self>) {
        let Some(landing) = self.landing.take().filter(|_| held.of == cx.entity_id()) else { return };
        let section = landing.section.and_then(|at| if let Row::Section(section) = &self.rows[at] { Some(section.clone()) } else { None });
        // What it is now a part of shows it.
        self.opened.extend(landing.parent.clone());
        let (spot, now) = (self.spot.clone(), self.now.clone());
        change(cx, |l| drops::land(l, &spot, &held.id, &landing, section.as_ref(), &now));
        self.refresh(cx);
    }

    fn act(&mut self, cx: &mut Context<Self>, act: impl FnOnce(&mut Self, String, &mut Context<Self>)) {
        if let Some(id) = self.chosen_id(cx) {
            act(self, id, cx);
        }
    }
}

fn icon_of(layout: Layout) -> &'static str {
    match layout {
        Layout::List => "list",
        Layout::Board => "columns-3",
        Layout::Calendar => "calendar-days",
        Layout::Timeline => "chart-gantt",
    }
}

/// How the list is laid out, and for a board how it is grouped and sorted.
fn display_menu(spot: Spot, touch: bool, cx: &App) -> impl IntoElement + use<> {
    let (now, lays_out) = (layouts::display(&spot), layouts::lays_out(&spot));
    // As chosen: a list that has no sections of a project's has its own.
    let grouped = kept::with(|s: &settings::Tally| layouts::chosen(s, &spot).grouping);
    let filtered = now.filter.is_on();
    let name = if lays_out { now.layout.label() } else { "Display" };
    let tags = library(cx).state().tags.clone();
    let label = if filtered { format!("{name} · Filtered") } else { name.to_string() };
    Button::new("display").ghost().map(|this| if touch { this.h(px(crate::touch::ROW)) } else { this.small() }).icon(Icon::new(FileIcon(if filtered { "list-filter" } else { icon_of(now.layout) }))).label(label).tooltip("How it is shown").dropdown_menu(move |mut menu, window, cx| {
        fn choice(spot: &Spot, label: impl Into<SharedString>, on: bool, display: Display) -> PopupMenuItem {
            let spot = spot.clone();
            PopupMenuItem::new(label).checked(on).on_click(move |_, _, cx| layouts::set_display(&spot, display.clone(), cx))
        }
        // The grouping is kept as it was chosen, whatever the layout makes of it.
        let now = Display { grouping: grouped, ..now.clone() };
        if lays_out {
            for &layout in Layout::ALL {
                menu = menu.item(choice(&spot, layout.label(), layout == now.layout, Display { layout, ..now.clone() }).icon(Icon::new(FileIcon(icon_of(layout)))));
            }
            menu = menu.separator();
        }
        if matches!(now.layout, Layout::List | Layout::Board) {
            let (spots, displays) = ([spot.clone(), spot.clone()], [now.clone(), now.clone()]);
            let ([for_group, for_sort], [group, sort]) = (spots, displays);
            menu = menu
                .submenu("Group by", window, cx, move |menu, _, _| {
                    let (sections, board) = (matches!(for_group, Spot::Project(_)), group.layout == Layout::Board);
                    Grouping::ALL.iter().filter(|g| sections || !board || **g != Grouping::Section).fold(menu, |menu, &grouping| {
                        let own = grouping == Grouping::Section && !sections;
                        // A board of a list with no sections is by date unless told.
                        let on = grouping == if board && !sections && group.grouping == Grouping::Section { Grouping::Date } else { group.grouping };
                        menu.item(choice(&for_group, if own { "As the list is" } else { grouping.label() }, on, Display { grouping, ..group.clone() }))
                    })
                })
                .submenu("Sort by", window, cx, move |menu, _, _| {
                    Sorting::ALL.iter().fold(menu, |menu, &sorting| {
                        let own = sorting == Sorting::Manual && !drops::by_hand(&for_sort);
                        menu.item(choice(&for_sort, if own { "As the list is" } else { sorting.label() }, sorting == sort.sorting, Display { sorting, ..sort.clone() }))
                    })
                })
                .separator();
        }
        let ([by_date, by_priority, by_tag], [date, priority, tag]) = ([spot.clone(), spot.clone(), spot.clone()], [now.clone(), now.clone(), now.clone()]);
        let with = |display: &Display, set: &dyn Fn(&mut Filter)| {
            let mut display = display.clone();
            set(&mut display.filter);
            display
        };
        let tags = tags.clone();
        menu = menu
            .submenu("Only dated", window, cx, move |menu, _, _| ByDate::ALL.iter().fold(menu, |menu, &to| menu.item(choice(&by_date, to.label(), to == date.filter.date, with(&date, &|f| f.date = to)))))
            .submenu("Only priority", window, cx, move |menu, _, _| ByPriority::ALL.iter().fold(menu, |menu, &to| menu.item(choice(&by_priority, to.label(), to == priority.filter.priority, with(&priority, &|f| f.priority = to)))))
            .submenu("Only tagged", window, cx, move |menu, _, _| {
                let all = menu.scrollable(true).max_h(px(360.)).item(choice(&by_tag, "All", tag.filter.tag.is_none(), with(&tag, &|f| f.tag = None)));
                tags.iter().fold(all, |menu, name| menu.item(choice(&by_tag, name.clone(), tag.filter.tag.as_ref() == Some(name), with(&tag, &|f| f.tag = Some(name.clone())))))
            });
        if now.filter.is_on() {
            menu = menu.item(choice(&spot, "Show all", false, Display { filter: Filter::default(), ..now.clone() }));
        }
        if matches!(spot, Spot::Project(_)) {
            let on = settings::current().show_completed;
            menu = menu.separator().item(PopupMenuItem::new("Finished to-dos").checked(on).on_click(move |_, _, cx| kept::update::<settings::Tally>(cx, |s| s.show_completed = !on)));
        }
        menu
    })
}

fn project_menu(id: String, touch: bool) -> impl IntoElement {
    Button::new("project-menu").ghost().map(|this| if touch { this.size(px(crate::touch::ROW)) } else { this.small() }).icon(Icon::new(FileIcon("ellipsis"))).tooltip("Project").dropdown_menu(move |menu, window, cx| {
        let (section, rename, delete, paint) = (id.clone(), id.clone(), id.clone(), id.clone());
        let (sign, describe) = (id.clone(), id.clone());
        menu.item(menus::item("New Section", "plus", move |window, cx| {
            let id = section.clone();
            menus::ask_name("New Section", "", move |name, _, cx| _ = change(cx, |l| l.add_heading(&id, &name)), window, cx);
        }))
        .submenu("Colour", window, cx, move |menu, _, cx| {
            let now = library(cx).project(&paint).map(|p| p.color.clone()).unwrap_or_default();
            let (other, was) = (paint.clone(), now.clone());
            let menu = looks::COLOURS.iter().fold(menu, |menu, (name, hex)| {
                let id = paint.clone();
                menu.item(PopupMenuItem::new(*name).icon(Icon::new(FileIcon("hash")).text_color(looks::colour(hex, cx))).checked(now == *hex).on_click(move |_, _, cx| _ = change(cx, |l| l.edit_project(&id, |p| p.color = hex.to_string()))))
            });
            menu.separator().item(menus::item("Another…", "palette", move |window, cx| {
                let id = other.clone();
                menus::ask_colour(&was, move |hex, cx| _ = change(cx, |l| l.edit_project(&id, |p| p.color = hex)), window, cx);
            }))
        })
        .item(menus::item("Emoji…", "smile", move |window, cx| {
            emoji_project(sign.clone(), window, cx);
        }))
        .item(menus::item("Description…", "text-align-start", move |window, cx| {
            describe_project(describe.clone(), window, cx);
        }))
        .item(menus::item("Rename", "pencil", move |window, cx| crate::lists::rename_project(&rename, window, cx)))
        .separator()
        .item(menus::item("Delete Project", "trash", move |window, cx| crate::lists::delete_project(&delete, window, cx)))
    })
}

impl Content for Page {
    fn compact(&mut self, room: &dotts_shell::compact::Room, window: &mut Window, cx: &mut Context<Self>) -> dotts_shell::compact::Page {
        self.touch_page(room, window, cx)
    }

    fn compact_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.touch_back(window, cx)
    }

    /// The words of the to-do in hand are written: it is left, or the app is.
    fn compact_left(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(details) = &self.chosen {
            details.update(cx, |details, cx| details.keep(cx));
        }
        true
    }

    fn offers(&self, _: &App) -> Vec<Offer> {
        self.chosen.iter().map(|_| Offer::new(DETAILS, "Details", 330.)).collect()
    }

    fn put_panels(&mut self, _: Option<Panel>, _: Option<Panel>, _: &mut Window, _: &mut Context<Self>) {}

    fn panel(&mut self, panel: Panel, _: &mut Window, _: &mut Context<Self>) -> Option<AnyElement> {
        (panel == DETAILS).then(|| self.chosen.clone())?.map(IntoElement::into_any_element)
    }

    /// `needle` is a to-do's id: what Tally's search gives for each.
    fn reveal(&mut self, needle: Option<&str>, _: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(debug_assertions)]
        self.act_for_capture(window, cx);
        let Some(task) = needle.and_then(|id| library(cx).task(id)).cloned() else { return };
        let mut above = task.parent_id.clone();
        while let Some(id) = above.take().filter(|id| self.opened.insert(id.clone())) {
            above = library(cx).task(&id).and_then(|t| t.parent_id.clone());
        }
        self.refresh(cx);
        // Among those its section does not show at first.
        if !self.rows.iter().any(|row| matches!(row, Row::Task { id, .. } if *id == task.id)) && let Some(section) = task.heading_id.clone() {
            self.unfold(&section, true, cx);
        }
        if let Some(at) = self.rows.iter().position(|row| matches!(row, Row::Task { id, .. } if *id == task.id)) {
            self.bring_up(at);
        }
        self.select(&task.id, window, cx);
        // Once the dialog it was found in has closed and given the keys back.
        cx.defer_in(window, |this, window, cx| window.focus(&this.focus, cx));
    }
}

impl Focusable for Page {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let phone = crate::touch::is_phone(window, cx);
        self.touch.on = crate::touch::is_touch(window, cx);
        self.touch.wide = !phone;
        let card = crate::touch::in_place(window, cx);
        if self.touch.card != card {
            self.touch.card = card;
            // Turned round with a to-do open: it goes where it now has room.
            if !phone && self.chosen.is_some() {
                let page = cx.entity();
                cx.defer(move |cx| page.update(cx, |_, cx| cx.emit(if card { PanelRequest::Hide(DETAILS) } else { PanelRequest::Show(DETAILS) })));
            }
        }
        self.shown.set_narrow(phone, cx);
        if self.touch.on {
            return self.touch_body(cx);
        }
        let gone = self.gone(cx);
        let laid = self.shown.view().filter(|_| !gone);
        let centred = kept::with(|s: &settings::Tally| s.centered_content);
        let column = |this: Div| this.w_full().when(centred, |this| this.max_w(px(COLUMN)).mx_auto());
        let rows = list(self.list.clone(), cx.processor(move |this, at, window, cx| {
            let row = this.row(at, window, cx);
            let landing = this.landing.as_ref().filter(|_| cx.has_active_drag());
            let line = |depth: usize| div().absolute().left(px(44.) + INDENT * depth as f32).right_6().h(px(2.)).rounded_full().bg(cx.theme().primary);
            let last = at + 1 == this.rows.len();
            div()
                .relative()
                .w_full()
                .when(centred, |this| this.max_w(px(COLUMN)).mx_auto())
                .child(row)
                .when_some(landing.filter(|l| l.before == at), |this, l| this.child(line(l.depth).top_0()))
                .when_some(landing.filter(|l| last && l.before > at), |this, l| this.child(line(l.depth).bottom_0()))
                .into_any_element()
        }));
        v_flex()
            .id("tally-page")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &NewToDo, window, cx| {
                if this.takes_new() {
                    this.adding.update(cx, |field, cx| field.focus(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &SelectNext, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, window, cx| this.step(-1, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleDone, _, cx| this.act(cx, |_, id, cx| _ = change(cx, |l| l.toggle_task(&id)))))
            .on_action(cx.listener(|this, _: &TrashToDo, _, cx| this.act(cx, |_, id, cx| _ = change(cx, |l| l.set_status(&id, Status::Trashed)))))
            .on_action(cx.listener(|this, _: &OpenParts, _, cx| this.act(cx, |this, id, cx| this.unfold(&id, true, cx))))
            .on_action(cx.listener(|this, _: &CloseParts, _, cx| this.act(cx, |this, id, cx| this.unfold(&id, false, cx))))
            .on_action(cx.listener(|this, _: &Deselect, _, cx| this.choose(None, cx)))
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .when(!gone, |this| this.child(if laid.is_some() { div().w_full() } else { column(div()) }.child(self.header(cx))))
            .when(self.takes_new() && laid.is_none() && !book::locked(cx) && !gone, |this| {
                this.child(column(div()).child(div().px_6().pb_1().child(Input::new(&self.adding).appearance(false).prefix(Icon::new(FileIcon("plus")).size(px(16.)).text_color(cx.theme().muted_foreground)))))
            })
            .child(div().id("rows").flex_1().min_h_0()
                .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, _| this.grab = event.position.x))
                .on_drag_move::<Held>(cx.listener(|this, event, _, cx| this.drag_over(event, cx)))
                .on_drop::<Held>(cx.listener(|this, held: &Held, _, cx| this.drop_held(held, cx)))
                .map(|this| {
                if let Some(laid) = laid {
                    this.pt_2().child(laid)
                } else if gone {
                    this.child(Empty::new().child(EmptyHeader::new().title(EmptyTitle::new().child("Not here any more")).description(EmptyDescription::new().child("It was deleted, or is in another workspace."))))
                } else if self.rows.is_empty() && layouts::display(&self.spot).filter.is_on() {
                    let spot = self.spot.clone();
                    this.child(Empty::new().child(EmptyHeader::new().title(EmptyTitle::new().child("Nothing like that here")).description(EmptyDescription::new().child("A filter hides what is in this list."))).child(Button::new("show-all").outline().small().label("Show all").on_click(move |_, _, cx| {
                        layouts::show_all(&spot, cx);
                    })))
                } else if self.rows.is_empty() {
                    this.child(Empty::new().child(EmptyHeader::new().title(EmptyTitle::new().child("Nothing here")).description(EmptyDescription::new().child(empty(&self.spot)))))
                } else {
                    this.relative().child(rows.size_full()).when_some(self.held_section(cx), |this, section| this.child(div().id("held-section").absolute().top_0().left_0().right_0().bg(cx.theme().background).child(column(div()).child(section)))).vertical_scrollbar(&self.list)
                }
            }))
            .into_any_element()
    }
}

fn empty_trash(window: &mut Window, cx: &mut App) {
    menus::confirm("Empty the Trash?", "Every to-do in it is deleted for good. This can’t be undone.", "Empty Trash", |_, cx| _ = change(cx, |l| l.empty_trash()), window, cx);
}

fn emoji_project(id: String, window: &mut Window, cx: &mut App) {
    let now = library(cx).project(&id).map(|p| p.emoji.clone()).unwrap_or_default();
    menus::ask_words("Project Emoji", "One emoji, or nothing", &now, true, move |sign, _, cx| _ = change(cx, |l| l.edit_project(&id, |p| p.emoji = menus::one_sign(&sign))), window, cx);
}

fn describe_project(id: String, window: &mut Window, cx: &mut App) {
    let now = library(cx).project(&id).map(|p| p.notes.clone()).unwrap_or_default();
    menus::ask_words("Description", "What this project is for", &now, true, move |words, _, cx| _ = change(cx, |l| l.edit_project(&id, |p| p.notes = words)), window, cx);
}

/// What can be done to a section.
fn section_menu(menu: PopupMenu, id: &str, title: &str, note: &str) -> PopupMenu {
    let (rename, delete, name) = (id.to_string(), id.to_string(), title.to_string());
    let (describe, about, up, down) = (id.to_string(), note.to_string(), id.to_string(), id.to_string());
    menu.item(menus::item("Rename", "pencil", move |window, cx| {
        let id = rename.clone();
        menus::ask_name("Rename Section", &name, move |name, _, cx| _ = change(cx, |l| l.edit_heading(&id, |h| h.title = name)), window, cx);
    }))
    .item(menus::item(if note.is_empty() { "Add Description" } else { "Edit Description" }, "text-align-start", move |window, cx| {
        let id = describe.clone();
        menus::ask_words("Description", "What this section is for", &about, true, move |words, _, cx| _ = change(cx, |l| l.edit_heading(&id, |h| h.description = words)), window, cx);
    }))
    .item(menus::item("Move Up", "arrow-up", move |_, cx| move_section(&up, -1, cx)))
    .item(menus::item("Move Down", "arrow-down", move |_, cx| move_section(&down, 1, cx)))
    .separator()
    .item(menus::item("Delete Section", "trash", move |window, cx| {
        let id = delete.clone();
        menus::confirm("Delete this section?", "Its to-dos stay in the project. This can’t be undone.", "Delete Section", move |_, cx| _ = change(cx, |l| l.delete_heading(&id)), window, cx);
    }))
}

/// Move a section `by` places among its project's.
fn move_section(id: &str, by: isize, cx: &mut App) {
    let Some(project) = library(cx).state().headings.iter().find(|h| h.id == id).and_then(|h| h.project_id.clone()) else { return };
    let mut ids: Vec<String> = library(cx).headings(&project).iter().map(|h| h.id.clone()).collect();
    let Some(at) = ids.iter().position(|known| known == id) else { return };
    let to = at.saturating_add_signed(by).min(ids.len() - 1);
    let held = ids.remove(at);
    ids.insert(to, held);
    change(cx, |l| l.lay_out_project(&[], &ids.iter().map(String::as_str).collect::<Vec<_>>()));
}

fn empty(spot: &Spot) -> &'static str {
    match spot {
        Spot::List(SmartList::Inbox) => "To-dos with no list and no day land here.",
        Spot::List(SmartList::Today) => "Nothing is planned for today.",
        Spot::List(SmartList::Upcoming) => "To-dos planned for a later day show here.",
        Spot::List(SmartList::Overdue) => "Nothing is late.",
        Spot::List(SmartList::Anytime) => "To-dos you could start now show here.",
        Spot::List(SmartList::Someday) => "Put off what can wait, and it is kept here.",
        Spot::List(SmartList::Logbook) => "What you finish is kept here.",
        Spot::List(SmartList::Trash) => "The Trash is empty.",
        Spot::Project(_) => "Add this project’s first to-do above.",
        Spot::Area(_) => "To-dos with a day in this area’s projects show here.",
        Spot::View(_) => "No to-do fits this view now.",
    }
}
