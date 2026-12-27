//! A list on a phone: its name large over its rows, a row swept to the
//! right for when it is and to the left to choose it with others, the to-do
//! in hand as a card in its place, and a + that can be carried to where the
//! new one goes.

use dotts_shell::compact::{self, BarItem, MenuEntry, Room};
use dotts_views::touch::{Sweep, SweepRow, held_to_drag, moved_to_drag};

use gpui_kit::component::Disableable as _;

use super::*;
use crate::add::{Adding, EVENING, Goes};
use crate::find::Finding;
use crate::sheets::{self, Of};
use crate::touch::{FOOT, ROW, plus, pt, round};

#[derive(Default)]
pub(super) struct Touch {
    pub on: bool,
    /// Beside the lists and the details, as on a tablet.
    pub wide: bool,
    /// A to-do opens in its place.
    pub card: bool,
    /// What the bar covers of the page's top.
    top: Pixels,
    /// Chosen together, while choosing.
    picked: Option<HashSet<String>>,
    over: Option<(Entity<Adding>, Entity<Finding>)>,
    /// Where a new one would go, while the + is carried.
    fresh: Option<Landing>,
    #[cfg(debug_assertions)]
    acted: bool,
}

impl Touch {
    pub fn new(window: &Window, cx: &App) -> Self {
        Touch { on: crate::touch::is_touch(window, cx), wide: !crate::touch::is_phone(window, cx), card: crate::touch::in_place(window, cx), ..Touch::default() }
    }
}

/// The + in a finger.
#[derive(Clone)]
struct Fresh;

impl Render for Fresh {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex().size(px(56.)).justify_center().rounded_full().bg(cx.theme().primary).shadow_lg().child(Icon::new(FileIcon("plus")).size(px(26.)).text_color(gpui_kit::white()))
    }
}

impl Page {
    fn over(&mut self, window: &mut Window, cx: &mut Context<Self>) -> (Entity<Adding>, Entity<Finding>) {
        if self.touch.over.is_none() {
            let (adding, finding) = (cx.new(|cx| Adding::new(window, cx)), cx.new(|cx| Finding::new(window, cx)));
            // The page's bars go while it is searched over.
            cx.observe(&finding, |_, _, cx| cx.notify()).detach();
            cx.observe(&adding, |_, _, cx| cx.notify()).detach();
            self.touch.over = Some((adding, finding));
        }
        self.touch.over.clone().expect("it was just made")
    }

    /// Its bars.
    pub(super) fn touch_page(&mut self, room: &Room, window: &mut Window, cx: &mut Context<Self>) -> compact::Page {
        (self.touch.on, self.touch.wide, self.touch.card) = (true, false, true);
        self.touch.top = px(room.top);
        let (adding, _) = self.over(window, cx);
        if adding.read(cx).under != self.touch.top {
            adding.update(cx, |adding, _| adding.under = self.touch.top);
        }
        let (name, ..) = self.named(cx);
        let page = compact::Page::default().title(name).no_bar().under_bars().panels_its_own_way();
        // Its own field and its way out are where the bar is.
        if self.touch.over.as_ref().is_some_and(|(_, finding)| finding.read(cx).is_open()) {
            return page.no_top_bar();
        }
        let page = if adding.read(cx).is_open() { page.shaded(gpui_kit::black().opacity(crate::add::SHADE)) } else { page };
        let icon = |name: &'static str| Icon::new(FileIcon(name));
        let this = cx.weak_entity();
        if let Some(picked) = &self.touch.picked {
            let (all, done) = (this.clone(), this);
            return page
                .title(if picked.is_empty() { "Select".to_string() } else { format!("{} selected", picked.len()) })
                .leading(BarItem::new("select-all", "All", icon("list-checks"), move |_, cx| _ = all.update(cx, |this, cx| this.pick_all(cx))).words(false))
                .action(BarItem::new("select-done", "Done", icon("check"), move |_, cx| _ = done.update(cx, |this, cx| this.pick(None, cx))).words(false));
        }
        if self.in_hand_here() {
            return page.action(
                BarItem::new("card-done", "Done", icon("check"), move |window, cx| {
                    _ = this.update(cx, |this, cx| _ = this.touch_back(window, cx));
                })
                .words(false)
                .selected(true),
            );
        }
        let top = self.list.logical_scroll_top();
        let gone_by = if self.shown.view().is_some() || self.rows.is_empty() { 0. } else if top.item_ix > 0 { 1. } else { ((f32::from(top.offset_in_item) - 12.) / 24.).clamp(0., 1.) };
        let page = page.title_opacity(gone_by);
        if self.gone(cx) {
            return page;
        }
        let (display, lays_out, spot) = (layouts::display(&self.spot), layouts::lays_out(&self.spot), self.spot.clone());
        let page = if lays_out { page.action(BarItem::new("layout", display.layout.label(), icon(if display.filter.is_on() { "list-filter" } else { "chevron-down" }), move |window, cx| sheets::display(&spot, window, cx)).words(true)) } else { page };
        let mut menu = Vec::new();
        let locked = book::locked(cx);
        if !lays_out && !matches!(self.spot, Spot::List(SmartList::Logbook | SmartList::Trash)) {
            let spot = self.spot.clone();
            menu.push(MenuEntry::new("Display", icon("sliders-horizontal"), move |window, cx| sheets::display(&spot, window, cx)));
        }
        if !locked && display.layout == Layout::List && self.rows.iter().any(|row| matches!(row, Row::Task { .. })) {
            menu.push(MenuEntry::new("Select", icon("circle-check"), move |_, cx| _ = this.update(cx, |this, cx| this.pick(Some(HashSet::new()), cx))));
        }
        match &self.spot {
            _ if locked => {}
            Spot::Project(id) => {
                let id = id.clone();
                let with = |act: fn(String, &mut Window, &mut App)| {
                    let id = id.clone();
                    move |window: &mut Window, cx: &mut App| act(id.clone(), window, cx)
                };
                menu.push(MenuEntry::new("New Section", icon("plus"), with(|id, window, cx| menus::ask_name("New Section", "", move |name, _, cx| _ = change(cx, |l| l.add_heading(&id, &name)), window, cx))));
                menu.push(MenuEntry::Rule);
                menu.push(MenuEntry::new("Rename", icon("pencil"), with(|id, window, cx| crate::lists::rename_project(&id, window, cx))));
                menu.push(MenuEntry::new("Description", icon("text-align-start"), with(describe_project)));
                menu.push(MenuEntry::new("Colour", icon("palette"), with(|id, window, cx| {
                    let now = library(cx).project(&id).map(|p| p.color.clone()).unwrap_or_default();
                    let choices = looks::COLOURS.iter().map(|(name, hex)| {
                        let id = id.clone();
                        sheets::Choice::new(*name, "circle", move |_, cx| _ = change(cx, |l| l.edit_project(&id, |p| p.color = hex.to_string()))).colour(looks::colour(hex, cx)).on(now == *hex)
                    });
                    sheets::choose("Colour", choices.collect(), window, cx);
                })));
                menu.push(MenuEntry::new("Emoji", icon("smile"), with(emoji_project)));
                menu.push(MenuEntry::Rule);
                menu.push(MenuEntry::new("Delete Project", icon("trash"), with(|id, window, cx| crate::lists::delete_project(&id, window, cx))).danger());
            }
            Spot::View(id) => {
                let (edit, delete) = (id.clone(), id.clone());
                menu.push(MenuEntry::new("Edit View", icon("pencil"), move |window, cx| crate::builder::open(Some(&edit), window, cx)));
                menu.push(MenuEntry::new("Delete View", icon("trash"), move |window, cx| menus::delete_view(&delete, window, cx)).danger());
            }
            Spot::List(SmartList::Trash) if !self.rows.is_empty() => menu.push(MenuEntry::new("Empty Trash", icon("trash"), empty_trash).danger()),
            _ => {}
        }
        page.menu(menu)
    }

    /// For a capture: `TALLY_ACT=add`, what a press would bring up.
    #[cfg(debug_assertions)]
    pub(super) fn act_for_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(act) = dotts_shell::app::var("ACT").filter(|_| !std::mem::replace(&mut self.touch.acted, true)) else { return };
        // A window behind others draws once, so before that.
        cx.defer_in(window, move |this, window, cx| {
            this.touch.on = crate::touch::is_touch(window, cx);
            this.touch.card = crate::touch::in_place(window, cx);
            let first = this.rows.iter().find_map(|row| if let Row::Task { id, .. } = row { Some(id.clone()) } else { None }).unwrap_or_default();
            let (act, words) = act.split_once(':').map_or((act.as_str(), ""), |(act, words)| (act, words));
            let of = Of::one(&first);
            match act {
                "add" => {
                    this.open_adding(Goes::end(this.here()), window, cx);
                    let (adding, _) = this.over(window, cx);
                    adding.update(cx, |adding, cx| adding.type_in(words, window, cx));
                }
                "find" => {
                    let (_, finding) = this.over(window, cx);
                    finding.update(cx, |finding, cx| {
                        finding.open(window, cx);
                        finding.type_in(words, window, cx);
                    });
                }
                "select" => this.pick(Some([first].into()), cx),
                "scroll" => this.list.scroll_to(ListOffset { item_ix: words.parse().unwrap_or(5), offset_in_item: px(0.) }),
                "when" => sheets::day(of, false, window, cx),
                "deadline" => sheets::day(of, true, window, cx),
                "tags" => sheets::tags(of, window, cx),
                "place" => sheets::place(of, window, cx),
                "list" => sheets::list(of, window, cx),
                "more" => sheets::more(vec![first], window, cx),
                "display" => sheets::display(&this.spot, window, cx),
                "layout" => {
                    let layout = Layout::ALL.iter().find(|layout| layout.label().eq_ignore_ascii_case(words.split('/').next().unwrap_or_default())).copied().unwrap_or_default();
                    let mode = match words.split('/').nth(1) {
                        Some("day") => dotts_views::calendar::Mode::Day,
                        Some("month") => dotts_views::calendar::Mode::Month,
                        _ => dotts_views::calendar::Mode::Week,
                    };
                    layouts::set_display(&this.spot, Display { layout, mode, ..Display::default() }, cx);
                }
                "settings" if words.is_empty() => compact::open_settings(window, cx),
                "settings" => dotts_shell::settings_window::open_at(Some(words), window, cx),
                _ => {}
            }
            cx.notify();
        });
    }

    /// Whether the to-do in hand is a card among the rows.
    fn in_hand_here(&self) -> bool {
        self.chosen.is_some() && self.touch.card && self.shown.view().is_none()
    }

    pub(super) fn touch_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some((adding, finding)) = self.touch.over.clone() {
            if adding.read(cx).is_open() {
                adding.update(cx, |adding, cx| adding.close(window, cx));
                return true;
            }
            if finding.read(cx).is_open() {
                finding.update(cx, |finding, cx| finding.close(window, cx));
                return true;
            }
        }
        if self.touch.picked.is_some() {
            self.pick(None, cx);
            return true;
        }
        if self.chosen.is_some() {
            compact::hide_keyboard(window, cx);
            self.choose(None, cx);
            return true;
        }
        false
    }

    pub(super) fn pick(&mut self, picked: Option<HashSet<String>>, cx: &mut Context<Self>) {
        self.touch.picked = picked;
        cx.notify();
    }

    fn pick_all(&mut self, cx: &mut Context<Self>) {
        let all: HashSet<String> = self.rows.iter().filter_map(|row| if let Row::Task { id, .. } = row { Some(id.clone()) } else { None }).collect();
        // All of them again is none of them.
        let all = if self.touch.picked.as_ref() == Some(&all) { HashSet::new() } else { all };
        self.pick(Some(all), cx);
    }

    fn flip(&mut self, id: &str, cx: &mut Context<Self>) {
        let picked = self.touch.picked.get_or_insert_default();
        if !picked.remove(id) {
            picked.insert(id.into());
        }
        cx.notify();
    }

    /// A to-do was taken in hand: brought clear of the keyboard, or shown
    /// in a sheet over a board, a calendar or a timeline.
    pub(super) fn touch_chosen(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.touch.card {
            return;
        }
        if self.shown.view().is_some() {
            let Some(details) = self.chosen.clone() else { return };
            let this = cx.weak_entity();
            let sheet = compact::Sheet::new("To-Do", move |_, _| div().id("card-sheet").size_full().overflow_y_scroll().px(px(8.)).pb(px(20.)).child(details.clone()).into_any_element())
                .height(0.8)
                .without_close_button()
                .head(|window, cx| sheets::head("To-Do", None, Some(sheets::done(cx)), window))
                .on_closed(move |_, cx| _ = this.update(cx, |this, cx| this.choose(None, cx)));
            // The layout is asked from inside its own update otherwise.
            window.defer(cx, move |window, cx| compact::open_sheet(sheet, window, cx));
            return;
        }
        let view = self.list.viewport_bounds();
        let Some(at) = self.rows.iter().position(|row| matches!(row, Row::Task { id: known, .. } if known == id)) else { return };
        if view.size.height > px(0.) && self.list.bounds_for_item(at).is_none_or(|bounds| bounds.top() > view.top() + view.size.height * 0.4) {
            self.list.scroll_to(ListOffset { item_ix: at, offset_in_item: px(0.) });
            self.list.scroll_by(-(self.touch.top + px(8.)));
        }
    }

    /// Its name, large, over its rows.
    fn touch_header(&self, cx: &App) -> Div {
        let (theme, library) = (cx.theme(), library(cx));
        let ((name, icon, colour), about) = (self.named(cx), self.about(cx));
        let counted = if let Spot::Project(id) = &self.spot {
            let tasks = tally_core::lists::in_project(library.state(), id);
            Some((tasks.iter().filter(|t| !t.is_open()).count(), tasks.len())).filter(|(_, all)| *all > 0)
        } else {
            None
        };
        let open = self.rows.iter().filter(|row| matches!(row, Row::Task { depth: 0, .. })).count();
        let count = match counted {
            Some((done, all)) => format!("{done}/{all}"),
            None if open == 1 => "1 to-do".into(),
            None if open > 0 && self.shown.view().is_none() => format!("{open} to-dos"),
            None => String::new(),
        };
        // An emoji is its sign.
        let signed = matches!(self.spot, Spot::List(_) | Spot::View(_));
        v_flex()
            .pt(self.touch.top)
            .pl(px(18.))
            .pr(px(16.))
            .pb(px(6.))
            .child(
                h_flex()
                    .gap(px(12.))
                    .when(signed, |this| this.child(Icon::new(FileIcon(icon)).size(px(26.)).flex_none().text_color(colour)))
                    .child(div().flex_1().min_w_0().text_size(pt(28.)).line_height(pt(34.)).font_weight(FontWeight::BOLD).child(name))
                    .child(div().flex_none().text_size(pt(15.)).text_color(theme.muted_foreground).child(count))
                    .when_some(counted, |this, (done, all)| this.child(ProgressCircle::new("touch-done").size(px(22.)).color(colour).value(done as f32 * 100. / all as f32))),
            )
            // A board or a calendar needs the room more.
            .when(!about.is_empty() && self.shown.view().is_none(), |this| this.child(div().pt(px(2.)).text_size(pt(15.)).line_height(pt(21.)).text_color(theme.muted_foreground).child(about)))
    }

    /// What is over the rows: the page's name, or while choosing what is
    /// chosen, where no bar of the window's says so.
    fn touch_top(&self, cx: &mut Context<Self>) -> Div {
        if !self.touch.wide {
            return self.touch_header(cx);
        }
        let Some(picked) = &self.touch.picked else { return div().w_full().child(self.header(cx)) };
        let word = |id: &'static str, words: &'static str| Button::new(id).ghost().h(px(ROW)).child(div().text_size(pt(17.)).font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().link).child(words));
        h_flex()
            .px(px(12.))
            .pt_6()
            .pb_2()
            .justify_between()
            .child(word("select-all", "All").on_click(cx.listener(|this, _, _, cx| this.pick_all(cx))))
            .child(div().text_size(pt(17.)).font_weight(FontWeight::SEMIBOLD).child(if picked.is_empty() { "Select".to_string() } else { format!("{} selected", picked.len()) }))
            .child(word("select-done", "Done").on_click(cx.listener(|this, _, _, cx| this.pick(None, cx))))
    }

    pub(super) fn touch_section(&self, at: usize, section: Section, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let accent = section.list.map(looks::list);
        if let Some(day) = section.day.as_deref().and_then(|day| day.parse::<jiff::civil::Date>().ok()) {
            // Upcoming goes by the days: each has its number.
            let here = self.now.today.parse::<jiff::civil::Date>().ok();
            let near = here.is_some_and(|here| (here.year(), here.month()) == (day.year(), day.month()));
            let far = here.is_some_and(|here| here.year() != day.year() && day.month() > here.month());
            let name = if section.title == "Tomorrow" { section.title.clone() } else { day.strftime(if near { "%A" } else if far { "%A, %B %Y" } else { "%A, %B" }).to_string() };
            return h_flex()
                .mt(px(18.))
                .mb(px(4.))
                .mx(px(18.))
                .pb(px(6.))
                .items_baseline()
                .gap(px(10.))
                .border_b_1()
                .border_color(cx.theme().border)
                .child(div().text_size(pt(28.)).line_height(pt(34.)).font_weight(FontWeight::BOLD).child(day.day().to_string()))
                .child(div().text_size(pt(17.)).font_weight(FontWeight::SEMIBOLD).text_color(muted).child(name));
        }
        let fold = section.heading.clone();
        h_flex()
            .min_h(px(ROW))
            .mt(px(14.))
            .pl(px(18.))
            .pr(px(6.))
            .child(
                h_flex()
                    .id(("touch-section", at))
                    .debug_selector(|| format!("section-{}", section.title))
                    .flex_1()
                    .min_w_0()
                    .min_h(px(ROW))
                    .gap(px(8.))
                    .when_some(accent, |this, (icon, colour)| this.child(Icon::new(FileIcon(icon)).size(px(18.)).text_color(colour)))
                    .child(div().truncate().text_size(pt(17.)).font_weight(FontWeight::BOLD).child(section.title.clone()))
                    .when(section.all > 0, |this| this.child(div().flex_none().text_size(pt(13.)).text_color(muted).child(format!("{}/{}", section.done, section.all))))
                    .when(section.heading.is_some(), |this| this.child(Icon::new(FileIcon(if section.folded { "chevron-right" } else { "chevron-down" })).size(px(16.)).flex_none().text_color(muted)))
                    .child(div().flex_1().min_w_0().truncate().text_size(pt(13.)).text_color(muted).child(section.note.clone()))
                    .when_some(fold, |this, id| this.role(Role::Button).on_click(move |_, _, cx| _ = change(cx, |l| l.edit_heading(&id, |h| h.collapsed = !h.collapsed)))),
            )
            .when_some(section.heading.filter(|_| !book::locked(cx)), |this, id| {
                let (title, note) = (section.title, section.note);
                this.child(Button::new(("touch-section-menu", at)).ghost().size(px(ROW)).p_0().accessibility_label("Section menu").child(Icon::new(FileIcon("ellipsis")).size(px(20.)).text_color(muted)).dropdown_menu(move |menu, _, _| section_menu(menu, &id, &title, &note)))
            })
    }

    pub(super) fn touch_task(&self, at: usize, task: Task, depth: usize, folded: Option<bool>, cx: &mut Context<Self>) -> AnyElement {
        let chosen = self.chosen_id(cx).as_ref() == Some(&task.id);
        if chosen && self.touch.card {
            return div().px(px(10.)).py(px(8.)).children(self.chosen.clone()).into_any_element();
        }
        let theme = cx.theme().clone();
        let (done, muted, locked) = (!task.is_open(), theme.muted_foreground, book::locked(cx));
        let (tint, about) = (self.tint(&task, cx), self.said(&task, folded.is_some(), cx));
        let title = if task.title.is_empty() { "New To-Do".to_string() } else { task.title.clone() };
        let picked = self.touch.picked.as_ref().map(|picked| picked.contains(&task.id));
        let (toggle, box_toggle, tap, fold) = (task.id.clone(), task.id.clone(), task.id.clone(), task.id.clone());
        let row = h_flex()
            .items_start()
            .gap(px(2.))
            .pl(px(6.) + INDENT * depth as f32)
            .pr(px(if folded.is_some() && picked.is_none() { 4. } else { 16. }))
            .child(
                h_flex()
                    .id(("touch-done", at))
                    .size(px(ROW))
                    .flex_none()
                    .justify_center()
                    .child(Checkbox::new(("done", at)).large().accessibility_label(title.clone()).checked(done).when_some(tint, Checkbox::color).on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        change(cx, |l| l.toggle_task(&box_toggle));
                    }))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        change(cx, |l| l.toggle_task(&toggle));
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(ROW))
                    .py(px(10.))
                    .gap(px(1.))
                    .child(div().text_size(pt(17.)).line_height(pt(23.)).when(done, |this| this.line_through().text_color(muted)).child(title.clone()))
                    .when(!about.is_empty(), |this| this.child(h_flex().flex_wrap().gap_x(px(10.)).gap_y(px(2.)).text_size(pt(13.)).line_height(pt(19.)).text_color(muted).children(about))),
            )
            .when_some(task.priority, |this, priority| this.child(div().pt(px(13.)).flex_none().child(Icon::new(FileIcon("flag")).size(px(16.)).text_color(looks::priority(priority)))))
            .when_some(folded.filter(|_| picked.is_none()), |this, folded| {
                this.child(Button::new(("touch-parts", at)).ghost().size(px(ROW)).flex_none().p_0().accessibility_label("Sub-to-dos").child(Icon::new(FileIcon(if folded { "chevron-right" } else { "chevron-down" })).size(px(16.)).text_color(muted)).on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.unfold(&fold, folded, cx);
                })))
            })
            .when_some(picked, |this, on| {
                let blue = theme.primary;
                this.child(h_flex().h(px(ROW)).w(px(34.)).flex_none().justify_end().child(h_flex().size(px(22.)).justify_center().rounded_full().border_1().border_color(if on { blue } else { muted.opacity(0.6) }).when(on, |this| this.bg(blue).child(Icon::new(FileIcon("check")).size(px(14.)).text_color(gpui_kit::white())))))
            });
        let held = Held { id: task.id.clone(), title, depth, of: cx.entity_id() };
        let pressed = theme.foreground.opacity(0.05);
        let row = div()
            .id(("row", at))
            .debug_selector(|| format!("row-{}", task.id))
            .relative()
            .w_full()
            .when(self.chosen.is_some() && self.touch.card, |this| this.opacity(0.32))
            .when(picked == Some(true) || chosen, |this| this.bg(theme.primary.opacity(0.08)))
            .active(|this| this.bg(pressed))
            .when(!locked && picked.is_none() && !(self.chosen.is_some() && self.touch.card), |this| {
                this.on_drag(held, |held, _, _, cx| {
                    cx.stop_propagation();
                    cx.new(|_| held.clone())
                })
                .child(held_to_drag())
            })
            .child(row)
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.touch.picked.is_some() {
                    this.flip(&tap, cx);
                } else if this.chosen.is_some() && this.touch.card {
                    // Beside the card is out of it.
                    this.touch_back(window, cx);
                } else {
                    this.select(&tap, window, cx);
                }
            }));
        if locked || picked.is_some() || self.chosen.is_some() && self.touch.card {
            return row.into_any_element();
        }
        let (plan, choose, this) = (task.id.clone(), task.id.clone(), cx.weak_entity());
        let sign = |name: &'static str| move |colour: Hsla| Icon::new(FileIcon(name)).size(px(20.)).text_color(colour).into_any_element();
        SweepRow::new(("sweep", at), row)
            .right(Sweep::new("When", rgb(0xf5c518).into(), rgb(0x3a2f00).into(), move |window, cx| sheets::day(Of::one(&plan), false, window, cx)).icon(sign("calendar-days")))
            .left(Sweep::new("Select", theme.primary, gpui_kit::white(), move |_, cx| _ = this.update(cx, |this, cx| this.pick(Some([choose.clone()].into()), cx))).icon(sign("circle-check")))
            .into_any_element()
    }

    /// Where the + is let go of: between which rows, and what of.
    fn carry_fresh(&mut self, event: &DragMoveEvent<Fresh>, cx: &mut Context<Self>) {
        let at = event.event.position;
        self.touch.fresh = event.bounds.contains(&at).then(|| {
            const EDGE: Pixels = px(48.);
            if at.y < event.bounds.top() + self.touch.top + EDGE {
                self.list.scroll_by(px(-14.));
            } else if at.y > event.bounds.bottom() - EDGE {
                self.list.scroll_by(px(14.));
            }
            let mut gap = self.gap_at(at.y);
            // Between whole to-dos, not inside one.
            while matches!(self.rows.get(gap), Some(Row::Task { depth, .. }) if *depth > 0) {
                gap += 1;
            }
            let mut rows = self.rows.clone();
            rows.push(Row::Task { id: String::new(), depth: 0, folded: None });
            drops::landing(&rows, "", gap, 0)
        }).flatten();
        cx.notify();
    }

    /// The row a finger at `y` is over the start of.
    pub(super) fn gap_at(&self, y: Pixels) -> usize {
        let named = self.touch.on;
        let first = self.list.logical_scroll_top().item_ix;
        let seen = (first..self.rows.len()).map_while(|row| Some((row, self.list.bounds_for_item(row)?)));
        // The name is drawn with the first row, and the room for the buttons
        // with the last.
        let middle = |row: usize, bounds: Bounds<Pixels>| {
            let bottom = bounds.bottom() - if named && row + 1 == self.rows.len() { px(FOOT) } else { px(0.) };
            if row == 0 && named { bottom - px(24.) } else { bounds.top() + (bottom - bounds.top()) / 2. }
        };
        seen.take_while(|(row, bounds)| middle(*row, *bounds) <= y).last().map_or(first, |(row, _)| row + 1)
    }

    fn put_fresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(landing) = self.touch.fresh.take() else { return };
        let section = landing.section.and_then(|at| if let Row::Section(section) = &self.rows[at] { Some(section.clone()) } else { None });
        let evening = self.spot == Spot::List(SmartList::Today) && section.is_some();
        let hand = drops::by_hand(&self.spot) && layouts::display(&self.spot).plain();
        let into = Goes { spot: self.spot.clone(), section: if evening { Some(EVENING.into()) } else { section.and_then(|s| s.heading) }, order: if hand { landing.order } else { Vec::new() }, gives: None };
        self.open_adding(into, window, cx);
    }

    /// A new to-do somewhere in the board or calendar shown.
    pub(super) fn touch_wanted(&mut self, wanted: &crate::layouts::Wanted, window: &mut Window, cx: &mut Context<Self>) {
        self.open_adding(Goes { gives: Some(wanted.0.clone()), ..Goes::end(self.here()) }, window, cx);
    }

    /// As if typed on the card that is up, and added.
    #[cfg(test)]
    pub fn say(&mut self, line: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (adding, _) = self.over(window, cx);
        assert!(adding.read(cx).is_open(), "no card is up");
        adding.update(cx, |adding, cx| adding.say(line, window, cx));
    }

    #[cfg(test)]
    pub fn picked_count(&self) -> Option<usize> {
        self.touch.picked.as_ref().map(HashSet::len)
    }

    fn open_adding(&mut self, into: Goes, window: &mut Window, cx: &mut Context<Self>) {
        let (adding, _) = self.over(window, cx);
        adding.update(cx, |adding, cx| adding.open(into, window, cx));
    }

    /// A new to-do in this list, at its end; the Inbox's, from a list that
    /// takes none.
    fn here(&self) -> Spot {
        if self.takes_new() { self.spot.clone() } else { Spot::List(SmartList::Inbox) }
    }

    fn touch_foot(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        if let Some(picked) = &self.touch.picked {
            let ids: Vec<String> = self.rows.iter().filter_map(|row| if let Row::Task { id, .. } = row { picked.contains(id).then(|| id.clone()) } else { None }).collect();
            let none = ids.is_empty();
            let item = |id: &'static str, label: &'static str, icon: &'static str, act: fn(Vec<String>, &mut Window, &mut App)| {
                let ids = ids.clone();
                Button::new(id)
                    .ghost()
                    .flex_1()
                    .h(px(58.))
                    .p_0()
                    .disabled(none)
                    .child(v_flex().items_center().gap(px(3.)).text_size(pt(12.)).font_weight(FontWeight::MEDIUM).child(Icon::new(FileIcon(icon)).size(px(21.))).child(label))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        act(ids.clone(), window, cx);
                        // Ticked, they are done with.
                        if id == "pick-complete" {
                            this.pick(None, cx);
                        }
                    }))
            };
            let bar = h_flex()
                    .w_full()
                    .max_w(px(560.))
                    .h(px(66.))
                    .px(px(12.))
                    .rounded(px(33.))
                    .bg(if theme.is_dark() { theme.background.blend(gpui_kit::white().opacity(0.08)) } else { theme.background })
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .occlude()
                    .child(item("pick-when", "When", "calendar-days", |ids, window, cx| sheets::day(Of::Tasks(ids), false, window, cx)))
                    .child(item("pick-move", "Move", "folder", |ids, window, cx| sheets::list(Of::Tasks(ids), window, cx)))
                    .child(item("pick-tags", "Tags", "tag", |ids, window, cx| sheets::tags(Of::Tasks(ids), window, cx)))
                    .child(item("pick-complete", "Complete", "circle-check", |ids, _, cx| {
                        for id in ids.iter().filter(|id| library(cx).task(id).is_some_and(|t| t.is_open())).cloned().collect::<Vec<_>>() {
                            change(cx, |l| l.toggle_task(&id));
                        }
                    }))
                    .child(item("pick-more", "More", "ellipsis", sheets::more));
            return Some(h_flex().absolute().left(px(14.)).right(px(14.)).bottom(px(6.)).justify_center().child(bar).into_any_element());
        }
        if self.chosen.is_some() && self.touch.card {
            return None;
        }
        let (press, tap) = (cx.weak_entity(), cx.listener(|this, _: &ClickEvent, window, cx| this.open_adding(Goes::end(this.here()), window, cx)));
        let add = (!book::locked(cx)).then(|| {
            div()
                .id("carry-add")
                .debug_selector(|| "carry-add".into())
                .relative()
                .occlude()
                .on_drag(Fresh, |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.new(|_| Fresh)
                })
                .child(plus(cx).on_click(tap))
                .child(moved_to_drag(move |window, cx| _ = press.update(cx, |this, cx| this.open_adding(Goes::end(this.here()), window, cx))))
        });
        let carrying = self.touch.fresh.is_some() || cx.has_active_drag() && self.landing.is_none();
        let blue = theme.primary;
        let search = if carrying && self.touch.fresh.is_some() {
            h_flex().h(px(46.)).px(px(16.)).gap(px(8.)).rounded_full().bg(theme.background).border_1().border_color(blue).text_color(theme.link).text_size(pt(15.)).font_weight(FontWeight::SEMIBOLD).shadow_md().child(Icon::new(FileIcon("inbox")).size(px(18.))).child("Drop for Inbox").into_any_element()
        } else {
            round("phone-search", "Search", "search", cx)
                .on_click(cx.listener(|this, _, window, cx| {
                    let (_, finding) = this.over(window, cx);
                    finding.update(cx, |finding, cx| finding.open(window, cx));
                }))
                .into_any_element()
        };
        let inbox = div().id("drop-inbox").child(search).on_drop::<Fresh>(cx.listener(|this, _, window, cx| {
            cx.stop_propagation();
            this.touch.fresh = None;
            this.open_adding(Goes::end(Spot::List(SmartList::Inbox)), window, cx);
        }));
        Some(h_flex().absolute().left(px(20.)).right(px(20.)).bottom(px(10.)).items_end().justify_between().child(inbox).children(add).into_any_element())
    }

    pub(super) fn touch_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (gone, theme) = (self.gone(cx), cx.theme().clone());
        let laid = self.shown.view().filter(|_| !gone);
        let blue = theme.primary;
        let note = |title: &'static str, about: SharedString| Empty::new().child(EmptyHeader::new().title(EmptyTitle::new().child(title)).description(EmptyDescription::new().child(about)));
        let rows = list(self.list.clone(), cx.processor(move |this, at, window, cx| {
            let row = this.row(at, window, cx);
            let top = (at == 0).then(|| this.touch_top(cx));
            let (landing, fresh) = (this.landing.as_ref().filter(|_| cx.has_active_drag()), this.touch.fresh.as_ref().filter(|_| cx.has_active_drag()));
            let line = |depth: usize| div().absolute().left(px(48.) + INDENT * depth as f32).right(px(16.)).h(px(2.)).rounded_full().bg(blue);
            let last = at + 1 == this.rows.len();
            let named = |l: &Landing| {
                let section = l.section.and_then(|at| if let Some(Row::Section(section)) = this.rows.get(at) { Some(section.title.clone()) } else { None });
                h_flex().h(px(ROW)).mx(px(12.)).my(px(2.)).px(px(12.)).rounded(px(12.)).border_1().border_dashed().border_color(blue).bg(blue.opacity(0.08)).text_color(cx.theme().link).text_size(pt(15.)).child(section.map_or("New to-do here".to_string(), |name| format!("New to-do in {name}")))
            };
            v_flex()
                .relative()
                .w_full()
                .children(top)
                .children(fresh.filter(|l| l.before == at).map(named))
                .child(div().relative().w_full().child(row).when_some(landing.filter(|l| l.before == at), |this, l| this.child(line(l.depth).top_0())).when_some(landing.filter(|l| last && l.before > at), |this, l| this.child(line(l.depth).bottom_0())))
                .children(fresh.filter(|l| last && l.before > at).map(named))
                // Clear of what floats over the end.
                .when(last, |this| this.child(div().h(px(FOOT))))
                .into_any_element()
        }));
        let body = if gone {
            v_flex().size_full().pt(self.touch.top).child(note("Not here any more", "It was deleted, or is in another workspace.".into()))
        } else if let Some(laid) = laid {
            v_flex().size_full().child(self.touch_top(cx)).child(div().flex_1().min_h_0().w_full().child(laid))
        } else if self.rows.is_empty() {
            let filtered = layouts::display(&self.spot).filter.is_on();
            let spot = self.spot.clone();
            v_flex()
                .size_full()
                .child(self.touch_top(cx))
                .child(if filtered { note("Nothing like that here", "A filter hides what is in this list.".into()) } else { note("Nothing here", if matches!(self.spot, Spot::Project(_)) { "Add this project’s first to-do with the + below.".into() } else { empty(&self.spot).into() }) })
                .when(filtered, |this| this.child(h_flex().justify_center().pb(px(120.)).child(Button::new("show-all").outline().h(px(ROW)).label("Show all").on_click(move |_, _, cx| layouts::show_all(&spot, cx)))))
        } else {
            div().size_full().child(rows.size_full())
        };
        let over = self.touch.over.clone();
        div()
            .id("tally-page")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                div()
                    .id("rows")
                    .size_full()
                    .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, _| this.grab = event.position.x))
                    .on_drag_move::<Held>(cx.listener(|this, event, _, cx| this.drag_over(event, cx)))
                    .on_drop::<Held>(cx.listener(|this, held: &Held, _, cx| this.drop_held(held, cx)))
                    .on_drag_move::<Fresh>(cx.listener(|this, event, _, cx| this.carry_fresh(event, cx)))
                    .on_drop::<Fresh>(cx.listener(|this, _, window, cx| this.put_fresh(window, cx)))
                    .child(body),
            )
            .children(self.touch_foot(cx))
            .when_some(over, |this, (adding, finding)| this.child(finding).child(adding))
            .into_any_element()
    }
}
