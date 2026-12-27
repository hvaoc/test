//! The Account page of Settings: signing in and up, a forgotten password,
//! and what there is to change about oneself.

use std::future::Future;

use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tally_core::sync::{self, Account, Trouble};

use crate::links;
use crate::team::{self, Going, Team};
use dotts_shell::icons::FileIcon;

/// What a page asked of the server, and how that went.
#[derive(Default)]
pub struct Asked {
    pub busy: bool,
    pub said: Option<Result<SharedString, SharedString>>,
}

impl Asked {
    /// What to say of the last thing asked, under where it was.
    pub fn line(&self) -> Option<AnyElement> {
        Some(match self.said.clone()? {
            Ok(done) => Alert::success("said", done).small().into_any_element(),
            Err(why) => Alert::error("said", why).small().into_any_element(),
        })
    }
}

pub trait Asks: Sized + 'static {
    fn asked(&mut self) -> &mut Asked;

    /// Do `work` in the background, one thing at a time; then `then`, here.
    fn ask<T: Send + 'static>(&mut self, work: impl Future<Output = Result<T, Trouble>> + Send + 'static, then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static, window: &mut Window, cx: &mut Context<Self>) {
        if self.asked().busy {
            return;
        }
        *self.asked() = Asked { busy: true, said: None };
        cx.notify();
        let work = cx.background_spawn(work);
        cx.spawn_in(window, async move |this, cx| {
            let answer = work.await;
            _ = this.update_in(cx, |this, window, cx| {
                this.asked().busy = false;
                match answer {
                    Ok(answer) => then(this, answer, window, cx),
                    Err(trouble) => this.asked().said = Some(Err(trouble.to_string().into())),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    In,
    Up,
    Forgot,
    Reset,
}

pub struct AccountView {
    team: Entity<Team>,
    step: Step,
    server: Entity<InputState>,
    name: Entity<InputState>,
    email: Entity<InputState>,
    password: Entity<InputState>,
    new_password: Entity<InputState>,
    link: Entity<InputState>,
    /// The to-dos here come along; asked for a new account until said.
    bring: Option<bool>,
    asked: Asked,
    _subscriptions: Vec<Subscription>,
}

impl Asks for AccountView {
    fn asked(&mut self) -> &mut Asked {
        &mut self.asked
    }
}

/// Where the older apps look for the server too, until told.
pub const SERVER: &str = "http://localhost:8090";

fn field(words: &'static str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).placeholder(words))
}

fn text(field: &Entity<InputState>, cx: &App) -> String {
    field.read(cx).value().trim().to_string()
}

/// A field under its name.
pub fn named(words: &'static str, field: impl IntoElement, cx: &App) -> Div {
    v_flex().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child(words)).child(field)
}

pub fn heading(words: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(words.into())
}

pub fn about(words: impl Into<SharedString>, cx: &App) -> Div {
    div().text_sm().text_color(cx.theme().muted_foreground).child(words.into())
}

impl AccountView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let team = team::team(cx);
        let account = team.read(cx).account.clone();
        let server = field("tally.example.com", window, cx);
        let address = account.as_ref().map_or(SERVER.to_string(), |account| account.url.clone());
        server.update(cx, |field, cx| field.set_value(address, window, cx));
        let secret = |words: &'static str, window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx).placeholder(words).masked(true));
        let (password, new_password) = (secret("Password", window, cx), secret("At least 6 characters", window, cx));
        let (name, email, link) = (field("ann", window, cx), field("you@example.com", window, cx), field("Paste the link from the email", window, cx));
        let mut subscriptions = vec![cx.observe(&team, |_, _, cx| cx.notify())];
        for (last, field) in [(false, &name), (false, &email), (false, &server), (true, &password), (true, &new_password)] {
            subscriptions.push(cx.subscribe_in(field, window, move |this: &mut Self, _, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::PressEnter { .. } if last && this.team.read(cx).account.is_none() => this.go_on(window, cx),
                    // For the button to know whether there is enough.
                    InputEvent::Change => cx.notify(),
                    _ => {}
                }
            }));
        }
        let mut this = AccountView { team, step: Step::In, server, name, email, password, new_password, link, bring: None, asked: Asked::default(), _subscriptions: subscriptions };
        this.fill(window, cx);
        let reset = links::opened("reset", cx);
        if !reset.is_empty() {
            this.step = Step::Reset;
            this.link.update(cx, |field, cx| field.set_value(reset, window, cx));
        }
        this
    }

    /// The fields as the account has them; no password stays in its field.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let profile = self.team.read(cx).account.as_ref().map(|account| account.profile.clone()).unwrap_or_default();
        for (field, words) in [(&self.name, profile.display_name), (&self.email, profile.email), (&self.password, String::new()), (&self.new_password, String::new()), (&self.link, String::new())] {
            field.update(cx, |field, cx| field.set_value(words, window, cx));
        }
    }

    fn step(&mut self, step: Step, cx: &mut Context<Self>) {
        (self.step, self.asked.said) = (step, None);
        cx.notify();
    }

    fn brings(&self) -> bool {
        self.bring.unwrap_or(self.step == Step::Up)
    }

    /// Whether everything the step asks for is there.
    fn enough(&self, cx: &App) -> bool {
        let has = |field: &Entity<InputState>| !field.read(cx).value().trim().is_empty();
        has(&self.server)
            && match self.step {
                Step::In => has(&self.name) && has(&self.password),
                Step::Up => has(&self.name) && has(&self.email) && has(&self.password),
                Step::Forgot => has(&self.name),
                Step::Reset => has(&self.link) && has(&self.new_password),
            }
    }

    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.enough(cx) {
            return;
        }
        let wire = self.team.read(cx).wire.clone();
        let (server, name, email, link) = (text(&self.server, cx), text(&self.name, cx), text(&self.email, cx), text(&self.link, cx));
        let (password, new_password) = (self.password.read(cx).value().to_string(), self.new_password.read(cx).value().to_string());
        match self.step {
            Step::In | Step::Up => {
                let email = (self.step == Step::Up).then_some(email);
                let work = async move { sync::sign_in(&wire, &server, &name, &password, email.as_deref()).await };
                self.ask(work, Self::signed_in, window, cx);
            }
            Step::Forgot => self.ask(
                async move { sync::forgot(&wire, &server, &name).await },
                |this, (), _, _| {
                    this.step = Step::Reset;
                    this.asked.said = Some(Ok("If there is such an account, a link is on its way to its email.".into()));
                },
                window,
                cx,
            ),
            Step::Reset => self.ask(
                async move { sync::reset(&wire, &server, &link, &new_password).await },
                |this, (), window, cx| {
                    links::done(cx);
                    this.fill(window, cx);
                    this.step = Step::In;
                    this.asked.said = Some(Ok("Your password is changed. Sign in with the new one.".into()));
                },
                window,
                cx,
            ),
        }
    }

    fn signed_in(&mut self, account: Account, window: &mut Window, cx: &mut Context<Self>) {
        let bring = self.brings();
        match self.team.update(cx, |team, cx| team.go(account, bring, cx)) {
            Ok(()) => {
                self.step = Step::In;
                self.fill(window, cx);
                if !links::opened("invite", cx).is_empty() {
                    // What they signed in for.
                    window.defer(cx, |window, cx| dotts_shell::settings_window::open_at(Some("workspaces"), window, cx));
                }
            }
            Err(error) => self.asked.said = Some(Err(format!("The workspace would not open here. {error}").into())),
        }
    }

    fn sign_in(&mut self, cx: &mut Context<Self>) -> Div {
        let (title, words, act) = match self.step {
            Step::In => ("Sign in", "Your to-dos on all your devices, and shared with others.", "Sign In"),
            Step::Up => ("Create an account", "Tally works without one. With it, your to-dos are on all your devices.", "Create Account"),
            Step::Forgot => ("Forgot your password?", "A link to choose a new one goes to your email.", "Send the Link"),
            Step::Reset => ("Choose a new password", "Paste the link from the email here.", "Change Password"),
        };
        let (step, busy, ready) = (self.step, self.asked.busy, self.enough(cx));
        let to = |id: &'static str, words: &'static str, step: Step, cx: &mut Context<Self>| Button::new(id).link().label(words).on_click(cx.listener(move |this, _, _, cx| this.step(step, cx)));
        v_flex()
            .gap_4()
            .max_w(px(380.))
            .child(v_flex().gap_1().child(heading(title)).child(about(words, cx)))
            .when(step == Step::Reset, |this| this.child(named("Link", Input::new(&self.link), cx)).child(named("New password", Input::new(&self.new_password).mask_toggle(), cx)))
            .when(step != Step::Reset, |this| this.child(named(if step == Step::Up { "Username" } else { "Username or email" }, Input::new(&self.name), cx)))
            .when(step == Step::Up, |this| this.child(named("Email", Input::new(&self.email), cx)))
            .when(matches!(step, Step::In | Step::Up), |this| this.child(named("Password", Input::new(&self.password).mask_toggle(), cx)))
            .child(named("Server", Input::new(&self.server), cx))
            .when(matches!(step, Step::In | Step::Up), |this| {
                this.child(Checkbox::new("bring").label("Add the to-dos on this device to the account").checked(self.brings()).on_click(cx.listener(|this, on: &bool, _, cx| {
                    this.bring = Some(*on);
                    cx.notify();
                })))
            })
            .children(self.asked.line())
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .child(Button::new("go-on").primary().label(act).loading(busy).disabled(!ready || busy).on_click(cx.listener(|this, _, window, cx| this.go_on(window, cx))))
                    .when(step == Step::In, |this| this.child(to("sign-up", "Create an account", Step::Up, cx)).child(to("forgot", "Forgot your password?", Step::Forgot, cx)))
                    .when(step != Step::In, |this| this.child(to("sign-in", "Sign in instead", Step::In, cx))),
            )
    }

    fn signed(&mut self, account: Account, cx: &mut Context<Self>) -> Div {
        let (wire, going) = (self.team.read(cx).wire.clone(), self.team.read(cx).going.clone());
        let theme = cx.theme().clone();
        let (state, words, colour) = said(&going, &theme);
        let expired = going == Going::Stopped(Trouble::SignedOut);
        let who = h_flex()
            .gap_3()
            .child(crate::workspaces::face(account.profile.name(), &account.presence(None, None).color, cx))
            .child(v_flex().flex_1().min_w_0().child(heading(account.profile.name().to_string())).child(about(format!("{} on {}", account.profile.username, account.url.split("://").last().unwrap_or_default()), cx).truncate()))
            .child(Button::new("sign-out").outline().small().icon(Icon::new(FileIcon("log-out"))).label("Sign Out").on_click(cx.listener(|this, _, window, cx| {
                let unsent = !crate::book::library(cx).all_sent().unwrap_or(true);
                let words = if unsent { "Some changes have not reached the server yet. They stay on this device and are sent when you sign in here again." } else { "Your to-dos stay in your account, and on this device for when you sign in again." };
                let team = this.team.clone();
                crate::menus::confirm("Sign out?", words, "Sign Out", move |_, cx| team.update(cx, |team, cx| team.sign_out(cx)), window, cx);
            })));
        let sync = h_flex()
            .gap_2()
            .child(Icon::new(FileIcon(state)).small().text_color(colour))
            .child(div().flex_1().text_sm().child(words))
            .child(Button::new("sync").outline().small().label("Sync Now").disabled(going == Going::Syncing || expired).on_click(cx.listener(|this, _, _, cx| this.team.update(cx, |team, cx| team.sync(cx)))));
        let busy = self.asked.busy;
        let (for_profile, for_mail, for_link, for_password) = (account.clone(), account.clone(), account.clone(), account.clone());
        let (w1, w2, w3, w4) = (wire.clone(), wire.clone(), wire.clone(), wire);
        let profile = v_flex()
            .gap_3()
            .child(heading("Profile"))
            .child(named("Name others see", Input::new(&self.name), cx))
            .child(named("Email", Input::new(&self.email), cx))
            .child(h_flex().child(Button::new("save-profile").outline().small().label("Save").disabled(busy).on_click(cx.listener(move |this, _, window, cx| {
                let (account, wire, name, email) = (for_profile.clone(), w1.clone(), text(&this.name, cx), text(&this.email, cx));
                this.ask(
                    async move { account.set_profile(&wire, &name, &email).await },
                    |this, profile, _, cx| {
                        this.team.update(cx, |team, cx| team.set_profile(profile, cx));
                        this.asked.said = Some(Ok("Saved.".into()));
                    },
                    window,
                    cx,
                );
            }))));
        let confirm = (!account.profile.verified && !account.profile.email.is_empty()).then(|| {
            v_flex()
                .gap_3()
                .child(heading("Confirm your email"))
                .child(about(format!("A link was sent to {}. Open it, or paste it here.", account.profile.email), cx))
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&self.link)))
                        .child(Button::new("confirm").outline().label("Confirm").disabled(busy).on_click(cx.listener(move |this, _, window, cx| {
                            let (account, wire, link) = (for_link.clone(), w2.clone(), text(&this.link, cx));
                            let work = async move {
                                // Without a link: it was opened elsewhere.
                                if !link.is_empty() {
                                    account.verify(&wire, &link).await?;
                                }
                                account.profile(&wire).await
                            };
                            this.ask(
                                work,
                                |this, profile, window, cx| {
                                    this.asked.said = Some(if profile.verified { Ok("Your email is confirmed.".into()) } else { Err("It isn’t confirmed yet. Open the link from the email first.".into()) });
                                    this.team.update(cx, |team, cx| team.set_profile(profile, cx));
                                    this.fill(window, cx);
                                },
                                window,
                                cx,
                            );
                        })))
                        .child(Button::new("send-again").ghost().label("Send Again").disabled(busy).on_click(cx.listener(move |this, _, window, cx| {
                            let (account, wire) = (for_mail.clone(), w3.clone());
                            this.ask(async move { account.send_verification(&wire).await }, |this, (), _, _| this.asked.said = Some(Ok("Sent. Look in your email.".into())), window, cx);
                        }))),
                )
        });
        let password = v_flex()
            .gap_3()
            .child(heading("Password"))
            .child(named("Current password", Input::new(&self.password).mask_toggle(), cx))
            .child(named("New password", Input::new(&self.new_password).mask_toggle(), cx))
            .child(h_flex().child(Button::new("change-password").outline().small().label("Change Password").disabled(busy).on_click(cx.listener(move |this, _, window, cx| {
                let (account, wire, old, new) = (for_password.clone(), w4.clone(), this.password.read(cx).value().to_string(), this.new_password.read(cx).value().to_string());
                this.ask(
                    async move { account.set_password(&wire, &old, &new).await },
                    |this, (), window, cx| {
                        this.fill(window, cx);
                        this.asked.said = Some(Ok("Your password is changed.".into()));
                    },
                    window,
                    cx,
                );
            }))));
        let rule = || div().h(px(1.)).bg(theme.border);
        v_flex()
            .gap_5()
            .child(who)
            .child(sync)
            .children(self.asked.line())
            .when(expired, |this| this.child(rule()).child(self.sign_in(cx)))
            .when(!expired, |this| this.children(confirm.map(|confirm| confirm.pt_4().border_t_1().border_color(theme.border))).child(rule()).child(profile.max_w(px(380.))).child(rule()).child(password.max_w(px(380.))))
    }
}

/// How the syncing goes: an icon, words and a colour.
pub fn said(going: &Going, theme: &gpui_kit::component::Theme) -> (&'static str, SharedString, Hsla) {
    match going {
        Going::Quiet => ("circle-check", "Everything is in step.".into(), theme.success),
        Going::Syncing => ("refresh-cw", "Syncing…".into(), theme.muted_foreground),
        Going::Stopped(Trouble::Offline(_)) => ("cloud", "The server can’t be reached. Changes are kept here and sent later.".into(), theme.warning),
        Going::Stopped(trouble) => ("circle-alert", trouble.to_string().into(), theme.danger),
    }
}

impl Render for AccountView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let account = self.team.read(cx).account.clone();
        match account {
            Some(account) => self.signed(account, cx),
            None => self.sign_in(cx),
        }
        .py_2()
    }
}

#[cfg(test)]
impl AccountView {
    pub fn fill_in(&mut self, server: &str, name: &str, email: Option<&str>, password: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.step = if email.is_some() { Step::Up } else { Step::In };
        for (field, words) in [(&self.server, server), (&self.name, name), (&self.email, email.unwrap_or_default()), (&self.password, password)] {
            field.update(cx, |field, cx| field.set_value(words.to_string(), window, cx));
        }
        self.go_on(window, cx);
    }

    pub fn refused(&self) -> Option<SharedString> {
        self.asked.said.clone()?.err()
    }
}
