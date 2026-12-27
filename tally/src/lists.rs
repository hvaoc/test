//! The panel down the window's left: the built-in lists, the projects by
//! area, and the saved views.

use std::collections::HashMap;

use dotts_shell::icons::FileIcon;
use dotts_shell::registry::{PanelProvider, provide_panel};
use dotts_shell::{Panel, settings as kept};
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::sidebar::{Sidebar, SidebarCollapsible, SidebarGroup, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tally_core::lists::{self, SmartList};
use tally_core::model::{Project, Status};

use crate::book::{self, change, library};
use crate::settings::{self, Tally};
use crate::spot::Spot;
use crate::page::Held;
use crate::{drops, looks, menus};

pub mod home;

pub const LISTS: Panel = Panel("lists");

pub fn provide() {
    provide_panel(PanelProvider { panel: LISTS, width: 260., make: |window, cx| cx.new(|cx| Lists::new(window, cx)).into() });
}

struct Lists {
    _subscriptions: Vec<Subscription>,
}

impl Lists {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Lists { _subscriptions: heard(window, cx) }
    }
}

/// Draw again whenever what the lists show may be other than it was.
fn heard<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> Vec<Subscription> {
    vec![cx.observe(&book::book(cx), |_, _, cx| cx.notify()), cx.observe(&crate::team::team(cx), |_, _, cx| cx.notify()), cx.observe_global::<kept::SettingsGlobal>(|_, cx| cx.notify()), menus::say_failures(window, cx)]
}

/// A row that shows `spot`, in a tab of its own with ⌘ held.
fn row(spot: Spot, name: String, icon: Icon, front: Option<&Spot>) -> SidebarMenuItem {
    let active = front == Some(&spot);
    let (here, called) = (spot.clone(), SharedString::from(name.clone()));
    SidebarMenuItem::new(name).id(SharedString::from(spot.path().to_string_lossy().to_string())).icon(icon).active(active).on_click(move |event, window, cx| {
        let (spot, own_tab) = (spot.clone(), event.modifiers().secondary(cx));
        // Once the click is over: what is shown draws this panel again.
        window.defer(cx, move |window, cx| crate::show(&spot, own_tab, window, cx));
    })
    .row(move |row, window, cx| {
        let locked = book::locked(cx);
        let over = cx.theme().primary.opacity(0.22);
        let (on, for_task, for_row) = (here.clone(), here.clone(), here.clone());
        let carried = Carried { spot: here.clone(), name: called.clone() };
        row.when(crate::touch::is_touch(window, cx), |this| this.h(px(crate::touch::ROW))).debug_selector(|| here.path().to_string_lossy().into_owned())
            .when(!locked && takes(&here, &here), |this| this.on_drag(carried, |carried, _, _, cx| cx.new(|_| carried.clone())))
            .can_drop(move |held, _, _| match held.downcast_ref::<Carried>() {
                Some(held) => held.spot != on && takes(&on, &held.spot),
                None => held.is::<Held>() && !locked && drops::takes(&on),
            })
            .drag_over::<Carried>(move |style, _, _, _| style.bg(over))
            .drag_over::<Held>(move |style, _, _, _| style.bg(over))
            .on_drop(move |held: &Carried, _, cx| carry(&held.spot, &for_row, cx))
            .on_drop(move |held: &Held, _, cx| _ = change(cx, |l| drops::put(l, &held.id, &for_task, &settings::now())))
    })
}

/// A row of the lists being dragged to another place among its kind.
#[derive(Clone)]
struct Carried {
    spot: Spot,
    name: SharedString,
}

impl Render for Carried {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::page::in_hand(self.name.clone(), cx)
    }
}

/// Whether one row's `held` can be let go of on `on`.
fn takes(on: &Spot, held: &Spot) -> bool {
    let middle = |list: &SmartList| !matches!(list, SmartList::Inbox | SmartList::Logbook | SmartList::Trash);
    match (held, on) {
        (Spot::List(held), Spot::List(on)) => middle(held) && middle(on),
        (Spot::Project(_), Spot::Project(_) | Spot::Area(_)) | (Spot::View(_), Spot::View(_)) => true,
        _ => false,
    }
}

/// The projects of an area, or of none, in order.
fn projects_in(library: &tally_core::Library, area: Option<&str>) -> Vec<String> {
    let known = |id: &&str| library.area(id).is_some();
    let mut projects: Vec<&Project> = library.state().projects.iter().filter(|p| p.status == Status::Open && p.area_id.as_deref().filter(known) == area).collect();
    projects.sort_by(|a, b| a.order.unwrap_or(0.).total_cmp(&b.order.unwrap_or(0.)));
    projects.into_iter().map(|p| p.id.clone()).collect()
}

/// Let go of `held` on `on`.
fn carry(held: &Spot, on: &Spot, cx: &mut App) {
    match (held, on) {
        (Spot::List(held), Spot::List(on)) => kept::update::<Tally>(cx, |s| {
            let keys: Vec<String> = s.middle().iter().map(|list| list.key().into()).collect();
            s.list_order = drops::placed(&keys, held.key(), on.key());
        }),
        (Spot::Project(held), Spot::Project(_) | Spot::Area(_)) => {
            let (area, before) = match on {
                Spot::Area(area) => (Some(area.clone()), ""),
                Spot::Project(on) => (library(cx).project(on).and_then(|p| p.area_id.clone()).filter(|id| library(cx).area(id).is_some()), on.as_str()),
                _ => return,
            };
            file_project(held, area, before, cx);
        }
        (Spot::View(held), Spot::View(on)) => {
            let ids: Vec<String> = library(cx).state().views.iter().map(|v| v.id.clone()).collect();
            let order = drops::placed(&ids, held, on);
            change(cx, |l| l.reorder_views(&order.iter().map(String::as_str).collect::<Vec<_>>()));
        }
        _ => {}
    }
}

/// Put a project in `area`, in the place of the project `before` or last.
/// Its to-dos go along.
fn file_project(id: &str, area: Option<String>, before: &str, cx: &mut App) {
    let order = drops::placed(&projects_in(library(cx), area.as_deref()), id, before);
    change(cx, |l| {
        if l.project(id).is_some_and(|p| p.area_id != area) {
            l.edit_project(id, |p| p.area_id = area.clone())?;
            let inside: Vec<String> = l.state().tasks.iter().filter(|t| t.project_id.as_deref() == Some(id)).map(|t| t.id.clone()).collect();
            for task in inside {
                l.edit_task(&task, |t| t.area_id = area.clone())?;
            }
        }
        l.reorder_projects(&order.iter().map(String::as_str).collect::<Vec<_>>())
    });
}

/// How many of each project's to-dos are done, and of how many.
fn progress(state: &tally_core::model::State) -> HashMap<&str, (usize, usize)> {
    let mut progress: HashMap<&str, (usize, usize)> = HashMap::new();
    for task in state.tasks.iter().filter(|t| !t.is_trashed()) {
        if let Some(project) = task.project_id.as_deref() {
            let (done, all) = progress.entry(project).or_default();
            *done += usize::from(!task.is_open());
            *all += 1;
        }
    }
    progress
}

fn icon(name: &'static str, colour: Hsla) -> Icon {
    Icon::new(FileIcon(name)).text_color(colour)
}

fn count(n: usize) -> impl Fn(&mut Window, &mut App) -> Div + 'static {
    move |_, cx| div().text_xs().text_color(cx.theme().sidebar_foreground.opacity(0.55)).when(n > 0, |this| this.child(n.to_string()))
}

fn project(project: &Project, (done, all): (usize, usize), front: Option<&Spot>, cx: &App) -> SidebarMenuItem {
    let colour = looks::colour(&project.color, cx);
    let name = if project.name.is_empty() { "New Project" } else { &project.name };
    let name = if project.emoji.is_empty() { name.to_string() } else { format!("{} {name}", project.emoji) };
    let id = project.id.clone();
    let (ring, menu_id) = (SharedString::from(format!("ring-{id}")), id.clone());
    row(Spot::Project(id), name, icon("hash", colour), front)
        .suffix(move |_, cx| {
            h_flex().gap_1p5().when(all > 0, |this| {
                this.child(div().text_xs().text_color(cx.theme().sidebar_foreground.opacity(0.55)).child(format!("{done}/{all}")))
                    .child(ProgressCircle::new(ring.clone()).xsmall().color(colour).value(done as f32 * 100. / all as f32))
            })
        })
        .context_menu(move |mut menu, _, cx| {
            let (rename, delete) = (menu_id.clone(), menu_id.clone());
            let now = library(cx).project(&menu_id).and_then(|p| p.area_id.clone());
            let areas: Vec<(Option<String>, String)> = library(cx).state().areas.iter().map(|a| (Some(a.id.clone()), a.name.clone())).collect();
            if !areas.is_empty() {
                menu = menu.label("Area");
                for (area, name) in areas.into_iter().chain([(None, "No area".to_string())]) {
                    let (id, on) = (menu_id.clone(), now == area);
                    menu = menu.item(PopupMenuItem::new(name).checked(on).on_click(move |_, _, cx| {
                        if !on {
                            file_project(&id, area.clone(), "", cx);
                        }
                    }));
                }
                menu = menu.separator();
            }
            menu.item(menus::item("Rename", "pencil", move |window, cx| rename_project(&rename, window, cx))).item(menus::item("Delete Project", "trash", move |window, cx| delete_project(&delete, window, cx)))
        })
}

pub fn rename_project(id: &str, window: &mut Window, cx: &mut App) {
    let id = id.to_string();
    let name = library(cx).project(&id).map(|p| p.name.clone()).unwrap_or_default();
    menus::ask_name("Rename Project", &name, move |name, _, cx| _ = change(cx, |l| l.edit_project(&id, |p| p.name = name)), window, cx);
}

pub fn delete_project(id: &str, window: &mut Window, cx: &mut App) {
    let id = id.to_string();
    let name = library(cx).project(&id).map(|p| p.name.clone()).unwrap_or_default();
    menus::confirm(format!("Delete “{name}”?"), "Its sections go with it. Its to-dos stay, in the Inbox or their own lists. This can’t be undone.", "Delete Project", move |_, cx| _ = change(cx, |l| l.delete_project(&id)), window, cx);
}

pub fn delete_area(id: &str, window: &mut Window, cx: &mut App) {
    let id = id.to_string();
    let name = library(cx).area(&id).map(|a| a.name.clone()).unwrap_or_default();
    menus::confirm(format!("Delete “{name}”?"), "Its projects and to-dos stay, in no area. This can’t be undone.", "Delete Area", move |_, cx| _ = change(cx, |l| l.delete_area(&id)), window, cx);
}

pub fn new_project(area: Option<String>, window: &mut Window, cx: &mut App) {
    menus::ask_name(
        "New Project",
        "",
        move |name, window, cx| {
            let colour = looks::COLOURS[library(cx).state().projects.len() % looks::COLOURS.len()].1;
            if let Some(id) = change(cx, |l| l.add_project(&name, area.as_deref(), colour)) {
                crate::show(&Spot::Project(id), false, window, cx);
            }
        },
        window,
        cx,
    );
}

fn new_area(window: &mut Window, cx: &mut App) {
    menus::ask_name("New Area", "", |name, _, cx| _ = change(cx, |l| l.add_area(&name, looks::COLOURS[l.state().areas.len() % looks::COLOURS.len()].1)), window, cx);
}

impl Render for Lists {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (front, now) = (crate::front(cx), settings::now());
        let front = front.as_ref();
        let library = library(cx);
        let state = library.state();
        // Said for the lists that ask to be dealt with.
        let counts: HashMap<SmartList, usize> = [SmartList::Inbox, SmartList::Today, SmartList::Overdue].into_iter().map(|list| (list, lists::of(list, state, &now).len())).collect();
        let [first, second, third, fourth, fifth] = kept::with(Tally::middle);
        let order = [SmartList::Inbox, first, second, third, fourth, fifth, SmartList::Logbook, SmartList::Trash];
        let smart = SidebarMenu::new().children(order.map(|list| {
            let (name, colour) = looks::list(list);
            row(Spot::List(list), list.title().into(), icon(name, colour), front).suffix(count(counts.get(&list).copied().unwrap_or(0)))
        }));

        let progress = progress(state);
        let folded = kept::with(|s: &Tally| s.folded_areas.clone());
        let inside = |area: Option<&str>| {
            // An area that is gone holds nothing.
            projects_in(library, area).iter().filter_map(|id| library.project(id)).map(|p| project(p, progress.get(p.id.as_str()).copied().unwrap_or_default(), front, cx)).collect::<Vec<_>>()
        };
        let areas = state.areas.iter().map(|area| {
            let name = if area.emoji.is_empty() { area.name.clone() } else { format!("{} {}", area.emoji, area.name) };
            let id = area.id.clone();
            row(Spot::Area(area.id.clone()), name, icon("box", looks::colour(&area.color, cx)), front)
                .label_style(StyleRefinement::default().font_weight(FontWeight::SEMIBOLD))
                .default_open(!folded.contains(&area.id))
                .children(inside(Some(&area.id)))
                .context_menu(move |menu, _, _| {
                    let (add, rename, delete) = (id.clone(), id.clone(), id.clone());
                    let (sign, paint) = (id.clone(), id.clone());
                    menu.item(menus::item("New Project", "plus", move |window, cx| new_project(Some(add.clone()), window, cx)))
                        .item(menus::item("Rename", "pencil", move |window, cx| {
                            let id = rename.clone();
                            let name = book::library(cx).area(&id).map(|a| a.name.clone()).unwrap_or_default();
                            menus::ask_name("Rename Area", &name, move |name, _, cx| _ = change(cx, |l| l.edit_area(&id, |a| a.name = name)), window, cx);
                        }))
                        .item(menus::item("Emoji…", "smile", move |window, cx| {
                            let id = sign.clone();
                            let now = book::library(cx).area(&id).map(|a| a.emoji.clone()).unwrap_or_default();
                            menus::ask_words("Area Emoji", "One emoji, or nothing", &now, true, move |sign, _, cx| _ = change(cx, |l| l.edit_area(&id, |a| a.emoji = menus::one_sign(&sign))), window, cx);
                        }))
                        .item(menus::item("Colour…", "palette", move |window, cx| {
                            let id = paint.clone();
                            let now = book::library(cx).area(&id).map(|a| a.color.clone()).unwrap_or_default();
                            menus::ask_colour(&now, move |hex, cx| _ = change(cx, |l| l.edit_area(&id, |a| a.color = hex)), window, cx);
                        }))
                        .item(menus::item("Delete Area", "trash", move |window, cx| delete_area(&delete, window, cx)))
                })
        });
        let filed = SidebarMenu::new().children(inside(None)).children(areas);
        let views = SidebarMenu::new().children(state.views.iter().map(|view| {
            let id = view.id.clone();
            row(Spot::View(view.id.clone()), view.name.clone(), icon(looks::view(&view.icon), looks::colour(&view.color, cx)), front)
                .context_menu(move |menu, _, _| {
                    menus::view(menu, &id)
                })
        }));
        let add = |_: &mut Window, cx: &mut App| {
            Button::new("add-list").ghost().xsmall().text_color(cx.theme().sidebar_foreground).icon(Icon::new(FileIcon("plus"))).tooltip("New project, area or view").dropdown_menu(|menu, _, _| {
                menu.item(menus::item("New Project", "hash", |window, cx| new_project(None, window, cx))).item(menus::item("New Area", "box", new_area)).item(menus::item("New View", "bookmark", |window, cx| crate::builder::open(None, window, cx)))
            })
        };
        let trouble = book::book(cx).read(cx).trouble.clone();
        let sidebar = Sidebar::new("lists")
            .collapsible(SidebarCollapsible::None)
            .w_full()
            .border_0()
            .child(SidebarGroup::new("Lists").child(smart))
            .child(SidebarGroup::new("Projects").suffix(add).child(filed))
            .when(!state.views.is_empty(), |this| this.child(SidebarGroup::new("Views").child(views)))
            .footer(v_flex().w_full().gap_2().children(trouble.map(|trouble| Alert::error("trouble", trouble))).child(crate::workspaces::foot(cx)));
        div().size_full().child(sidebar)
    }
}
