//! Talking to Tally's server: accounts, workspaces, and what changed here
//! and there. The server is the older apps' own (`cmd/ysync-server`).
//!
//! How a call travels is the app's ([`Wire`]), so nothing here waits on a
//! thread or knows a socket. A sync is three steps, for the middle one to
//! run anywhere: [`Library::outbox`] says what is to go, [`exchange`] sends
//! it and gets the rest, [`Library::take_in`] keeps what came.

use std::collections::HashSet;
use std::future::Future;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::record::Op;
use crate::{Library, Result, notes};

/// One call: a GET without a body, or a POST with one.
#[derive(Clone, Debug)]
pub struct Call {
    pub url: String,
    pub token: Option<String>,
    pub body: Option<Value>,
}

/// What came back, whatever the status; null when it was not JSON.
#[derive(Clone, Debug)]
pub struct Answer {
    pub status: u16,
    pub body: Value,
}

pub trait Wire {
    /// `Err` only when there was no answer, with why.
    fn send(&self, call: Call) -> impl Future<Output = std::result::Result<Answer, String>>;
}

/// Why the server did not do it.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// It could not be reached.
    Offline(String),
    /// It no longer knows this account's token.
    SignedOut,
    Refused { status: u16, why: String },
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Trouble::Offline(_) => write!(f, "The server can’t be reached."),
            Trouble::SignedOut => write!(f, "You’ve been signed out. Sign in again."),
            Trouble::Refused { why, status } if why.is_empty() => write!(f, "The server answered with error {status}."),
            Trouble::Refused { why, .. } => {
                let mut letters = why.chars();
                let first = letters.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                let end = if why.ends_with(['.', '!', '?']) { "" } else { "." };
                write!(f, "{first}{}{end}", letters.as_str())
            }
        }
    }
}

type Reply<T> = std::result::Result<T, Trouble>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Editor,
    /// Sees everything, changes nothing. Also what a role this app does
    /// not know is taken for.
    #[default]
    #[serde(other)]
    Viewer,
}

impl Role {
    pub const ALL: [Role; 3] = [Role::Owner, Role::Editor, Role::Viewer];

    pub fn key(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Editor => "editor",
            Role::Viewer => "viewer",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Role::Owner => "Owner",
            Role::Editor => "Editor",
            Role::Viewer => "Viewer",
        }
    }

    pub fn writes(self) -> bool {
        self != Role::Viewer
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Profile {
    pub user_id: String,
    pub username: String,
    pub email: String,
    pub display_name: String,
    pub verified: bool,
}

impl Profile {
    pub fn name(&self) -> &str {
        if self.display_name.is_empty() { &self.username } else { &self.display_name }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub role: Role,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Member {
    pub user_id: String,
    pub username: String,
    pub display_name: String,
    pub email: String,
    pub role: Role,
}

impl Member {
    pub fn name(&self) -> &str {
        if self.display_name.is_empty() { &self.username } else { &self.display_name }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Invite {
    pub code: String,
    /// The link to share, which the QR code says too.
    pub url: String,
    pub role: Role,
    pub email: String,
    pub workspace: String,
    pub inviter: String,
    pub emailed: bool,
}

/// Someone signed in, in one of their workspaces.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    /// The server's address, with no slash at its end.
    pub url: String,
    /// Says who they are, for their account and workspaces.
    pub session: String,
    /// Says who they are and in which workspace, for the to-dos.
    pub token: String,
    pub profile: Profile,
    pub workspace: Workspace,
}

// The tokens stay out of any log.
impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account").field("url", &self.url).field("profile", &self.profile).field("workspace", &self.workspace).finish_non_exhaustive()
    }
}

/// The address as typed, as calls are made to it: `https` unless said
/// otherwise, but plain `http` for this very machine.
pub fn address(typed: &str) -> String {
    let typed = typed.trim().trim_end_matches('/');
    if typed.is_empty() || typed.contains("://") {
        return typed.into();
    }
    let host = typed.split(['/', ':']).next().unwrap_or_default();
    let scheme = if matches!(host, "localhost" | "127.0.0.1") { "http" } else { "https" };
    format!("{scheme}://{typed}")
}

/// The code in a link of `kind` (`invite`, `verify`, `reset`), or the text
/// itself when it is no link.
pub fn code<'a>(kind: &str, text: &'a str) -> &'a str {
    let text = text.trim();
    let Some((_, query)) = text.split_once('?') else { return text };
    let query = query.split('#').next().unwrap_or_default();
    query.split('&').find_map(|pair| pair.strip_prefix(kind)?.strip_prefix('=')).unwrap_or_default()
}

/// What goes into an address after a `=`.
fn escaped(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

async fn call<W: Wire>(wire: &W, base: &str, path: &str, token: Option<&str>, body: Option<Value>) -> Reply<Value> {
    let known = token.is_some();
    let answer = wire.send(Call { url: format!("{base}{path}"), token: token.map(Into::into), body }).await.map_err(Trouble::Offline)?;
    match answer.status {
        200..300 if answer.body.is_null() => Err(Trouble::Refused { status: answer.status, why: "That isn’t a Tally server".into() }),
        200..300 => Ok(answer.body),
        401 if known => Err(Trouble::SignedOut),
        status => Err(Trouble::Refused { status, why: answer.body["error"].as_str().unwrap_or_default().into() }),
    }
}

fn read<T: DeserializeOwned>(value: &mut Value) -> Reply<T> {
    serde_json::from_value(value.take()).map_err(|e| Trouble::Refused { status: 200, why: format!("The server’s answer can’t be read: {e}") })
}

/// A list, for which Go says null when it is empty.
fn read_all<T: DeserializeOwned>(value: &mut Value) -> Reply<Vec<T>> {
    Ok(read::<Option<Vec<T>>>(value)?.unwrap_or_default())
}

// ---- before there is an account

/// Sign in; or, with an email, sign up. In the first workspace there is.
pub async fn sign_in<W: Wire>(wire: &W, url: &str, name: &str, password: &str, new_with_email: Option<&str>) -> Reply<Account> {
    let url = address(url);
    let path = if new_with_email.is_some() { "/v1/register" } else { "/v1/login" };
    let body = json!({ "username": name.trim(), "password": password, "email": new_with_email.unwrap_or_default().trim() });
    let mut answer = call(wire, &url, path, None, Some(body)).await.map_err(|trouble| match trouble {
        Trouble::Refused { status: 401, .. } => Trouble::Refused { status: 401, why: "Wrong username or password".into() },
        Trouble::Refused { status: 409, .. } => Trouble::Refused { status: 409, why: "That username is taken".into() },
        other => other,
    })?;
    let mut account = Account { url, session: read(&mut answer["token"])?, profile: read(&mut answer["profile"])?, ..Account::default() };
    let first = read_all::<Workspace>(&mut answer["tenants"])?.into_iter().next();
    let first = first.ok_or(Trouble::Refused { status: 200, why: "This account has no workspace".into() })?;
    account.enter(wire, &first).await?;
    Ok(account)
}

/// A link to set a new password, by email. The server says the same
/// whether it knows them or not.
pub async fn forgot<W: Wire>(wire: &W, url: &str, name: &str) -> Reply<()> {
    call(wire, &address(url), "/v1/request-reset", None, Some(json!({ "identifier": name.trim() }))).await.map(drop)
}

/// A new password, with the link that was emailed.
pub async fn reset<W: Wire>(wire: &W, url: &str, link: &str, password: &str) -> Reply<()> {
    call(wire, &address(url), "/v1/reset-password", None, Some(json!({ "code": code("reset", link), "password": password }))).await.map(drop)
}

impl Account {
    async fn call<W: Wire>(&self, wire: &W, path: &str, body: Option<Value>) -> Reply<Value> {
        call(wire, &self.url, path, Some(&self.session), body).await
    }

    /// Into `workspace`, with a token for it.
    pub async fn enter<W: Wire>(&mut self, wire: &W, workspace: &Workspace) -> Reply<()> {
        let mut answer = self.call(wire, "/v1/synctoken", Some(json!({ "tenantId": workspace.id }))).await?;
        self.token = read(&mut answer["token"])?;
        self.workspace = Workspace { role: read(&mut answer["role"])?, ..workspace.clone() };
        Ok(())
    }

    // ---- the account

    pub async fn profile<W: Wire>(&self, wire: &W) -> Reply<Profile> {
        read(&mut self.call(wire, "/v1/profile", None).await?["profile"])
    }

    pub async fn set_profile<W: Wire>(&self, wire: &W, name: &str, email: &str) -> Reply<Profile> {
        read(&mut self.call(wire, "/v1/profile", Some(json!({ "displayName": name.trim(), "email": email.trim() }))).await?["profile"])
    }

    pub async fn set_password<W: Wire>(&self, wire: &W, old: &str, new: &str) -> Reply<()> {
        // The server says 401 for a wrong old password too.
        let answer = self.call(wire, "/v1/password", Some(json!({ "old": old, "new": new }))).await;
        answer.map(drop).map_err(|trouble| if trouble == Trouble::SignedOut { Trouble::Refused { status: 401, why: "The current password is wrong".into() } } else { trouble })
    }

    /// The email that confirms their address, again.
    pub async fn send_verification<W: Wire>(&self, wire: &W) -> Reply<()> {
        self.call(wire, "/v1/resend-verification", Some(json!({}))).await.map(drop)
    }

    pub async fn verify<W: Wire>(&self, wire: &W, link: &str) -> Reply<()> {
        call(wire, &self.url, "/v1/verify", None, Some(json!({ "code": code("verify", link) }))).await.map(drop)
    }

    // ---- workspaces

    pub async fn workspaces<W: Wire>(&self, wire: &W) -> Reply<Vec<Workspace>> {
        read_all(&mut self.call(wire, "/v1/tenants", None).await?["tenants"])
    }

    pub async fn create_workspace<W: Wire>(&self, wire: &W, name: &str) -> Reply<Workspace> {
        read(&mut self.call(wire, "/v1/tenants", Some(json!({ "name": name.trim() }))).await?["tenant"])
    }

    pub async fn rename_workspace<W: Wire>(&self, wire: &W, name: &str) -> Reply<()> {
        self.call(wire, "/v1/workspaces/rename", Some(json!({ "tenantId": self.workspace.id, "name": name.trim() }))).await.map(drop)
    }

    pub async fn delete_workspace<W: Wire>(&self, wire: &W) -> Reply<()> {
        self.call(wire, "/v1/workspaces/delete", Some(json!({ "tenantId": self.workspace.id }))).await.map(drop)
    }

    pub async fn leave_workspace<W: Wire>(&self, wire: &W) -> Reply<()> {
        self.call(wire, "/v1/workspaces/leave", Some(json!({ "tenantId": self.workspace.id }))).await.map(drop)
    }

    /// Into the workspace an invitation's link is for, or the one everyone
    /// who enters this plain code shares.
    pub async fn join<W: Wire>(&self, wire: &W, link: &str) -> Reply<Workspace> {
        let (path, code) = if link.contains("invite=") { ("/v1/invites/accept", code("invite", link)) } else { ("/v1/join", link.trim()) };
        read(&mut self.call(wire, path, Some(json!({ "code": code }))).await?["tenant"])
    }

    pub async fn members<W: Wire>(&self, wire: &W) -> Reply<Vec<Member>> {
        read_all(&mut self.call(wire, &format!("/v1/workspaces/members?tenantId={}", escaped(&self.workspace.id)), None).await?["members"])
    }

    pub async fn set_role<W: Wire>(&self, wire: &W, user: &str, role: Role) -> Reply<()> {
        self.call(wire, "/v1/workspaces/members/role", Some(json!({ "tenantId": self.workspace.id, "userId": user, "role": role }))).await.map(drop)
    }

    pub async fn remove<W: Wire>(&self, wire: &W, user: &str) -> Reply<()> {
        self.call(wire, "/v1/workspaces/members/remove", Some(json!({ "tenantId": self.workspace.id, "userId": user }))).await.map(drop)
    }

    pub async fn invites<W: Wire>(&self, wire: &W) -> Reply<Vec<Invite>> {
        read_all(&mut self.call(wire, &format!("/v1/invites?tenantId={}", escaped(&self.workspace.id)), None).await?["invites"])
    }

    /// An invitation, emailed when there is an address for it.
    pub async fn invite<W: Wire>(&self, wire: &W, role: Role, email: &str) -> Reply<Invite> {
        read(&mut self.call(wire, "/v1/invites", Some(json!({ "tenantId": self.workspace.id, "role": role, "email": email.trim() }))).await?["invite"])
    }

    pub async fn revoke<W: Wire>(&self, wire: &W, code: &str) -> Reply<()> {
        self.call(wire, "/v1/invites/revoke", Some(json!({ "code": code }))).await.map(drop)
    }

    /// Where the server tells of changes to `scope`, as they happen.
    pub fn stream(&self, scope: &str) -> String {
        format!("ws{}/v1/stream?token={}&scope={}", self.url.strip_prefix("http").unwrap_or(&self.url), escaped(&self.token), escaped(scope))
    }

    /// The name of the file this workspace's to-dos are kept in here: made
    /// of what the server said, so nothing but plain letters gets in.
    pub fn file_name(&self) -> String {
        let plain = |id: &str| id.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).take(80).collect::<String>();
        format!("{}.{}.db", plain(&self.profile.user_id), plain(&self.workspace.id))
    }
}

// ---- who else is there

/// Where someone is, as they tell the others in their workspace.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Presence {
    pub user_id: String,
    pub user: String,
    /// `hsl(<degrees> 65% 45%)`, the same on all their devices.
    pub color: String,
    /// The to-do they have open.
    pub task_id: Option<String>,
    /// Where in its notes they write, in UTF-16.
    pub cursor: Option<usize>,
}

/// Something the server said on its own.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// The line is open, after a while without one too.
    Open,
    Lost,
    /// Something changed there.
    Changed,
    /// By the line they are on; the same person can have several.
    Here(String, Presence),
    Left(String),
    /// Someone just added this to-do.
    Added { task: String, user: String, color: String },
}

impl Heard {
    pub fn read(text: &str) -> Option<Heard> {
        let mut said: Value = serde_json::from_str(text).ok()?;
        let from = said["from"].to_string();
        let mut state = said["state"].take();
        Some(match said["type"].as_str()? {
            "changed" => Heard::Changed,
            "presence" => {
                let mut presence: Presence = serde_json::from_value(state).ok()?;
                presence.user = tidy(&presence.user);
                Heard::Here(from, presence)
            }
            "presence-leave" => Heard::Left(from),
            "activity" if state["kind"] == "added" => {
                let mut text = |key: &str| serde_json::from_value::<String>(state[key].take()).unwrap_or_default();
                Heard::Added { task: text("taskId"), user: tidy(&text("user")), color: text("color") }
            }
            _ => return None,
        })
    }
}

/// A name others gave themselves, for one short line.
fn tidy(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(40).collect()
}

/// Someone's colour, in degrees round the wheel.
pub fn hue(user: &str) -> u32 {
    user.encode_utf16().fold(0u32, |sum, unit| sum.wrapping_mul(31).wrapping_add(unit.into())) % 360
}

impl Account {
    /// Where I am, to tell the others.
    pub fn presence(&self, task: Option<&str>, cursor: Option<usize>) -> Presence {
        let id = &self.profile.user_id;
        Presence { user_id: id.clone(), user: self.profile.name().into(), color: format!("hsl({} 65% 45%)", hue(id)), task_id: task.map(Into::into), cursor }
    }
}

/// What is said to the server for the others to hear.
pub fn say_here(here: &Presence) -> Value {
    json!({ "type": "presence", "state": here })
}

pub fn say_added(me: &Presence, task: &str) -> Value {
    json!({ "type": "activity", "state": { "kind": "added", "taskId": task, "user": me.user, "color": me.color } })
}

// ---- a sync

/// What this device has to say.
#[derive(Clone, Debug, Default)]
pub struct Outbox {
    ops: Vec<(i64, Op)>,
    cursor: i64,
    docs: Vec<Doc>,
}

#[derive(Clone, Debug)]
struct Doc {
    scope: String,
    has: Vec<u8>,
    /// The whole of it and the number of its last change, if it is to go.
    unsent: Option<(Vec<u8>, i64)>,
}

/// What came of saying it. Right to keep even when the sync stopped halfway.
#[derive(Clone, Debug, Default)]
pub struct Inbox {
    /// All the server has, not only what is new.
    whole: bool,
    ops: Vec<Op>,
    cursor: Option<i64>,
    sent: Vec<i64>,
    dropped: Vec<i64>,
    docs: Vec<(String, Vec<u8>)>,
    docs_sent: Vec<(String, i64)>,
}

/// What [`Library::take_in`] changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct News {
    pub tasks: bool,
    pub notes: bool,
    pub settings: bool,
}

/// Operations in one call; a first sync can have tens of thousands.
const CHUNK: usize = 4000;

/// An update that says nothing.
const NOTHING: [u8; 2] = [0, 0];

struct Pulled {
    ops: Vec<Op>,
    cursor: i64,
    expired: bool,
}

async fn pull<W: Wire>(wire: &W, account: &Account, cursor: i64) -> Reply<Pulled> {
    let mut answer = call(wire, &account.url, "/v1/records/pull", Some(&account.token), Some(json!({ "cursor": cursor }))).await?;
    Ok(Pulled { ops: read_all(&mut answer["ops"])?, cursor: answer["cursor"].as_i64().unwrap_or(0), expired: answer["cursorExpired"] == true })
}

fn bytes(value: &Value) -> Reply<Vec<u8>> {
    BASE64.decode(value.as_str().unwrap_or_default()).map_err(|e| Trouble::Refused { status: 200, why: format!("The server’s answer can’t be read: {e}") })
}

/// Say what is in `out` and hear what is new. What was done before any
/// trouble comes back with it, to be kept.
pub async fn exchange<W: Wire>(wire: &W, account: &Account, out: Outbox) -> (Inbox, Reply<()>) {
    let mut inbox = Inbox::default();
    let done = talk(wire, account, out, &mut inbox).await;
    (inbox, done)
}

async fn talk<W: Wire>(wire: &W, account: &Account, out: Outbox, inbox: &mut Inbox) -> Reply<()> {
    let (writes, token) = (account.workspace.role.writes(), Some(account.token.as_str()));
    // Heard first: when the server has forgotten deletions since this
    // device last asked, changes to what was deleted must not be sent.
    let mut pulled = pull(wire, account, out.cursor).await?;
    let mut ops = out.ops;
    if pulled.expired {
        pulled = pull(wire, account, 0).await?;
        inbox.whole = true;
        let there: HashSet<(&str, &str)> = pulled.ops.iter().chain(ops.iter().map(|(_, op)| op)).filter(|op| op.op == "presence" && op.present).map(|op| (op.kind.as_str(), op.id.as_str())).collect();
        inbox.dropped = ops.iter().filter(|(_, op)| !there.contains(&(op.kind.as_str(), op.id.as_str()))).map(|(n, _)| *n).collect();
        ops.retain(|(n, _)| !inbox.dropped.contains(n));
    }
    (inbox.ops, inbox.cursor) = (pulled.ops, Some(pulled.cursor));
    if writes {
        for some in ops.chunks(CHUNK) {
            let body: Vec<&Op> = some.iter().map(|(_, op)| op).collect();
            call(wire, &account.url, "/v1/records/push", token, Some(json!({ "ops": body }))).await?;
            inbox.sent.extend(some.iter().map(|(n, _)| n));
        }
    }
    for doc in out.docs {
        let answer = call(wire, &account.url, "/v1/pull", token, Some(json!({ "scope": doc.scope, "sv": BASE64.encode(&doc.has) }))).await?;
        let new = bytes(&answer["update"])?;
        if !new.is_empty() && new != NOTHING {
            inbox.docs.push((doc.scope.clone(), new));
        }
        // A person's settings are their own, whatever they may do here.
        let Some((state, edit)) = doc.unsent.filter(|_| writes || doc.scope == notes::SETTINGS) else { continue };
        let update = notes::lacks(&state, &bytes(&answer["sv"])?).map_err(|e| Trouble::Refused { status: 200, why: e.to_string() })?;
        if update != NOTHING {
            call(wire, &account.url, "/v1/push", token, Some(json!({ "scope": doc.scope, "update": BASE64.encode(&update) }))).await?;
        }
        inbox.docs_sent.push((doc.scope, edit));
    }
    Ok(())
}

impl Library {
    /// What is to go to the server, and what is asked for: everything new,
    /// the settings, and the notes of the to-dos in `open`. Notes come when
    /// they are looked at, not all at once.
    pub fn outbox(&self, open: &[String]) -> Result<Outbox> {
        let unsent = self.store.unsent_docs()?;
        let mut scopes: Vec<String> = vec![notes::SETTINGS.into()];
        scopes.extend(open.iter().map(|task| notes::scope(task)).chain(unsent.iter().map(|(scope, _)| scope.clone())));
        let mut seen = HashSet::new();
        scopes.retain(|scope| seen.insert(scope.clone()));
        let docs = scopes.into_iter().map(|scope| {
            let edit = unsent.iter().find(|(known, _)| *known == scope).map(|(_, edit)| *edit);
            let whole = edit.map(|edit| Ok::<_, crate::Error>((self.store.doc_since(&scope, &[])?, edit))).transpose()?;
            Ok(Doc { has: self.store.doc_has(&scope)?, scope, unsent: whole })
        });
        Ok(Outbox { docs: docs.collect::<Result<_>>()?, ops: self.store.pending(usize::MAX >> 1)?, cursor: self.store.cursor()? })
    }

    pub fn take_in(&mut self, inbox: Inbox) -> Result<News> {
        let mut news = News::default();
        self.store.mark_synced(&inbox.sent)?;
        if inbox.whole {
            self.store.rebuild(&inbox.ops, &inbox.dropped)?;
            news.tasks = true;
        } else {
            news.tasks = self.store.apply_remote(&inbox.ops)?;
        }
        // Only now: were this to stop before, the same would come again.
        if let Some(cursor) = inbox.cursor {
            self.store.set_cursor(cursor)?;
        }
        for (scope, update) in &inbox.docs {
            self.store.doc_merge(scope, update)?;
            if scope == notes::SETTINGS { news.settings = true } else { news.notes = true }
        }
        for (scope, edit) in &inbox.docs_sent {
            self.store.doc_sent(scope, *edit)?;
        }
        if news.tasks || news.notes {
            self.reload()?;
        }
        Ok(news)
    }

    /// Whether everything here is with the server.
    pub fn all_sent(&self) -> Result<bool> {
        Ok(self.store.pending(1)?.is_empty() && self.store.unsent_docs()?.is_empty())
    }

    /// Everything of `other` put here too.
    pub fn bring(&mut self, other: &Library) -> Result<()> {
        let state = other.state();
        self.store.put_all(&state.areas)?;
        self.store.put_all(&state.projects)?;
        self.store.put_all(&state.headings)?;
        self.store.put_all(&state.tasks)?;
        self.store.put_all(&state.views)?;
        for tag in &state.tags {
            self.store.set_tag(tag, true)?;
        }
        for task in other.store.noted()? {
            let scope = notes::scope(&task);
            self.store.doc_bring(&scope, &other.store.doc_since(&scope, &[])?)?;
        }
        self.reload()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_links_as_people_give_them() {
        assert_eq!(address(" tally.example.com/ "), "https://tally.example.com");
        assert_eq!(address("localhost:8090"), "http://localhost:8090");
        assert_eq!(address("http://10.0.0.2:8090/"), "http://10.0.0.2:8090");
        assert_eq!(code("invite", "https://t.example/?a=1&invite=XyZ#top"), "XyZ");
        assert_eq!(code("reset", " abc "), "abc");
        assert_eq!(code("reset", "https://t.example/?invite=XyZ"), "");
        assert_eq!(escaped("note:a b/é"), "note%3Aa%20b%2F%C3%A9");
    }

    #[test]
    fn a_workspace_cannot_name_a_file_elsewhere() {
        let mut account = Account::default();
        (account.profile.user_id, account.workspace.id) = ("u1".into(), "../../etc/x".into());
        assert_eq!(account.file_name(), "u1.etcx.db");
    }

    #[test]
    fn what_is_heard_is_read_or_left() {
        assert_eq!(Heard::read(r#"{"type":"changed","version":3}"#), Some(Heard::Changed));
        let here = Heard::read(r#"{"type":"presence","from":7,"state":{"userId":"u","user":"A\nnn","color":"hsl(3 65% 45%)","taskId":null,"cursor":null}}"#);
        let Some(Heard::Here(from, presence)) = here else { panic!("not read") };
        assert_eq!((from.as_str(), presence.user.as_str(), presence.task_id), ("7", "Ann", None));
        assert_eq!(Heard::read(r#"{"type":"news"}"#), None);
        assert_eq!(Heard::read("?"), None);
    }

    #[test]
    fn refusals_read_as_sentences() {
        let refused = |why: &str| Trouble::Refused { status: 400, why: why.into() }.to_string();
        assert_eq!(refused("password must be at least 6 characters"), "Password must be at least 6 characters.");
        assert_eq!(refused(""), "The server answered with error 400.");
        assert_eq!(serde_json::from_str::<Role>("\"admin\"").unwrap(), Role::Viewer);
    }
}
