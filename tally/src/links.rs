//! A link from an email, opened: to join a workspace, to confirm an address
//! or to choose a new password. A browser opens Tally with one.

use dotts_shell::settings_window::open_at;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use tally_core::sync::{Account, code};

use crate::team;

struct Opened(String);

impl Global for Opened {}

/// The link Tally was opened with if it is one of `kind`, for the field it
/// goes into.
pub fn opened(kind: &str, cx: &App) -> String {
    cx.try_global::<Opened>().filter(|opened| is(kind, &opened.0)).map(|opened| opened.0.clone()).unwrap_or_default()
}

/// It was used.
pub fn done(cx: &mut App) {
    if cx.has_global::<Opened>() {
        cx.remove_global::<Opened>();
    }
}

fn is(kind: &str, link: &str) -> bool {
    link.contains('?') && !code(kind, link).is_empty()
}

/// Whether there is something here to follow.
pub fn known(link: &str) -> bool {
    ["invite", "verify", "reset"].iter().any(|kind| is(kind, link))
}

/// Show where the link goes, filled in: nobody joins or changes anything
/// by opening one. Only an address is confirmed right away.
pub fn follow(link: String, window: &mut Window, cx: &mut App) {
    let signed_in = team::account(cx).cloned();
    if is("verify", &link) {
        return confirm(link, signed_in, window, cx);
    }
    let invited = is("invite", &link);
    if !invited && signed_in.is_some() {
        return window.push_notification(Notification::warning("Sign out first, then open the link again to choose a new password."), cx);
    }
    cx.set_global(Opened(link));
    if invited && signed_in.is_none() {
        window.push_notification(Notification::info("You are invited to a workspace. Sign in or create an account to join it."), cx);
    }
    open_at(Some(if invited && signed_in.is_some() { "workspaces" } else { "account" }), window, cx);
}

fn confirm(link: String, account: Option<Account>, window: &mut Window, cx: &mut App) {
    let signed_in = account.is_some();
    let account = account.unwrap_or_else(|| Account { url: crate::account::SERVER.into(), ..Account::default() });
    let wire = team::team(cx).read(cx).wire.clone();
    let work = async move {
        account.verify(&wire, &link).await?;
        if signed_in { account.profile(&wire).await.map(Some) } else { Ok(None) }
    };
    window
        .spawn(cx, async move |cx| {
            let done = cx.background_spawn(work).await;
            cx.update(|window, cx| match done {
                Ok(profile) => {
                    if let Some(profile) = profile {
                        team::team(cx).update(cx, |team, cx| team.set_profile(profile, cx));
                    }
                    window.push_notification(Notification::success("Your email is confirmed."), cx);
                }
                Err(trouble) => window.push_notification(Notification::error(format!("Your email was not confirmed. {trouble}")), cx),
            })
        })
        .detach();
}
