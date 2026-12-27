//! The to-do in hand on a phone: a card where its row was, with what is set
//! as small buttons and the rest a row of signs away.

use super::*;
use crate::sheets::{self, Choice, Of, chip};
use crate::touch::{ROW, pt};

#[derive(Clone, Copy, PartialEq)]
pub enum Adding {
    Check,
    Part,
}

/// One line of the checklist, or a part.
fn line(id: impl Into<ElementId>, cx: &App) -> Stateful<Div> {
    h_flex().id(id).gap(px(12.)).min_h(px(40.)).text_size(pt(16.)).border_t_1().border_color(cx.theme().border)
}

impl Details {
    fn ask_for(&mut self, what: Adding, window: &mut Window, cx: &mut Context<Self>) {
        self.adding = Some(what);
        let field = if what == Adding::Check { &self.check } else { &self.part };
        field.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    /// When, where and how much it matters, each as it is set.
    fn chips(&self, task: &Task, cx: &App) -> Vec<AnyElement> {
        let (now, of) = (settings::now(), Of::one(&task.id));
        let library = library(cx);
        let mut chips = Vec::new();
        let mut push = |id: &'static str, icon: &'static str, words: String, colour: Option<Hsla>, open: fn(Of, &mut Window, &mut App)| {
            let of = of.clone();
            chips.push(chip(id, icon, words, colour, cx).on_click(move |_, window, cx| open(of.clone(), window, cx)).into_any_element());
        };
        if let Some(when) = task.when.as_deref() {
            let sign = menus::whens(&now).into_iter().find(|(_, _, known)| known.as_deref() == Some(when)).map_or("calendar-days", |(_, sign, _)| sign);
            let time = task.start_minutes.map(|at| format!(", {}", dates::clock(at))).unwrap_or_default();
            let length = task.duration_minutes.map(|long| format!(" for {}", dates::length(long))).unwrap_or_default();
            push("card-when", sign, format!("{}{time}{length}", menus::when_name(Some(when), &now)), None, |of, window, cx| sheets::day(of, false, window, cx));
        }
        if let Some(day) = task.deadline.as_deref() {
            let late = task.is_open() && (now.is_past(day) || now.is_today(day));
            push("card-deadline", "hourglass", format!("Due {}", dates::relative(day, &now)), late.then(looks::late), |of, window, cx| sheets::day(of, true, window, cx));
        }
        if let Some(project) = task.project_id.as_deref().and_then(|id| library.project(id)) {
            push("card-list", "hash", project.name.clone(), Some(looks::colour(&project.color, cx)), sheets::list);
        } else if let Some(area) = task.area_id.as_deref().and_then(|id| library.area(id)) {
            push("card-list", "box", area.name.clone(), Some(looks::colour(&area.color, cx)), sheets::list);
        }
        if let Some(priority) = task.priority {
            push("card-priority", "flag", priority.label().into(), Some(looks::priority(priority)), sheets::priority);
        }
        if !task.tags.is_empty() {
            push("card-tags", "tag", task.tags.join(", "), None, sheets::tags);
        }
        if !task.location.is_empty() {
            push("card-place", "map-pin", task.location.clone(), None, sheets::place);
        }
        chips
    }

    pub(super) fn card(&mut self, task: &Task, cx: &mut Context<Self>) -> AnyElement {
        let (theme, locked) = (cx.theme().clone(), book::locked(cx));
        let (id, muted) = (task.id.clone(), theme.muted_foreground);
        let parts: Vec<Task> = lists::parts(library(cx).state(), &id).into_iter().cloned().collect();
        let tint = task.priority.map(looks::priority).or_else(|| task.project_id.as_deref().and_then(|id| library(cx).project(id)).map(|p| looks::colour(&p.color, cx)));
        let blue = theme.primary;
        let toggle = id.clone();
        let words = h_flex()
            .items_start()
            .child(
                h_flex().id("card-done").w(px(48.)).h(px(ROW)).flex_none().justify_center().child(Checkbox::new("card-box").large().checked(!task.is_open()).when_some(tint, Checkbox::color).on_click(move |_, _, cx| _ = change(cx, |l| l.toggle_task(&toggle)))),
            )
            .child(div().flex_1().min_w_0().pt(px(4.)).child(Input::new(&self.title).appearance(false).disabled(locked).px_0().text_size(pt(19.)).font_weight(FontWeight::SEMIBOLD)))
            .when_some(task.priority, |this, priority| this.child(div().pt(px(14.)).px(px(8.)).child(Icon::new(FileIcon("flag")).size(px(16.)).text_color(looks::priority(priority)))));
        let checks = (!task.checklist.is_empty() || self.adding == Some(Adding::Check)).then(|| {
            v_flex()
                .children(task.checklist.iter().enumerate().map(|(n, check)| {
                    let (of, item, gone_of, gone, done) = (id.clone(), check.id.clone(), id.clone(), check.id.clone(), check.done);
                    line(("card-check", n), cx)
                        .child(
                            h_flex()
                                .id(("card-tick", n))
                                .role(Role::CheckBox)
                                .flex_1()
                                .min_w_0()
                                .min_h(px(40.))
                                .gap(px(12.))
                                .child(div().size(px(16.)).flex_none().rounded_full().border_1().border_color(blue).when(done, |this| this.bg(blue)))
                                .child(div().flex_1().min_w_0().when(done, |this| this.line_through().text_color(muted)).child(check.title.clone()))
                                .on_click(move |_, _, cx| _ = change(cx, |l| l.toggle_check(&of, &item))),
                        )
                        .when(!locked, |this| {
                            this.child(Button::new(("card-uncheck", n)).ghost().size(px(40.)).p_0().accessibility_label("Remove").child(Icon::new(FileIcon("x")).size(px(14.)).text_color(muted.opacity(0.7))).on_click(move |_, _, cx| _ = change(cx, |l| l.delete_check(&gone_of, &gone))))
                        })
                }))
                .when(!locked, |this| this.child(line("card-new-check", cx).child(div().size(px(16.)).flex_none().rounded_full().border_1().border_color(muted.opacity(0.5))).child(Input::new(&self.check).appearance(false).px_0().text_size(pt(16.)))))
        });
        let done = parts.iter().filter(|t| !t.is_open()).count();
        let inside = (!parts.is_empty() || self.adding == Some(Adding::Part)).then(|| {
            v_flex()
                .child(div().pb(px(2.)).text_size(pt(13.)).font_weight(FontWeight::SEMIBOLD).text_color(muted).child(if parts.is_empty() { "Sub-to-dos".to_string() } else { format!("Sub-to-dos {done}/{}", parts.len()) }))
                .children(parts.into_iter().enumerate().map(|(n, part)| {
                    let done = !part.is_open();
                    let of = part.id.clone();
                    line(("card-part", n), cx)
                        .border_t_0()
                        .child(Checkbox::new(("card-part-box", n)).large().checked(done))
                        .child(div().flex_1().min_w_0().when(done, |this| this.line_through().text_color(muted)).child(part.title.clone()))
                        .on_click(move |_, _, cx| _ = change(cx, |l| l.toggle_task(&of)))
                }))
                .when(!locked, |this| this.child(line("card-new-part", cx).border_t_0().child(div().size(px(18.)).flex_none().rounded(px(6.)).border_1().border_color(muted.opacity(0.5))).child(Input::new(&self.part).appearance(false).px_0().text_size(pt(16.)))))
        });
        let tool = |sign: &'static str, label: &'static str, icon: &'static str| crate::add::tool(sign, label, icon, &theme);
        let opens = |button: Button, open: fn(Of, &mut Window, &mut App)| {
            let of = Of::one(&id);
            button.on_click(move |_, window, cx| open(of.clone(), window, cx))
        };
        let more = task.clone();
        let tools = h_flex()
            .justify_between()
            .pt(px(8.))
            .pl(px(38.))
            .pr(px(2.))
            .child(
                h_flex()
                    .child(opens(tool("card-tool-when", "When", "calendar-days"), |of, window, cx| sheets::day(of, false, window, cx)))
                    .child(opens(tool("card-tool-tags", "Tags", "tag"), sheets::tags))
                    .child(tool("card-tool-check", "Add a checklist", "list-checks").on_click(cx.listener(|this, _, window, cx| this.ask_for(Adding::Check, window, cx))))
                    .child(tool("card-tool-part", "Add a sub-to-do", "list-tree").on_click(cx.listener(|this, _, window, cx| this.ask_for(Adding::Part, window, cx))))
                    .child(opens(tool("card-tool-deadline", "Deadline", "hourglass"), |of, window, cx| sheets::day(of, true, window, cx)))
                    .child(opens(tool("card-tool-place", "Place", "map-pin"), sheets::place)),
            )
            .child(tool("card-tool-more", "More: priority, move, delete", "ellipsis").on_click(move |_, window, cx| sheets::more(vec![more.id.clone()], window, cx)));
        let chips = self.chips(task, cx);
        v_flex()
            .id("card")
            .occlude()
            .py(px(6.))
            .pr(px(8.))
            .rounded(px(16.))
            .bg(if theme.is_dark() { theme.background.blend(gpui_kit::white().opacity(0.05)) } else { theme.background })
            .border_1()
            .border_color(theme.border)
            .shadow_lg()
            .text_color(theme.foreground)
            .child(words)
            .child(
                v_flex()
                    .pl(px(48.))
                    .pr(px(10.))
                    .gap(px(14.))
                    .children(self.others(cx))
                    .child(div().relative().mx(px(-12.)).child(Textarea::new(&self.note).appearance(false).disabled(locked).text_size(pt(16.))).child(self.carets(cx)))
                    .children(checks)
                    .children(inside)
                    .when(!chips.is_empty(), |this| this.child(h_flex().flex_wrap().gap(px(8.)).children(chips))),
            )
            .when(!locked, |this| this.child(tools))
            .into_any_element()
    }
}

/// Used by [`sheets::more`]: what else is done to to-dos.
pub fn choices(ids: Vec<String>, cx: &App) -> Vec<Choice> {
    let tasks: Vec<Task> = ids.iter().filter_map(|id| library(cx).task(id).cloned()).collect();
    let (canceled, trashed) = (tasks.iter().all(|t| t.status == Status::Canceled), tasks.iter().all(|t| t.is_trashed()));
    let status = |status: Status| {
        let ids = ids.clone();
        move |_: &mut Window, cx: &mut App| {
            for id in &ids {
                change(cx, |l| l.set_status(id, status));
            }
        }
    };
    let (priority, list) = (Of::Tasks(ids.clone()), Of::Tasks(ids.clone()));
    if trashed {
        return vec![Choice::new("Put Back", "undo-2", status(Status::Open))];
    }
    vec![
        Choice::new("Priority", "flag", move |window, cx| sheets::priority(priority.clone(), window, cx)),
        Choice::new("Move to", "folder", move |window, cx| sheets::list(list.clone(), window, cx)),
        Choice::new(if canceled { "Not Canceled" } else { "Cancel To-Do" }, "circle-slash", status(if canceled { Status::Open } else { Status::Canceled })),
        Choice::new("Move to Trash", "trash", status(Status::Trashed)).colour(cx.theme().danger),
    ]
}
