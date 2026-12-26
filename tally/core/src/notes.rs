//! The notes of each to-do, and the settings that follow a person between
//! devices: Yjs documents, so two people writing in one note at once both
//! keep what they wrote. One document a to-do, made when it first has
//! notes; each is kept whole in the database under its scope
//! (`note:<to-do>`, `settings`), the server's name for it.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value};
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{Any, ClientID, Doc, GetString, Map as _, OffsetKind, Options, Out, ReadTxn, StateVector, Text, Transact, Update};

use crate::canon::canon;
use crate::record::Store;
use crate::{Error, Result};

pub(crate) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS docs (scope TEXT PRIMARY KEY, state BLOB NOT NULL);";

pub const SETTINGS: &str = "settings";
/// The text inside a note's document.
const BODY: &str = "b";

pub fn scope(task: &str) -> String {
    format!("note:{task}")
}

/// One document, read from the database.
struct Kept {
    doc: Doc,
    scope: String,
}

impl Kept {
    fn load(db: &Connection, scope: &str) -> Result<Self> {
        // Yjs counts in UTF-16, and so must everyone who edits with it.
        let doc = Doc::with_options(Options { offset_kind: OffsetKind::Utf16, ..Options::with_client_id(client(db)?) });
        let state: Option<Vec<u8>> = db.query_row("SELECT state FROM docs WHERE scope=?", [scope], |r| r.get(0)).optional()?;
        let kept = Kept { doc, scope: scope.into() };
        if let Some(state) = state {
            kept.merge(&state)?;
        }
        Ok(kept)
    }

    fn merge(&self, update: &[u8]) -> Result<()> {
        let update = Update::decode_v1(update).map_err(|e| Error::Notes(e.to_string()))?;
        self.doc.transact_mut().apply_update(update).map_err(|e| Error::Notes(e.to_string()))
    }

    fn keep(&self, db: &Connection) -> Result<()> {
        let state = self.doc.transact().encode_state_as_update_v1(&StateVector::default());
        db.execute("INSERT OR REPLACE INTO docs(scope,state) VALUES(?,?)", params![self.scope, state])?;
        Ok(())
    }

    fn text(&self) -> String {
        let text = self.doc.get_or_insert_text(BODY);
        text.get_string(&self.doc.transact())
    }
}

/// This device's number in the documents. Yjs keeps them in 53 bits.
fn client(db: &Connection) -> Result<ClientID> {
    let known: Option<String> = db.query_row("SELECT value FROM meta WHERE key='client'", [], |r| r.get(0)).optional()?;
    let id = match known.and_then(|c| c.parse::<u64>().ok()) {
        Some(id) => id,
        None => {
            let id = crate::random_u64() >> 32;
            db.execute("INSERT OR REPLACE INTO meta(key,value) VALUES('client',?)", [id.to_string()])?;
            id
        }
    };
    Ok(ClientID::new(id))
}

impl Store {
    pub fn note(&self, task: &str) -> Result<String> {
        Ok(Kept::load(self.db(), &scope(task))?.text())
    }

    /// The to-dos that have notes, for the mark on their rows.
    pub fn noted(&self) -> Result<Vec<String>> {
        let mut query = self.db().prepare("SELECT scope FROM docs WHERE scope LIKE 'note:%'")?;
        let scopes: Vec<String> = query.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let mut noted = Vec::new();
        for scope in scopes {
            if !Kept::load(self.db(), &scope)?.text().trim().is_empty() {
                noted.push(scope["note:".len()..].to_string());
            }
        }
        Ok(noted)
    }

    /// The notes as they now read. Only the stretch that changed is
    /// written, so what someone else typed elsewhere in them stays.
    pub fn set_note(&self, task: &str, now: &str) -> Result<()> {
        let kept = Kept::load(self.db(), &scope(task))?;
        let before = kept.text();
        if before == now {
            return Ok(());
        }
        let (start, end_before, end_now) = changed(&before, now);
        let utf16 = |s: &str| s.encode_utf16().count() as u32;
        let text = kept.doc.get_or_insert_text(BODY);
        {
            let mut tx = kept.doc.transact_mut();
            let at = utf16(&before[..start]);
            let removed = utf16(&before[start..end_before]);
            if removed > 0 {
                text.remove_range(&mut tx, at, removed);
            }
            if end_now > start {
                text.insert(&mut tx, at, &now[start..end_now]);
            }
        }
        kept.keep(self.db())
    }

    /// The settings shared between one person's devices.
    pub fn shared_settings(&self) -> Result<Map<String, Value>> {
        let kept = Kept::load(self.db(), SETTINGS)?;
        let map = kept.doc.get_or_insert_map(SETTINGS);
        let tx = kept.doc.transact();
        Ok(map.iter(&tx).filter_map(|(key, value)| if let Out::Any(any) = value { Some((key.to_string(), serde_json::to_value(any).ok()?)) } else { None }).collect())
    }

    pub fn set_shared_setting(&self, key: &str, value: &Value) -> Result<()> {
        if self.shared_settings()?.get(key).is_some_and(|kept| canon(kept) == canon(value)) {
            return Ok(());
        }
        let kept = Kept::load(self.db(), SETTINGS)?;
        let map = kept.doc.get_or_insert_map(SETTINGS);
        let any = Any::from_json(&canon(value)).map_err(|e| Error::Notes(e.to_string()))?;
        map.insert(&mut kept.doc.transact_mut(), key, any);
        kept.keep(self.db())
    }

    // ---- syncing: each side says what it has, and gets what it lacks

    pub fn doc_has(&self, scope: &str) -> Result<Vec<u8>> {
        Ok(Kept::load(self.db(), scope)?.doc.transact().state_vector().encode_v1())
    }

    /// What a holder of `has` lacks (all of it, when that is empty).
    pub fn doc_since(&self, scope: &str, has: &[u8]) -> Result<Vec<u8>> {
        let has = if has.is_empty() { StateVector::default() } else { StateVector::decode_v1(has).map_err(|e| Error::Notes(e.to_string()))? };
        Ok(Kept::load(self.db(), scope)?.doc.transact().encode_state_as_update_v1(&has))
    }

    pub fn doc_merge(&self, scope: &str, update: &[u8]) -> Result<()> {
        let kept = Kept::load(self.db(), scope)?;
        kept.merge(update)?;
        kept.keep(self.db())
    }
}

/// Where two texts differ: the start in both, then the end in each. Always
/// between whole characters.
fn changed(before: &str, now: &str) -> (usize, usize, usize) {
    let start: usize = before.chars().zip(now.chars()).take_while(|(a, b)| a == b).map(|(c, _)| c.len_utf8()).sum();
    let end: usize = before[start..].chars().rev().zip(now[start..].chars().rev()).take_while(|(a, b)| a == b).map(|(c, _)| c.len_utf8()).sum();
    (start, before.len() - end, now.len() - end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn swap(a: &Store, b: &Store, scope: &str) {
        let (to_b, to_a) = (a.doc_since(scope, &b.doc_has(scope).unwrap()).unwrap(), b.doc_since(scope, &a.doc_has(scope).unwrap()).unwrap());
        b.doc_merge(scope, &to_b).unwrap();
        a.doc_merge(scope, &to_a).unwrap();
    }

    #[test]
    fn two_people_writing_in_one_note_both_keep_their_words() {
        let (a, b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        a.set_note("t", "Bring 🎒 and water").unwrap();
        swap(&a, &b, "note:t");
        a.set_note("t", "Bring 🎒 and cold water").unwrap();
        // Each edit is kept as it is made, as typing does.
        b.set_note("t", "Bring the 🎒 and water").unwrap();
        b.set_note("t", "Bring the 🎒 and water 💧").unwrap();
        swap(&a, &b, "note:t");
        assert_eq!(a.note("t").unwrap(), "Bring the 🎒 and cold water 💧");
        assert_eq!(b.note("t").unwrap(), a.note("t").unwrap());
        assert_eq!(a.noted().unwrap(), ["t"]);
    }

    #[test]
    fn notes_can_be_cleared() {
        let store = Store::in_memory().unwrap();
        store.set_note("t", "gone soon").unwrap();
        store.set_note("t", "").unwrap();
        assert_eq!(store.note("t").unwrap(), "");
        assert!(store.noted().unwrap().is_empty());
    }

    #[test]
    fn settings_travel() {
        let (a, b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        a.set_shared_setting("showCompleted", &json!(false)).unwrap();
        b.set_shared_setting("smartListOrder", &json!(["today", "someday"])).unwrap();
        swap(&a, &b, SETTINGS);
        assert_eq!(Value::Object(b.shared_settings().unwrap()), json!({"showCompleted": false, "smartListOrder": ["today", "someday"]}));
    }
}
