//! Who is signed in and in which workspace, and what goes between this
//! device and the server on its own: every change soon after it is made,
//! and everyone else's as they happen. Signed out, Tally is all here.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use dotts_shell::settings as kept;
use futures_channel::mpsc::{UnboundedSender, unbounded};
use futures_util::StreamExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use serde_json::Value;
use tally_core::lists::SmartList;
use tally_core::Library;
#[cfg(not(target_family = "wasm"))]
pub use tally_core::net::{Http, listen};
#[cfg(target_family = "wasm")]
pub use crate::web::{Http, listen};
use dotts_shell::fs;
use tally_core::sync::{self, Account, Heard, Presence, Trouble, Workspace};

use crate::book::{self, library};
use crate::settings::Tally;

/// After the last of a run of changes, before they are sent.
const PAUSE: Duration = Duration::from_millis(400);
/// After a sync that failed, before another.
const AGAIN: Duration = Duration::from_secs(30);
/// How long a row says who added it.
const FRESH: Duration = Duration::from_secs(4);

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Going {
    #[default]
    Quiet,
    Syncing,
    Stopped(Trouble),
}

#[derive(Default)]
pub struct Team {
    pub account: Option<Account>,
    pub going: Going,
    pub wire: Http,
    /// The workspaces there are, as last heard.
    pub there: Vec<Workspace>,
    /// Where the others are, by the line each is on.
    peers: HashMap<String, Presence>,
    /// Who just added which to-do.
    added: HashMap<String, (String, String)>,
    /// The to-dos whose notes are on screen.
    open: Vec<String>,
    lines: HashMap<String, (UnboundedSender<Value>, [Task<()>; 2])>,
    syncing: Option<Task<()>>,
    /// Something changed while a sync was on.
    again: bool,
    waiting: Option<Task<()>>,
    renewing: Option<Task<()>>,
    /// Whether the settings here have met the account's: until then theirs
    /// win.
    settings_met: bool,
    _subscriptions: Vec<Subscription>,
}

struct Handle(Entity<Team>);
impl Global for Handle {}

pub fn team(cx: &App) -> Entity<Team> {
    cx.global::<Handle>().0.clone()
}

pub fn account(cx: &App) -> Option<&Account> {
    cx.try_global::<Handle>()?.0.read(cx).account.as_ref()
}

fn folder() -> Option<PathBuf> {
    dotts_shell::app::config_dir().filter(|_| dotts_shell::app::info().persist)
}

fn account_file() -> Option<PathBuf> {
    Some(folder()?.join("account.json"))
}

/// The account this device was left signed in to.
pub fn known() -> Option<Account> {
    let text = fs::read(account_file()?).ok()?;
    serde_json::from_slice(&text).inspect_err(|e| log::error!("tally: the account can't be read: {e}")).ok()
}

/// The file has the account's tokens in it: for this user of the computer
/// only.
fn keep(account: Option<&Account>) {
    let Some(file) = account_file() else { return };
    let done = match account {
        None if fs::exists(&file) => fs::remove_file(&file),
        None => Ok(()),
        Some(account) => (|| {
            let new = file.with_extension("new");
            _ = fs::remove_file(&new);
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            std::io::Write::write_all(&mut options.open(&new)?, &serde_json::to_vec(account)?)?;
            fs::rename(&new, &file)
        })(),
    };
    if let Err(error) = done {
        log::error!("tally: the account was not kept: {error}");
    }
}

/// This account's workspace as it is kept here.
pub fn open(account: &Account) -> anyhow::Result<Library> {
    let Some(folder) = folder() else { return Ok(Library::in_memory()?) };
    Ok(book::open_at(&folder.join("workspaces").join(account.file_name()))?.0)
}

pub fn start(account: Option<Account>, cx: &mut App) {
    let team = cx.new(|cx| Team {
        _subscriptions: vec![
            cx.observe(&book::book(cx), |this: &mut Team, _, cx| this.changed(cx)),
            cx.observe_global::<kept::SettingsGlobal>(|this: &mut Team, cx| this.send_settings(cx)),
        ],
        ..Team::default()
    });
    cx.set_global(Handle(team.clone()));
    if let Some(account) = account {
        team.update(cx, |team, cx| {
            team.settle(account, cx);
            // The role may have changed while Tally was closed.
            team.renew(cx);
        });
    }
}

impl Team {
    /// In `account`'s workspace, whose to-dos are already the ones shown.
    fn settle(&mut self, account: Account, cx: &mut Context<Self>) {
        self.leave();
        book::lock(!account.workspace.role.writes(), cx);
        keep(Some(&account));
        self.account = Some(account);
        self.settings_met = !library(cx).store.shared_settings().unwrap_or_default().is_empty();
        if self.settings_met {
            take_settings(cx);
        }
        self.listen("shared", cx);
        for task in self.open.clone() {
            self.listen(&tally_core::notes::scope(&task), cx);
        }
        self.sync(cx);
        cx.notify();
    }

    /// Nothing more to or from the server.
    fn leave(&mut self) {
        (self.syncing, self.waiting, self.renewing, self.again) = (None, None, None, false);
        self.lines.clear();
        self.peers.clear();
        self.added.clear();
        self.going = Going::Quiet;
    }

    /// Someone just signed in, or went to another of their workspaces. With
    /// `bring`, the to-dos shown now come along.
    pub fn go(&mut self, account: Account, bring: bool, cx: &mut Context<Self>) -> anyhow::Result<()> {
        // Same person, same place: only their tokens are new.
        let same = self.account.as_ref().is_some_and(|now| now.profile.user_id == account.profile.user_id && now.workspace.id == account.workspace.id);
        if !same {
            let mut there = open(&account)?;
            if bring {
                there.bring(library(cx))?;
            }
            self.leave();
            book::replace(there, cx);
        }
        self.settle(account, cx);
        Ok(())
    }

    /// Back to the to-dos that are only here. The workspace's stay on this
    /// device too, for when it is signed in to again.
    pub fn sign_out(&mut self, cx: &mut Context<Self>) {
        self.leave();
        self.there.clear();
        self.account = None;
        keep(None);
        book::lock(false, cx);
        book::home(cx);
        cx.notify();
    }

    pub fn set_profile(&mut self, profile: sync::Profile, cx: &mut Context<Self>) {
        if let Some(account) = &mut self.account {
            account.profile = profile;
            keep(Some(account));
            cx.notify();
        }
    }

    pub fn rename(&mut self, name: String, cx: &mut Context<Self>) {
        if let Some(account) = &mut self.account {
            account.workspace.name = name;
            keep(Some(account));
            cx.notify();
        }
    }

    // ---- sending and fetching

    fn changed(&mut self, cx: &mut Context<Self>) {
        if self.account.is_some() && !library(cx).all_sent().unwrap_or(true) {
            self.sync_after(PAUSE, cx);
        }
    }

    fn sync_after(&mut self, pause: Duration, cx: &mut Context<Self>) {
        self.waiting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            _ = this.update(cx, |this, cx| this.sync(cx));
        }));
    }

    pub fn sync(&mut self, cx: &mut Context<Self>) {
        let Some(account) = self.account.clone() else { return };
        if self.syncing.is_some() {
            self.again = true;
            return;
        }
        self.waiting = None;
        let out = match library(cx).outbox(&self.open) {
            Ok(out) => out,
            Err(error) => {
                log::error!("tally: what is to be sent can't be read: {error}");
                return;
            }
        };
        self.going = Going::Syncing;
        cx.notify();
        let wire = self.wire.clone();
        let exchange = cx.background_spawn(async move { sync::exchange(&wire, &account, out).await });
        // Dropped when the workspace changes: what comes is for this one.
        self.syncing = Some(cx.spawn(async move |this, cx| {
            let (inbox, done) = exchange.await;
            _ = this.update(cx, |this, cx| {
                this.syncing = None;
                let heard = done.is_ok();
                if let Some(news) = book::take_in(inbox, cx) {
                    if news.settings {
                        take_settings(cx);
                    }
                    if heard && !this.settings_met {
                        this.settings_met = true;
                        this.send_settings(cx);
                    }
                }
                this.going = match done {
                    Ok(()) => Going::Quiet,
                    Err(trouble) => Going::Stopped(trouble),
                };
                match &this.going {
                    // The token is for a role, or a membership, that is over.
                    Going::Stopped(Trouble::SignedOut | Trouble::Refused { status: 403, .. }) => this.renew(cx),
                    Going::Stopped(_) => this.sync_after(AGAIN, cx),
                    _ if std::mem::take(&mut this.again) => this.sync(cx),
                    _ => {}
                }
                cx.notify();
            });
        }));
    }

    /// A new token for the workspace, with what one may do in it now; or
    /// the next workspace, when one is no longer in this.
    fn renew(&mut self, cx: &mut Context<Self>) {
        let Some(account) = self.account.clone() else { return };
        let wire = self.wire.clone();
        let asked = cx.background_spawn(async move {
            let there = account.workspaces(&wire).await?;
            let next = there.iter().find(|w| w.id == account.workspace.id).or(there.first()).cloned();
            let Some(next) = next else { return Ok(None) };
            let list = there.clone();
            let mut account = account;
            account.enter(&wire, &next).await?;
            account.profile = account.profile(&wire).await?;
            Ok(Some((account, list)))
        });
        self.renewing = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            _ = this.update(cx, |this, cx| match answer {
                Ok(Some((account, there))) => {
                    this.there = there;
                    if this.account.as_ref() != Some(&account) && let Err(error) = this.go(account, false, cx) {
                        log::error!("tally: the workspace would not open: {error}");
                    }
                }
                Ok(None) => this.sign_out(cx),
                // The sync that is tried again finds out.
                Err(Trouble::Offline(why)) => {
                    this.going = Going::Stopped(Trouble::Offline(why));
                    this.sync_after(AGAIN, cx);
                    cx.notify();
                }
                Err(trouble) => {
                    this.going = Going::Stopped(trouble);
                    cx.notify();
                }
            });
        }));
    }

    // ---- the live lines

    fn listen(&mut self, scope: &str, cx: &mut Context<Self>) {
        let Some(account) = &self.account else { return };
        let (say, said) = unbounded();
        let (tell, mut told) = unbounded();
        let line = cx.background_spawn(listen(account.stream(scope), said, move |heard| _ = tell.unbounded_send(heard)));
        let hears = cx.spawn(async move |this, cx| {
            while let Some(heard) = told.next().await {
                if this.update(cx, |this, cx| this.heard(heard, cx)).is_err() {
                    break;
                }
            }
        });
        if scope == "shared" {
            _ = say.unbounded_send(sync::say_here(&account.presence(self.open.last().map(String::as_str), None)));
        }
        self.lines.insert(scope.into(), (say, [line, hears]));
    }

    fn heard(&mut self, heard: Heard, cx: &mut Context<Self>) {
        match heard {
            // What came while there was no line was missed.
            Heard::Open | Heard::Changed => self.sync(cx),
            Heard::Lost => self.peers.clear(),
            Heard::Here(from, presence) => _ = self.peers.insert(from, presence),
            Heard::Left(from) => _ = self.peers.remove(&from),
            Heard::Added { task, user, color } => {
                self.added.insert(task.clone(), (user, color));
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(FRESH).await;
                    _ = this.update(cx, |this, cx| {
                        this.added.remove(&task);
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }

    fn say(&self, word: Value) {
        if let Some((line, _)) = self.lines.get("shared") {
            _ = line.unbounded_send(word);
        }
    }

    /// A to-do was added here.
    pub fn say_added(&self, task: &str) {
        if let Some(account) = &self.account {
            self.say(sync::say_added(&account.presence(None, None), task));
        }
    }

    /// A to-do's details are on screen: its notes are kept in step.
    pub fn look_at(&mut self, task: &str, cx: &mut Context<Self>) {
        let first = !self.open.iter().any(|open| open == task);
        self.open.push(task.into());
        if first && self.account.is_some() {
            self.listen(&tally_core::notes::scope(task), cx);
        }
        self.i_am(Some(task), None);
    }

    pub fn look_away(&mut self, task: &str) {
        if let Some(at) = self.open.iter().rposition(|open| open == task) {
            self.open.remove(at);
        }
        if !self.open.iter().any(|open| open == task) {
            self.lines.remove(&tally_core::notes::scope(task));
        }
        self.i_am(self.open.last().map(String::as_str), None);
    }

    /// Where I am, and where in its notes I write.
    pub fn i_am(&self, task: Option<&str>, cursor: Option<usize>) {
        if let Some(account) = &self.account {
            self.say(sync::say_here(&account.presence(task, cursor)));
        }
    }

    /// The others who have `task` open, each once.
    pub fn at(&self, task: &str) -> Vec<Presence> {
        let me = self.account.as_ref().map(|account| account.profile.user_id.as_str());
        let mut there: Vec<Presence> = self.peers.values().filter(|p| p.task_id.as_deref() == Some(task) && Some(p.user_id.as_str()) != me).cloned().collect();
        there.sort_by(|a, b| (&a.user_id, b.cursor).cmp(&(&b.user_id, a.cursor)));
        there.dedup_by(|a, b| a.user_id == b.user_id);
        there
    }

    /// Who just added `task`, and their colour.
    pub fn added_by(&self, task: &str) -> Option<(&str, &str)> {
        self.added.get(task).map(|(user, colour)| (user.as_str(), colour.as_str()))
    }

    // ---- the settings that go along

    fn send_settings(&mut self, cx: &mut Context<Self>) {
        if self.account.is_none() || !self.settings_met {
            return;
        }
        let settings = kept::current::<Tally>();
        if let Err(error) = SHARED.iter().try_for_each(|(key, get, _)| library(cx).store.set_shared_setting(key, &get(&settings))) {
            log::error!("tally: the settings were not kept for the account: {error}");
        }
        self.changed(cx);
    }
}

/// One's name, what it is now, and how to take another; what makes no sense
/// is left.
type Shared = (&'static str, fn(&Tally) -> Value, fn(&mut Tally, &Value));

/// The settings that are a person's on all their devices, as the older apps
/// name them.
const SHARED: [Shared; 9] = [
    ("showCompleted", |s| s.show_completed.into(), |s, on| s.show_completed = on.as_bool().unwrap_or(s.show_completed)),
    ("keepCompletedInPlace", |s| s.keep_completed_in_place.into(), |s, on| s.keep_completed_in_place = on.as_bool().unwrap_or(s.keep_completed_in_place)),
    ("centeredContent", |s| s.centered_content.into(), |s, on| s.centered_content = on.as_bool().unwrap_or(s.centered_content)),
    ("partialExpandCount", |s| s.section_count.into(), |s, n| s.section_count = n.as_f64().map_or(s.section_count, |n| n.clamp(1., 100.) as u32)),
    ("dayStartHour", |s| s.first_hour.into(), |s, n| s.first_hour = n.as_f64().map_or(s.first_hour, |n| n.clamp(0., 12.) as u32)),
    ("showWeekends", |s| s.show_weekends.into(), |s, on| s.show_weekends = on.as_bool().unwrap_or(s.show_weekends)),
    ("dateFormat", |s| s.date_format.clone().into(), |s, name| s.date_format = name.as_str().unwrap_or(&s.date_format).into()),
    ("timezone", |s| s.time_zone.clone().into(), |s, name| s.time_zone = name.as_str().unwrap_or(&s.time_zone).into()),
    ("smartListOrder", |s| s.middle().map(SmartList::key).to_vec().into(), |s, ids| {
        if let Some(ids) = ids.as_array() {
            s.list_order = ids.iter().filter_map(|id| id.as_str().map(Into::into)).collect();
        }
    }),
];

fn take_settings(cx: &mut App) {
    let theirs = library(cx).store.shared_settings().unwrap_or_default();
    take(&theirs, cx);
}

/// Those of `theirs` this app has, as they are there.
pub fn take(theirs: &serde_json::Map<String, Value>, cx: &mut App) {
    let now = kept::current::<Tally>();
    let mut then = now.clone();
    for (key, _, set) in SHARED {
        if let Some(value) = theirs.get(key) {
            set(&mut then, value);
        }
    }
    if then != now {
        kept::update::<Tally>(cx, |settings| *settings = then);
    }
}

/// The colour someone's own app gave them: `hsl(<degrees> 65% 45%)`.
pub fn colour(css: &str, cx: &App) -> Hsla {
    let degrees = css.strip_prefix("hsl(").and_then(|rest| rest.split([' ', ',']).next()).and_then(|degrees| degrees.parse::<f32>().ok());
    degrees.map_or_else(|| crate::looks::colour(css, cx), |degrees| hsla((degrees / 360.).fract(), 0.65, 0.45, 1.))
}

/// That colour, to be read on the page: any hue, in the dark or the light.
pub fn readable(colour: Hsla, cx: &App) -> Hsla {
    Hsla { l: if cx.theme().is_dark() { 0.72 } else { 0.36 }, ..colour }
}

/// Into another of one's workspaces.
pub fn switch(workspace: Workspace, window: &mut Window, cx: &mut App) {
    let Some(mut account) = account(cx).cloned() else { return };
    let (team, wire) = (team(cx), team(cx).read(cx).wire.clone());
    let entering = cx.background_spawn(async move { account.enter(&wire, &workspace).await.map(|()| account) });
    window
        .spawn(cx, async move |cx| {
            let entered = entering.await;
            _ = cx.update(|window, cx| {
                let done = match entered {
                    Ok(account) => team.update(cx, |team, cx| team.go(account, false, cx)).map_err(|e| e.to_string()),
                    Err(trouble) => Err(trouble.to_string()),
                };
                if let Err(why) = done {
                    use gpui_kit::component::WindowExt as _;
                    window.push_notification(why, cx);
                }
            });
        })
        .detach();
}
