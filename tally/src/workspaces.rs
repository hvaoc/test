//! The Workspaces page of Settings: which one is shown, who is in it, and
//! asking others in. And the row at the foot of the lists that says where
//! one is.

use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tally_core::sync::{Account, Invite, Member, Role, Workspace, hue};

use crate::account::{Asked, Asks, about, heading, said};
use crate::menus;
use crate::team::{self, Going, Team};
use dotts_shell::icons::FileIcon;

/// Someone, by the first letters of their name in their colour.
pub fn face(name: &str, css: &str, cx: &App) -> Avatar {
    Avatar::new().name(name.to_string()).color(team::readable(team::colour(css, cx), cx)).small()
}

pub struct WorkspacesView {
    team: Entity<Team>,
    there: Vec<Workspace>,
    members: Vec<Member>,
    invites: Vec<Invite>,
    /// Just made, with its QR code.
    invite: Option<Invite>,
    new: Entity<InputState>,
    link: Entity<InputState>,
    email: Entity<InputState>,
    role: Role,
    asked: Asked,
    /// The workspace the lists are of.
    of: String,
    _subscription: Subscription,
}

impl Asks for WorkspacesView {
    fn asked(&mut self) -> &mut Asked {
        &mut self.asked
    }
}

struct Seen {
    there: Vec<Workspace>,
    members: Vec<Member>,
    invites: Vec<Invite>,
}

impl WorkspacesView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let team = team::team(cx);
        let field = |words: &'static str, window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx).placeholder(words));
        let subscription = cx.observe_in(&team, window, |this: &mut Self, team, window, cx| {
            let now = team.read(cx).account.as_ref().map(|account| account.workspace.id.clone()).unwrap_or_default();
            if now != this.of {
                this.look(window, cx);
            }
            cx.notify();
        });
        let mut this = WorkspacesView {
            team,
            there: Vec::new(),
            members: Vec::new(),
            invites: Vec::new(),
            invite: None,
            new: field("New workspace", window, cx),
            link: field("Invitation link or code", window, cx),
            email: field("Email (optional)", window, cx),
            role: Role::Editor,
            asked: Asked::default(),
            of: String::new(),
            _subscription: subscription,
        };
        let invited = crate::links::opened("invite", cx);
        this.link.update(cx, |field, cx| field.set_value(invited, window, cx));
        this.look(window, cx);
        this
    }

    fn account(&self, cx: &App) -> Option<Account> {
        self.team.read(cx).account.clone()
    }

    /// Ask who and what there is.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.of = self.account(cx).map(|account| account.workspace.id).unwrap_or_default();
        (self.members, self.invites, self.invite) = Default::default();
        self.act(|_, _| async { Ok(()) }, |_, (), _, _| {}, window, cx);
    }

    /// Do `work` as the account, then look again at what there is.
    fn act<T: Send + 'static, F: Future<Output = Result<T, tally_core::sync::Trouble>> + Send + 'static>(&mut self, work: impl FnOnce(Account, crate::team::Http) -> F + Send + 'static, then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account(cx) else { return };
        let wire = self.team.read(cx).wire.clone();
        let of = account.workspace.id.clone();
        let both = async move {
            let done = work(account.clone(), wire.clone()).await?;
            let there = account.workspaces(&wire).await?;
            // It may just have been left or deleted.
            let here = there.iter().any(|w| w.id == account.workspace.id);
            let members = if here { account.members(&wire).await? } else { Vec::new() };
            let invites = if here && account.workspace.role.writes() { account.invites(&wire).await? } else { Vec::new() };
            Ok((done, Seen { there, members, invites }))
        };
        self.ask(
            both,
            move |this, (done, seen), window, cx| {
                this.team.update(cx, |team, _| team.there = seen.there.clone());
                if this.of == of {
                    (this.there, this.members, this.invites) = (seen.there, seen.members, seen.invites);
                } else {
                    this.look(window, cx);
                }
                then(this, done, window, cx);
            },
            window,
            cx,
        );
    }

    /// Out of the workspace, by leaving or deleting it: into another.
    fn move_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.there.iter().find(|w| w.id != self.of).cloned() {
            Some(next) => team::switch(next, window, cx),
            None => self.team.update(cx, |team, cx| team.sign_out(cx)),
        }
    }

    fn invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (role, email) = (self.role, self.email.read(cx).value().to_string());
        self.act(
            move |account, wire| async move { account.invite(&wire, role, &email).await },
            |this, invite, window, cx| {
                this.asked.said = Some(Ok(if invite.emailed { format!("Sent to {}.", invite.email).into() } else { "Here is the link. Anyone who has it can join.".into() }));
                this.invite = Some(invite);
                this.email.update(cx, |field, cx| field.set_value("", window, cx));
            },
            window,
            cx,
        );
    }

    fn all(&self, account: &Account, cx: &mut Context<Self>) -> Div {
        let busy = self.asked.busy;
        // Before the server has answered, the one shown.
        let there = if self.there.is_empty() { vec![account.workspace.clone()] } else { self.there.clone() };
        v_flex()
            .gap_2()
            .child(heading("Your workspaces"))
            .children(there.into_iter().enumerate().map(|(n, workspace)| {
                let here = workspace.id == account.workspace.id;
                let (name, role) = (workspace.name.clone(), workspace.role);
                h_flex()
                    .gap_2()
                    .min_h(px(32.))
                    .child(div().flex_1().min_w_0().truncate().when(here, |this| this.font_weight(FontWeight::SEMIBOLD)).child(name))
                    .child(Tag::secondary().small().child(role.label()))
                    .child(if here { Tag::primary().small().child("Shown").into_any_element() } else { Button::new(("switch", n)).outline().small().label("Switch").on_click(move |_, window, cx| team::switch(workspace.clone(), window, cx)).into_any_element() })
            }))
            .child(
                h_flex().gap_2().child(div().flex_1().child(Input::new(&self.new))).child(Button::new("create").outline().label("Create").disabled(busy).on_click(cx.listener(|this, _, window, cx| {
                    let name = this.new.read(cx).value().trim().to_string();
                    if !name.is_empty() {
                        this.act(move |account, wire| async move { account.create_workspace(&wire, &name).await }, Self::arrive, window, cx);
                    }
                }))),
            )
            .child(
                h_flex().gap_2().child(div().flex_1().child(Input::new(&self.link))).child(Button::new("join").outline().label("Join").disabled(busy).on_click(cx.listener(|this, _, window, cx| {
                    let link = this.link.read(cx).value().trim().to_string();
                    if !link.is_empty() {
                        this.act(move |account, wire| async move { account.join(&wire, &link).await }, Self::arrive, window, cx);
                    }
                }))),
            )
    }

    fn arrive(&mut self, workspace: Workspace, window: &mut Window, cx: &mut Context<Self>) {
        crate::links::done(cx);
        for field in [&self.new, &self.link] {
            field.update(cx, |field, cx| field.set_value("", window, cx));
        }
        team::switch(workspace, window, cx);
    }

    fn this_one(&self, account: &Account, cx: &mut Context<Self>) -> Div {
        let (busy, owner) = (self.asked.busy, account.workspace.role == Role::Owner);
        let name = account.workspace.name.clone();
        let this = cx.entity();
        let (renames, deletes, leaves) = (this.clone(), this.clone(), this);
        let (old, gone, left) = (name.clone(), name.clone(), name.clone());
        h_flex()
            .gap_2()
            .child(heading(name).flex_1().min_w_0().truncate())
            .when(owner, |row| {
                row.child(Button::new("rename").outline().small().label("Rename").disabled(busy).on_click(move |_, window, cx| {
                    let this = renames.clone();
                    menus::ask_name(
                        "Rename Workspace",
                        &old,
                        move |name, window, cx| {
                            this.update(cx, |this, cx| {
                                let new = name.clone();
                                this.act(move |account, wire| async move { account.rename_workspace(&wire, &name).await }, move |this, (), _, cx| this.team.update(cx, |team, cx| team.rename(new, cx)), window, cx);
                            });
                        },
                        window,
                        cx,
                    );
                }))
                .child(Button::new("delete").outline().small().danger().label("Delete").disabled(busy).on_click(move |_, window, cx| {
                    let this = deletes.clone();
                    menus::confirm(format!("Delete “{gone}”?"), "Everyone in it loses it, with every to-do in it. This can’t be undone.", "Delete Workspace", move |window, cx| this.update(cx, |this, cx| this.act(|account, wire| async move { account.delete_workspace(&wire).await }, |this, (), window, cx| this.move_on(window, cx), window, cx)), window, cx);
                }))
            })
            .child(Button::new("leave").outline().small().label("Leave").disabled(busy).on_click(move |_, window, cx| {
                let this = leaves.clone();
                menus::confirm(format!("Leave “{left}”?"), "You can only come back if someone in it invites you.", "Leave Workspace", move |window, cx| this.update(cx, |this, cx| this.act(|account, wire| async move { account.leave_workspace(&wire).await }, |this, (), window, cx| this.move_on(window, cx), window, cx)), window, cx);
            }))
    }

    fn people(&self, account: &Account, cx: &mut Context<Self>) -> Div {
        let owner = account.workspace.role == Role::Owner;
        v_flex().gap_2().child(heading("People")).children(self.members.iter().enumerate().map(|(n, member)| {
            let me = member.user_id == account.profile.user_id;
            let (this, id, role) = (cx.entity().downgrade(), member.user_id.clone(), member.role);
            let (gone, gone_name) = (member.user_id.clone(), member.name().to_string());
            let name = if me { format!("{} (you)", member.name()) } else { member.name().to_string() };
            h_flex()
                .gap_2()
                .min_h(px(36.))
                .child(face(member.name(), &format!("hsl({} 65% 45%)", hue(&member.user_id)), cx))
                .child(v_flex().flex_1().min_w_0().child(div().truncate().child(name)).when(!member.email.is_empty(), |this| this.child(about(member.email.clone(), cx).text_xs().truncate())))
                .map(|row| {
                    if !owner {
                        return row.child(Tag::secondary().small().child(role.label()));
                    }
                    row.child(Button::new(("role", n)).outline().small().label(role.label()).dropdown_caret(true).disabled(self.asked.busy).dropdown_menu(move |menu, _, _| {
                        Role::ALL.into_iter().fold(menu, |menu, to| {
                            let (this, id) = (this.clone(), id.clone());
                            menu.item(PopupMenuItem::new(to.label()).checked(to == role).on_click(move |_, window, cx| {
                                let id = id.clone();
                                _ = this.update(cx, |this, cx| this.act(move |account, wire| async move { account.set_role(&wire, &id, to).await }, |_, (), _, _| {}, window, cx));
                            }))
                        })
                    }))
                })
                .when(owner && !me, |row| {
                    row.child(Button::new(("remove", n)).ghost().small().icon(Icon::new(FileIcon("x"))).tooltip("Remove").on_click(cx.listener(move |_, _, window, cx| {
                        let (this, id) = (cx.entity(), gone.clone());
                        menus::confirm(format!("Remove {gone_name}?"), "They no longer see this workspace. You can invite them again.", "Remove", move |window, cx| {
                            let id = id.clone();
                            this.update(cx, |this, cx| this.act(move |account, wire| async move { account.remove(&wire, &id).await }, |_, (), _, _| {}, window, cx));
                        }, window, cx);
                    })))
                })
        }))
    }

    fn inviting(&self, account: &Account, cx: &mut Context<Self>) -> Div {
        let this = cx.entity().downgrade();
        let (role, most) = (self.role, account.workspace.role);
        let has_email = !self.email.read(cx).value().trim().is_empty();
        let theme = cx.theme().clone();
        v_flex()
            .gap_2()
            .child(heading("Invite someone"))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.email)))
                    .child(Button::new("invite-role").outline().label(role.label()).dropdown_caret(true).dropdown_menu(move |menu, _, _| {
                        // Nobody gives more than they have.
                        Role::ALL.into_iter().filter(|role| *role != Role::Owner || most == Role::Owner).fold(menu, |menu, to| {
                            let this = this.clone();
                            menu.item(PopupMenuItem::new(to.label()).checked(to == role).on_click(move |_, _, cx| {
                                _ = this.update(cx, |this, cx| {
                                    this.role = to;
                                    cx.notify();
                                })
                            }))
                        })
                    }))
                    .child(Button::new("invite").primary().label(if has_email { "Send" } else { "Create Link" }).loading(self.asked.busy).disabled(self.asked.busy).on_click(cx.listener(|this, _, window, cx| this.invite(window, cx)))),
            )
            .when_some(self.invite.clone(), |this, invite| {
                this.child(
                    h_flex()
                        .gap_4()
                        .p_3()
                        .rounded(theme.radius)
                        .border_1()
                        .border_color(theme.border)
                        .children(qr(&invite.url))
                        .child(v_flex().flex_1().min_w_0().gap_2().child(about(format!("Whoever opens this joins {} as {}.", invite.workspace, article(invite.role)), cx)).child(h_flex().gap_1().child(div().flex_1().min_w_0().truncate().text_sm().child(invite.url.clone())).child(Clipboard::new("copy-new").value(invite.url.clone()).tooltip("Copy the link")))),
                )
            })
            .children(self.invites.iter().enumerate().map(|(n, invite)| {
                let code = invite.code.clone();
                h_flex()
                    .gap_2()
                    .min_h(px(32.))
                    .child(Icon::new(FileIcon(if invite.email.is_empty() { "link" } else { "mail" })).small().text_color(theme.muted_foreground))
                    .child(div().flex_1().min_w_0().truncate().text_sm().child(if invite.email.is_empty() { "Anyone with the link".to_string() } else { invite.email.clone() }))
                    .child(Tag::secondary().small().child(invite.role.label()))
                    .child(Clipboard::new(("copy", n)).value(invite.url.clone()).tooltip("Copy the link"))
                    .child(Button::new(("revoke", n)).ghost().small().label("Revoke").disabled(self.asked.busy).on_click(cx.listener(move |this, _, window, cx| {
                        let code = code.clone();
                        if this.invite.as_ref().is_some_and(|invite| invite.code == code) {
                            this.invite = None;
                        }
                        this.act(move |account, wire| async move { account.revoke(&wire, &code).await }, |_, (), _, _| {}, window, cx);
                    })))
            }))
    }
}

fn article(role: Role) -> &'static str {
    match role {
        Role::Owner => "an owner",
        Role::Editor => "an editor",
        Role::Viewer => "a viewer",
    }
}

/// The link as a QR code: always dark on white, as cameras want it.
fn qr(url: &str) -> Option<impl IntoElement + use<>> {
    let code = qrcode::QrCode::new(url).ok()?;
    let (side, dark) = (code.width(), code.to_colors());
    let squares = canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            // Whole pixels each, or hairlines show between them.
            let scale = window.scale_factor();
            let size = (f32::from(bounds.size.width) * scale / side as f32).floor() / scale;
            for (n, _) in dark.iter().enumerate().filter(|(_, colour)| **colour == qrcode::Color::Dark) {
                let at = point(px((n % side) as f32 * size), px((n / side) as f32 * size));
                window.paint_quad(fill(Bounds::new(bounds.origin + at, gpui_kit::size(px(size), px(size))), gpui_kit::black()));
            }
        },
    );
    Some(div().flex_none().p_2().rounded_md().bg(gpui_kit::white()).child(squares.size(px(132.))))
}

impl Render for WorkspacesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(account) = self.account(cx) else {
            return v_flex().py_2().gap_3().child(about("Sign in to share to-dos with others.", cx)).child(h_flex().child(Button::new("to-account").primary().label("Sign In").on_click(|_, window, cx| dotts_shell::settings_window::open_at(Some("account"), window, cx))));
        };
        let rule = || div().h(px(1.)).bg(cx.theme().border);
        let (first, second, third) = (rule(), rule(), rule());
        let writes = account.workspace.role.writes();
        v_flex()
            .py_2()
            .gap_5()
            .children(self.asked.line())
            .child(self.all(&account, cx))
            .child(first)
            .child(self.this_one(&account, cx))
            .child(self.people(&account, cx))
            .when(writes, |this| this.child(second).child(self.inviting(&account, cx)))
            .when(!writes, |this| this.child(third).child(about("You can look at this workspace but not change it.", cx)))
    }
}

/// The foot of the lists: whose to-dos these are, and what else there is.
pub fn foot(cx: &App) -> impl IntoElement + use<> {
    let team = team::team(cx).read(cx);
    let theme = cx.theme();
    let button = Button::new("account").ghost().small().text_color(theme.sidebar_foreground);
    let Some(account) = team.account.clone() else {
        return h_flex().w_full().child(button.icon(Icon::new(FileIcon("log-in"))).label("Sign In").tooltip("Your to-dos on all your devices").on_click(|_, window, cx| dotts_shell::settings_window::open_at(Some("account"), window, cx)));
    };
    let (icon, words, colour) = said(&team.going, theme);
    // Not at every short sync: it would only flicker.
    let quiet = matches!(team.going, Going::Quiet | Going::Syncing);
    h_flex()
        .w_full()
        .gap_1()
        .child(h_flex().flex_1().min_w_0().child(button.icon(Icon::new(FileIcon("users"))).label(account.workspace.name.clone()).dropdown_caret(true).dropdown_menu(move |menu, _, cx| {
            let team = team::team(cx);
            let account = account.clone();
            let there = team.read(cx).there.clone();
            let menu = there.into_iter().fold(menu.label(account.profile.name().to_string()), |menu, workspace| {
                let here = workspace.id == account.workspace.id;
                menu.item(PopupMenuItem::new(workspace.name.clone()).checked(here).on_click(move |_, window, cx| if !here { team::switch(workspace.clone(), window, cx) }))
            });
            menu.separator()
                .item(menus::item("Workspaces and People…", "users", |window, cx| dotts_shell::settings_window::open_at(Some("workspaces"), window, cx)))
                .item(menus::item("Account…", "user", |window, cx| dotts_shell::settings_window::open_at(Some("account"), window, cx)))
                .item(menus::item("Sync Now", "refresh-cw", move |_, cx| team.update(cx, |team, cx| team.sync(cx))))
        })))
        .when(!quiet, |this| this.child(Button::new("trouble-syncing").ghost().small().icon(Icon::new(FileIcon(icon)).text_color(colour)).tooltip(words).on_click(|_, window, cx| dotts_shell::settings_window::open_at(Some("account"), window, cx))))
}
