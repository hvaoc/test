//! Home on a phone: the lists, the areas with their projects, and the saved
//! views, each a row that opens over it.

use super::*;
use crate::team::{self, Going};
use crate::touch::{self, FOOT, ROW, pt, round};

pub fn open(window: &mut Window, cx: &mut App) -> AnyView {
    let home = cx.new(|cx| Home { _subscriptions: heard(window, cx), scroll: ScrollHandle::new(), adding: cx.new(|cx| crate::add::Adding::new(window, cx)), finding: cx.new(|cx| crate::find::Finding::new(window, cx)) });
    cx.set_global(Now(home.downgrade()));
    home.into()
}

/// Home as it is in the phone's one window.
struct Now(WeakEntity<Home>);
impl Global for Now {}

/// What going back undoes on Home before the app is left.
pub fn back(window: &mut Window, cx: &mut App) -> bool {
    let Some(home) = cx.try_global::<Now>().and_then(|now| now.0.upgrade()) else { return false };
    let (adding, finding) = (home.read(cx).adding.clone(), home.read(cx).finding.clone());
    if adding.read(cx).is_open() {
        adding.update(cx, |adding, cx| adding.close(window, cx));
    } else if finding.read(cx).is_open() {
        finding.update(cx, |finding, cx| finding.close(window, cx));
    } else {
        return false;
    }
    true
}

struct Home {
    _subscriptions: Vec<Subscription>,
    scroll: ScrollHandle,
    adding: Entity<crate::add::Adding>,
    finding: Entity<crate::find::Finding>,
}

/// One row: its sign, its name and what is at its end.
fn line(id: impl Into<ElementId>, sign: impl IntoElement, name: impl IntoElement, spot: Spot, cx: &App) -> Stateful<Div> {
    let pressed = cx.theme().foreground.opacity(0.06);
    h_flex()
        .id(id)
        .role(Role::Button)
        .w_full()
        .h(px(ROW))
        .px(px(20.))
        .gap(px(14.))
        .active(|this| this.bg(pressed))
        .child(h_flex().w(px(22.)).flex_none().justify_center().child(sign))
        .child(div().flex_1().min_w_0().truncate().text_size(pt(17.)).child(name))
        .on_click(move |_, window, cx| crate::show(&spot, false, window, cx))
}

fn quiet(words: String, cx: &App) -> Div {
    div().flex_none().text_size(pt(13.)).text_color(cx.theme().muted_foreground).child(words)
}

/// `name` with the emoji it was given before it.
fn called(emoji: &str, name: &str, untitled: &'static str) -> String {
    let name = if name.is_empty() { untitled } else { name };
    if emoji.is_empty() { name.to_string() } else { format!("{emoji}  {name}") }
}

impl Home {
    fn top(&self, cx: &App) -> impl IntoElement + use<> {
        let team = team::team(cx).read(cx);
        let theme = cx.theme();
        let (name, about, colour) = match &team.account {
            Some(account) => {
                let (_, words, colour) = crate::account::said(&team.going, theme);
                let calm = matches!(team.going, Going::Quiet | Going::Syncing);
                (account.profile.name().to_string(), if calm { account.workspace.name.clone() } else { words.to_string() }, if calm { theme.muted_foreground } else { colour })
            }
            None => ("Tally".to_string(), "On this device only".to_string(), theme.muted_foreground),
        };
        let first: String = name.chars().next().unwrap_or('T').to_uppercase().collect();
        let signed = team.account.is_some();
        h_flex()
            .justify_between()
            .pt(px(8.))
            .pb(px(8.))
            .pl(px(20.))
            .pr(px(16.))
            .child(
                h_flex()
                    .id("whose")
                    .role(Role::Button)
                    .flex_1()
                    .min_w_0()
                    .min_h(px(46.))
                    .gap(px(10.))
                    .child(h_flex().size(px(34.)).flex_none().justify_center().rounded_full().bg(theme.primary.opacity(0.16)).text_color(theme.primary).text_size(pt(15.)).font_weight(FontWeight::BOLD).child(first))
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(div().truncate().text_size(pt(17.)).line_height(pt(21.)).font_weight(FontWeight::SEMIBOLD).child(name))
                            .child(div().truncate().text_size(pt(13.)).line_height(pt(17.)).text_color(colour).child(about)),
                    )
                    .on_click(move |_, window, cx| dotts_shell::settings_window::open_at(Some(if signed { "workspaces" } else { "account" }), window, cx)),
            )
            .child(round("phone-settings", "Settings", "settings", cx).on_click(|_, window, cx| dotts_shell::compact::open_settings(window, cx)))
    }

    fn project(&self, project: &Project, (done, all): (usize, usize), cx: &App) -> impl IntoElement + use<> {
        let colour = looks::colour(&project.color, cx);
        let id = SharedString::from(project.id.clone());
        let ring = ProgressCircle::new(SharedString::from(format!("home-ring-{id}"))).size(px(18.)).color(colour).value(if all > 0 { done as f32 * 100. / all as f32 } else { 0. });
        line(id, ring, called(&project.emoji, &project.name, "New Project"), Spot::Project(project.id.clone()), cx).when(all > 0, |this| this.child(quiet(format!("{done}/{all}"), cx)))
    }
}

impl Render for Home {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = settings::now();
        let library = library(cx);
        let state = library.state();
        let [first, second, third, fourth, fifth] = kept::with(Tally::middle);
        let built_in = [SmartList::Inbox, first, second, third, fourth, fifth, SmartList::Logbook, SmartList::Trash].map(|list| {
            let (sign, colour) = looks::list(list);
            let n = if matches!(list, SmartList::Inbox | SmartList::Today | SmartList::Overdue) { lists::of(list, state, &now).len() } else { 0 };
            line(list.key(), Icon::new(FileIcon(sign)).size(px(22.)).text_color(colour), div().font_weight(FontWeight::MEDIUM).child(list.title()), Spot::List(list), cx).when(n > 0, |this| match list {
                SmartList::Overdue => this.child(div().flex_none().px(px(8.)).py(px(1.)).rounded_full().bg(colour).text_color(gpui_kit::white()).text_size(pt(13.)).font_weight(FontWeight::SEMIBOLD).child(n.to_string())),
                _ => this.child(quiet(n.to_string(), cx)),
            })
        });
        let progress = progress(state);
        let inside = |area: Option<&str>| {
            let projects: Vec<_> = projects_in(library, area).iter().filter_map(|id| library.project(id)).map(|p| self.project(p, progress.get(p.id.as_str()).copied().unwrap_or_default(), cx)).collect();
            projects
        };
        let folded = kept::with(|s: &Tally| s.folded_areas.clone());
        let areas = state.areas.iter().map(|area| {
            let shut = folded.contains(&area.id);
            let (id, spot) = (area.id.clone(), Spot::Area(area.id.clone()));
            v_flex()
                .pt(px(8.))
                .child(
                    h_flex()
                        .h(px(ROW))
                        .pl(px(20.))
                        .pr(px(8.))
                        .child(div().id(SharedString::from(format!("area-{id}"))).role(Role::Button).flex_1().min_w_0().h_full().flex().items_center().child(div().truncate().text_size(pt(17.)).font_weight(FontWeight::BOLD).child(called(&area.emoji, &area.name, "New Area"))).on_click(move |_, window, cx| crate::show(&spot, false, window, cx)))
                        .child(Button::new(SharedString::from(format!("fold-{id}"))).ghost().size(px(ROW)).accessibility_label(if shut { "Show its projects" } else { "Hide its projects" }).child(Icon::new(FileIcon(if shut { "chevron-right" } else { "chevron-down" })).size(px(18.)).text_color(cx.theme().muted_foreground)).on_click(move |_, _, cx| {
                            kept::update::<Tally>(cx, |s| if shut { s.folded_areas.retain(|known| *known != id) } else { s.folded_areas.push(id.clone()) });
                        })),
                )
                .when(!shut, |this| this.children(inside(Some(&area.id))))
        });
        let heading = |words: &'static str| div().px(px(20.)).pt(px(18.)).pb(px(4.)).text_size(pt(13.)).font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().muted_foreground).child(words);
        let views = state.views.iter().map(|view| line(SharedString::from(view.id.clone()), Icon::new(FileIcon(looks::view(&view.icon))).size(px(20.)).text_color(looks::colour(&view.color, cx)), view.name.clone(), Spot::View(view.id.clone()), cx));
        let trouble = book::book(cx).read(cx).trouble.clone();
        let loose = inside(None);
        let more = Button::new("home-more").ghost().h(px(ROW)).mx(px(8.)).justify_start().text_color(cx.theme().muted_foreground).icon(Icon::new(FileIcon("plus"))).label("New List").dropdown_menu(|menu, _, _| {
            menu.item(menus::item("New Project", "hash", |window, cx| new_project(None, window, cx))).item(menus::item("New Area", "box", new_area)).item(menus::item("New View", "bookmark", |window, cx| crate::builder::open(None, window, cx)))
        });
        let rows = v_flex()
            .w_full()
            .pb(px(FOOT))
            .children(trouble.map(|trouble| div().px(px(16.)).pb(px(8.)).child(Alert::error("trouble", trouble))))
            .children(built_in)
            .when(!loose.is_empty(), |this| this.child(div().h(px(10.))).children(loose))
            .children(areas)
            .when(!state.views.is_empty(), |this| this.child(heading("Views")).children(views))
            .child(h_flex().pt(px(8.)).child(more));
        v_flex()
            .size_full()
            .relative()
            .child(self.top(cx))
            .child(div().id("home").flex_1().min_h_0().w_full().overflow_y_scroll().track_scroll(&self.scroll).child(rows))
            .child(touch::foot((!book::locked(cx)).then(|| {
                touch::plus(cx)
                    .debug_selector(|| "home-add".into())
                    .occlude()
                    .on_click(cx.listener(|this, _, window, cx| this.adding.update(cx, |adding, cx| adding.open(crate::add::Goes::end(Spot::List(SmartList::Inbox)), window, cx))))
                    .into_any_element()
            }), {
                let finding = self.finding.clone();
                move |window, cx| finding.update(cx, |finding, cx| finding.open(window, cx))
            }, cx))
            .child(self.finding.clone())
            .child(self.adding.clone())
    }
}
