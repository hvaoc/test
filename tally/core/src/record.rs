//! The to-dos' database. Every field is a register whose latest write wins,
//! tags are a set, and being there at all is a register too, so two devices
//! that have seen the same operations hold the same thing whatever order
//! they came in. Each local change is logged as an operation for the server.
//!
//! `fields`, `setelems`, `presence`, `oplog` and `meta` are the truth;
//! `tasks` and `tasks_fts` are made from them, for lists too long to read
//! whole.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Params, Row, ToSql, Transaction, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::canon::canon;
use crate::hlc::{Clock, Hlc, now_ms};
use crate::model::{Entity, State};
use crate::{Error, Result, rank};

/// One change, as it is logged and sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Op {
    /// `field`, `set` or `presence`.
    #[serde(rename = "t")]
    pub op: String,
    #[serde(rename = "k")]
    pub kind: String,
    #[serde(rename = "i")]
    pub id: String,
    #[serde(rename = "f", default, skip_serializing_if = "String::is_empty")]
    pub field: String,
    #[serde(rename = "e", default, skip_serializing_if = "String::is_empty")]
    pub element: String,
    /// The value's canonical JSON.
    #[serde(rename = "v", default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    #[serde(rename = "p", default, skip_serializing_if = "std::ops::Not::not")]
    pub present: bool,
    #[serde(rename = "h")]
    pub time: Hlc,
}

impl Op {
    fn new(op: &str, kind: &str, id: &str) -> Self {
        Op { op: op.into(), kind: kind.into(), id: id.into(), field: String::new(), element: String::new(), value: String::new(), present: false, time: Hlc::default() }
    }
    pub fn presence(kind: &str, id: &str, present: bool) -> Self {
        Op { present, ..Op::new("presence", kind, id) }
    }
    pub fn field(kind: &str, id: &str, field: &str, value: &Value) -> Self {
        Op { field: field.into(), value: canon(value), ..Op::new("field", kind, id) }
    }
    pub fn tag(task: &str, tag: &str, present: bool) -> Self {
        Op { field: "tags".into(), element: canon(&Value::from(tag)), present, ..Op::new("set", "task", task) }
    }
    /// Whether the title search has to be told.
    fn retitles(&self) -> bool {
        self.op == "presence" || (self.op == "field" && self.field == "title")
    }
}

/// A row of a long list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaskRow {
    pub id: String,
    pub title: String,
    pub project_id: String,
    pub when: String,
    pub deadline: String,
    pub priority: i64,
    pub completed: bool,
    pub rank: String,
}

/// One condition of a [`Filter`]: `priority >= 2`, `projectId in [a, b]`.
#[derive(Clone, Debug)]
pub struct Cond {
    pub field: &'static str,
    pub op: &'static str,
    pub values: Vec<Value>,
}

/// Which rows, and which page of them.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub open_only: bool,
    pub completed_only: bool,
    pub conditions: Vec<Cond>,
    /// 0 is all.
    pub limit: usize,
    pub offset: usize,
}

const ROW: &str = "id,title,projectId,whenDate,deadline,priority,completed,rank";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS fields (
  kind TEXT NOT NULL, id TEXT NOT NULL, field TEXT NOT NULL,
  value TEXT NOT NULL, hlc TEXT NOT NULL,
  PRIMARY KEY (kind, id, field)
);
CREATE TABLE IF NOT EXISTS setelems (
  kind TEXT NOT NULL, id TEXT NOT NULL, field TEXT NOT NULL, elem TEXT NOT NULL,
  present INTEGER NOT NULL, hlc TEXT NOT NULL,
  PRIMARY KEY (kind, id, field, elem)
);
CREATE TABLE IF NOT EXISTS presence (
  kind TEXT NOT NULL, id TEXT NOT NULL, present INTEGER NOT NULL, hlc TEXT NOT NULL,
  PRIMARY KEY (kind, id)
);
CREATE TABLE IF NOT EXISTS oplog (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  optype TEXT NOT NULL, kind TEXT NOT NULL, id TEXT NOT NULL,
  field TEXT NOT NULL DEFAULT '', elem TEXT NOT NULL DEFAULT '',
  value TEXT NOT NULL DEFAULT '', present INTEGER NOT NULL DEFAULT 0,
  hlc TEXT NOT NULL, synced INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS oplog_unsynced ON oplog(seq) WHERE synced = 0;
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS tasks (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL DEFAULT '',
  projectId TEXT NOT NULL DEFAULT '',
  whenDate TEXT NOT NULL DEFAULT '',
  deadline TEXT NOT NULL DEFAULT '',
  priority INTEGER NOT NULL DEFAULT 0,
  completed INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'open',
  parentId TEXT NOT NULL DEFAULT '',
  ord REAL NOT NULL DEFAULT 0,
  rank TEXT NOT NULL DEFAULT '',
  notesPreview TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS tasks_rank ON tasks(rank);
CREATE INDEX IF NOT EXISTS tasks_proj_comp ON tasks(projectId, completed, rank);
CREATE INDEX IF NOT EXISTS tasks_status_ord ON tasks(status, ord);
CREATE INDEX IF NOT EXISTS tasks_completed ON tasks(completed, rank);
CREATE INDEX IF NOT EXISTS tasks_when_rank ON tasks(whenDate, rank);
CREATE INDEX IF NOT EXISTS tasks_deadline_rank ON tasks(deadline, rank) WHERE deadline <> '';
CREATE INDEX IF NOT EXISTS tasks_priority_rank ON tasks(priority, rank);
CREATE INDEX IF NOT EXISTS tasks_open_when ON tasks(whenDate, rank) WHERE status = 'open';
CREATE INDEX IF NOT EXISTS tasks_open_deadline ON tasks(deadline, rank) WHERE status = 'open' AND deadline <> '';
CREATE VIRTUAL TABLE IF NOT EXISTS tasks_fts USING fts5(title);
";

pub struct Store {
    db: Connection,
    clock: Clock,
    /// How many to-dos have been appended, for the next one's rank.
    appended: u64,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::with(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::with(Connection::open_in_memory()?)
    }

    /// From what [`image`](Self::image) gave, for where there are no files.
    pub fn from_image(image: &[u8]) -> Result<Self> {
        let mut db = Connection::open_in_memory()?;
        db.deserialize_read_exact("main", image, image.len(), false)?;
        Self::with(db)
    }

    /// The whole database as the bytes of its file.
    pub fn image(&mut self) -> Result<Vec<u8>> {
        Ok(self.db.serialize("main")?.to_vec())
    }

    /// Goes up with every row written.
    pub fn writes(&self) -> u64 {
        self.db.total_changes()
    }

    fn with(db: Connection) -> Result<Self> {
        // NORMAL can lose the last write in a power cut, never the file.
        db.execute_batch("PRAGMA busy_timeout=5000; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA analysis_limit=400;")?;
        db.execute_batch(SCHEMA)?;
        db.execute_batch(crate::notes::SCHEMA)?;
        db.set_prepared_statement_cache_capacity(64);
        let node = match meta(&db, "node")? {
            Some(node) if !node.is_empty() => node,
            _ => new_node(&db)?,
        };
        let last = meta(&db, "hlc")?.map(|t| Hlc::parse(&t)).unwrap_or_default();
        let appended = meta(&db, "rankctr")?.and_then(|n| n.parse().ok()).unwrap_or(0);
        Ok(Store { db, clock: Clock { last, node, now: now_ms }, appended })
    }

    pub fn node(&self) -> &str {
        &self.clock.node
    }

    pub(crate) fn db(&self) -> &Connection {
        &self.db
    }

    // ---- writing

    /// `entity` as it is now: only the fields that differ from what is kept
    /// become operations. True when any did.
    pub fn put<E: Entity>(&mut self, entity: &E) -> Result<bool> {
        self.put_all(std::slice::from_ref(entity))
    }

    /// Several of a kind, all or none of them.
    pub fn put_all<E: Entity>(&mut self, entities: &[E]) -> Result<bool> {
        let mut ops = Vec::new();
        for entity in entities {
            let Value::Object(fields) = serde_json::to_value(entity)? else { continue };
            ops.extend(self.changes(E::KIND, entity.id(), &fields)?);
        }
        self.write(ops)
    }

    fn changes(&self, kind: &str, id: &str, wanted: &Map<String, Value>) -> Result<Vec<Op>> {
        let mut ops = Vec::new();
        let there = self.present(kind, id)?;
        if !there {
            ops.push(Op::presence(kind, id, true));
        }
        let kept = self.fields(kind, id)?;
        for (field, value) in wanted {
            // The notes are a document of their own; the tags are a set.
            if field == "id" || (kind == "task" && (field == "notes" || field == "tags")) {
                continue;
            }
            match kept.get(field) {
                Some(kept) if *kept == canon(value) => {}
                // Nothing was kept, and there is nothing to keep.
                None if value.is_null() => {}
                _ => ops.push(Op::field(kind, id, field, value)),
            }
        }
        if kind == "task" {
            if !there && !kept.contains_key("rank") && !wanted.contains_key("rank") {
                // Filled in as it is written, when the counter is moved.
                ops.push(Op::field(kind, id, "rank", &Value::Null));
            }
            let wanted: BTreeSet<&str> = wanted.get("tags").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
            let kept = self.tags_of(id)?;
            ops.extend(wanted.iter().filter(|t| !kept.contains(**t)).map(|t| Op::tag(id, t, true)));
            ops.extend(kept.iter().filter(|t| !wanted.contains(t.as_str())).map(|t| Op::tag(id, t, false)));
        }
        Ok(ops)
    }

    pub fn set_field(&mut self, kind: &str, id: &str, field: &str, value: impl Into<Value>) -> Result<bool> {
        self.write(vec![Op::field(kind, id, field, &value.into())])
    }

    /// Gone for good, here and wherever this is synced.
    pub fn delete(&mut self, kind: &str, ids: &[&str]) -> Result<bool> {
        self.write(ids.iter().map(|id| Op::presence(kind, id, false)).collect())
    }

    /// A tag in the list of tags to choose from.
    pub fn set_tag(&mut self, tag: &str, present: bool) -> Result<bool> {
        self.write(vec![Op::presence("tag", tag, present)])
    }

    /// Move a to-do between two others (empty: the start, the end).
    pub fn move_task(&mut self, id: &str, after: &str, before: &str) -> Result<bool> {
        let rank_of = |id: &str| -> Result<String> { Ok(self.db.query_row("SELECT rank FROM tasks WHERE id=?", [id], |r| r.get(0)).optional()?.unwrap_or_default()) };
        let rank = rank::between(&rank_of(after)?, &rank_of(before)?);
        self.set_field("task", id, "rank", rank)
    }

    /// Stamp, apply and log local changes, all of them or none.
    pub fn write(&mut self, ops: Vec<Op>) -> Result<bool> {
        if ops.is_empty() {
            return Ok(false);
        }
        let tx = self.db.transaction()?;
        let mut touched = BTreeMap::new();
        for mut op in ops {
            if op.kind == "task" && op.field == "rank" && op.value == "null" {
                self.appended += 1;
                op.value = canon(&Value::from(rank::pad62(self.appended)));
            }
            op.time = self.clock.local();
            if apply(&tx, &op)? {
                log(&tx, &op)?;
                touch(&mut touched, &op);
            }
        }
        finish(tx, &touched, &self.clock, self.appended)?;
        Ok(true)
    }

    // ---- reading

    fn present(&self, kind: &str, id: &str) -> Result<bool> {
        let mut query = self.db.prepare_cached("SELECT present FROM presence WHERE kind=? AND id=?")?;
        Ok(query.query_row([kind, id], |r| r.get(0)).optional()?.unwrap_or(false))
    }

    fn fields(&self, kind: &str, id: &str) -> Result<HashMap<String, String>> {
        fields(&self.db, kind, id)
    }

    fn tags_of(&self, task: &str) -> Result<BTreeSet<String>> {
        let mut query = self.db.prepare_cached("SELECT elem FROM setelems WHERE kind='task' AND id=? AND field='tags' AND present=1")?;
        let tags = query.query_map([task], |r| r.get::<_, String>(0))?.map(|t| Ok(text(&t?))).collect();
        tags
    }

    pub fn has_data(&self) -> Result<bool> {
        Ok(self.db.query_row("SELECT EXISTS(SELECT 1 FROM presence WHERE present=1)", [], |r| r.get(0))?)
    }

    /// Everything, sorted by id within its kind.
    pub fn state(&self) -> Result<State> {
        let mut rows: BTreeMap<(String, String), Map<String, Value>> = BTreeMap::new();
        let mut query = self.db.prepare("SELECT kind,id FROM presence WHERE present=1")?;
        for row in query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (kind, id) = row?;
            rows.insert((kind, id.clone()), Map::from_iter([("id".to_string(), Value::from(id))]));
        }
        let mut query = self.db.prepare("SELECT kind,id,field,value FROM fields")?;
        let mut fields = query.query([])?;
        while let Some(row) = fields.next()? {
            if let Some(object) = rows.get_mut(&(row.get(0)?, row.get(1)?))
                && let Ok(value) = serde_json::from_str(&row.get::<_, String>(3)?)
            {
                object.insert(row.get(2)?, value);
            }
        }
        let mut query = self.db.prepare("SELECT id,elem FROM setelems WHERE kind='task' AND field='tags' AND present=1 ORDER BY id,elem")?;
        let mut tags = query.query([])?;
        while let Some(row) = tags.next()? {
            if let Some(object) = rows.get_mut(&("task".into(), row.get(0)?))
                && let Value::Array(list) = object.entry("tags").or_insert_with(|| Value::Array(Vec::new()))
            {
                list.push(Value::from(text(&row.get::<_, String>(1)?)));
            }
        }
        let mut state = State::default();
        for ((kind, id), object) in rows {
            let object = Value::Object(object);
            match kind.as_str() {
                "area" => state.areas.push(serde_json::from_value(object)?),
                "project" => state.projects.push(serde_json::from_value(object)?),
                "heading" => state.headings.push(serde_json::from_value(object)?),
                "task" => state.tasks.push(serde_json::from_value(object)?),
                "customView" => state.views.push(serde_json::from_value(object)?),
                "tag" => state.tags.push(id),
                _ => {}
            }
        }
        Ok(state)
    }

    pub fn tasks(&self, filter: &Filter) -> Result<Vec<TaskRow>> {
        let (condition, values) = filter.condition("")?;
        self.rows(&format!("SELECT {ROW} FROM tasks{condition} ORDER BY rank, id{}", filter.page()), values)
    }

    pub fn count(&self, filter: &Filter) -> Result<usize> {
        let (condition, values) = filter.condition("")?;
        Ok(self.db.query_row(&format!("SELECT COUNT(*) FROM tasks{condition}"), params_from_iter(values), |r| r.get::<_, i64>(0))? as usize)
    }

    /// To-dos with a word of their title starting with each word of `words`.
    pub fn search(&self, words: &str, filter: &Filter) -> Result<Vec<TaskRow>> {
        let words: Vec<String> = words.split_whitespace().map(|w| w.replace('"', "")).filter(|w| !w.is_empty()).map(|w| format!("\"{w}\"*")).collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let (condition, mut values) = filter.condition("t.")?;
        values.insert(0, Box::new(words.join(" ")));
        let columns = ROW.split(',').map(|c| format!("t.{c}")).collect::<Vec<_>>().join(",");
        self.rows(
            &format!("SELECT {columns} FROM tasks t JOIN (SELECT rowid FROM tasks_fts WHERE tasks_fts MATCH ?) m ON m.rowid=t.rowid{condition} ORDER BY t.rank, t.id{}", filter.page()),
            values,
        )
    }

    /// The Today list straight from the database. Three searches rather than
    /// one with an OR, which could use no index; the planner misjudges the
    /// ranges, so each names its own.
    pub fn today(&self, today: &str) -> Result<Vec<TaskRow>> {
        let arm = |index: &str, column: &str, condition: &str| format!("SELECT {ROW},ord FROM tasks INDEXED BY {index} WHERE status='open' AND parentId='' AND {column} {condition}");
        let days = |column: &str| format!(">= '0000-00-00' AND {column} <= ?1 AND {column} LIKE '____-__-__'");
        let sql = format!(
            "SELECT {ROW} FROM ({} UNION {} UNION {}) ORDER BY ord, id",
            arm("tasks_open_when", "whenDate", "IN ('today','evening')"),
            arm("tasks_open_when", "whenDate", &days("whenDate")),
            arm("tasks_open_deadline", "deadline <> '' AND deadline", &days("deadline")),
        );
        self.rows(&sql, vec![Box::new(today.to_string())])
    }

    fn rows(&self, sql: &str, values: Vec<Box<dyn ToSql>>) -> Result<Vec<TaskRow>> {
        let mut query = self.db.prepare_cached(sql)?;
        let rows = query.query_map(params_from_iter(values), task_row)?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    // ---- syncing

    /// Local changes the server has not had, oldest first, each with its
    /// number in the log. They stay until [`Store::mark_synced`].
    pub fn pending(&self, limit: usize) -> Result<Vec<(i64, Op)>> {
        let mut query = self.db.prepare_cached("SELECT seq,optype,kind,id,field,elem,value,present,hlc FROM oplog WHERE synced=0 ORDER BY seq LIMIT ?")?;
        let ops = query
            .query_map([limit as i64], |r| {
                let op = Op { op: r.get(1)?, kind: r.get(2)?, id: r.get(3)?, field: r.get(4)?, element: r.get(5)?, value: r.get(6)?, present: r.get(7)?, time: Hlc::parse(&r.get::<_, String>(8)?) };
                Ok((r.get(0)?, op))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ops)
    }

    pub fn mark_synced(&mut self, numbers: &[i64]) -> Result<()> {
        let tx = self.db.transaction()?;
        for number in numbers {
            execute(&tx, "UPDATE oplog SET synced=1 WHERE seq=?", [number])?;
        }
        Ok(tx.commit()?)
    }

    /// Changes from other devices. The same ones twice, or in another
    /// order, come to the same.
    pub fn apply_remote(&mut self, ops: &[Op]) -> Result<bool> {
        let tx = self.db.transaction()?;
        let mut touched = BTreeMap::new();
        let mut any = false;
        for op in ops {
            self.clock.witness(&op.time);
            // Our own, come back.
            if op.time.node == self.clock.node {
                continue;
            }
            if apply(&tx, op)? {
                any = true;
                touch(&mut touched, op);
            }
        }
        finish(tx, &touched, &self.clock, self.appended)?;
        Ok(any)
    }

    /// Everything of `other` here too, each change as late as it was made
    /// there: what was changed later here stays. All of it is to be sent.
    pub(crate) fn bring(&mut self, other: &Store) -> Result<()> {
        let mut ops = Vec::new();
        for (op, sql) in [
            ("presence", "SELECT kind,id,'','','',present,hlc FROM presence"),
            ("field", "SELECT kind,id,field,'',value,0,hlc FROM fields"),
            ("set", "SELECT kind,id,field,elem,'',present,hlc FROM setelems"),
        ] {
            let mut query = other.db.prepare(sql)?;
            let rows = query.query_map([], |r| Ok(Op { op: op.into(), kind: r.get(0)?, id: r.get(1)?, field: r.get(2)?, element: r.get(3)?, value: r.get(4)?, present: r.get(5)?, time: Hlc::parse(&r.get::<_, String>(6)?) }))?;
            for row in rows {
                ops.push(row?);
            }
        }
        // As they were made, so that a server is told of them in turn.
        ops.sort_by(|a, b| a.time.cmp(&b.time));
        let tx = self.db.transaction()?;
        let mut touched = BTreeMap::new();
        for op in &ops {
            self.clock.witness(&op.time);
            if apply(&tx, op)? {
                log(&tx, op)?;
                touch(&mut touched, op);
            }
        }
        self.appended = self.appended.max(other.appended);
        finish(tx, &touched, &self.clock, self.appended)
    }

    /// Do `f` as if it were the beginning of time, so that anything anyone
    /// did or does is later.
    pub(crate) fn long_ago<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let now = std::mem::replace(&mut self.clock.now, || 1);
        let done = f(self);
        self.clock.now = now;
        done
    }

    /// How far into the server's log this device has read.
    pub fn cursor(&self) -> Result<i64> {
        Ok(meta(&self.db, "cursor")?.and_then(|c| c.parse().ok()).unwrap_or(0))
    }

    pub fn set_cursor(&self, cursor: i64) -> Result<()> {
        set_meta(&self.db, "cursor", &cursor.to_string())
    }

    /// The server has forgotten deletions this device never heard of: what
    /// it holds is taken whole in place of what is here, and what is still
    /// unsent, but for `dropped`, is put back on top. Notes stay.
    pub fn rebuild(&mut self, whole: &[Op], dropped: &[i64]) -> Result<()> {
        self.mark_synced(dropped)?;
        let unsent: Vec<Op> = self.pending(usize::MAX >> 1)?.into_iter().map(|(_, op)| op).collect();
        self.db.execute_batch("BEGIN; DELETE FROM fields; DELETE FROM setelems; DELETE FROM presence; DELETE FROM oplog WHERE synced=1; DELETE FROM tasks; DELETE FROM tasks_fts; COMMIT;")?;
        // A new device, for its own old changes in the copy to be taken.
        self.clock.node = new_node(&self.db)?;
        self.apply_remote(whole)?;
        self.apply_remote(&unsent)?;
        Ok(())
    }

    /// Everything forgotten; the device is a new one afterwards, so its old
    /// changes read back from a server are taken as another's.
    pub fn wipe(&mut self) -> Result<()> {
        self.db.execute_batch("BEGIN; DELETE FROM fields; DELETE FROM setelems; DELETE FROM presence; DELETE FROM oplog; DELETE FROM meta; DELETE FROM tasks; DELETE FROM tasks_fts; DELETE FROM docs; DELETE FROM unsent; COMMIT;")?;
        self.clock = Clock { last: Hlc::default(), node: new_node(&self.db)?, now: self.clock.now };
        self.appended = 0;
        Ok(())
    }
}

impl Filter {
    fn page(&self) -> String {
        if self.limit > 0 { format!(" LIMIT {} OFFSET {}", self.limit, self.offset) } else { String::new() }
    }

    /// The WHERE clause and its values. Only fields and operators listed
    /// here reach the SQL.
    fn condition(&self, table: &str) -> Result<(String, Vec<Box<dyn ToSql>>)> {
        let (mut parts, mut values): (Vec<String>, Vec<Box<dyn ToSql>>) = (Vec::new(), Vec::new());
        if self.open_only {
            parts.push(format!("{table}completed=0"));
        }
        if self.completed_only {
            parts.push(format!("{table}completed=1"));
        }
        for cond in &self.conditions {
            let column = match cond.field {
                "when" => "whenDate",
                field @ ("projectId" | "priority" | "deadline" | "completed" | "rank") => field,
                other => return Err(Error::Query(format!("no filter on {other}"))),
            };
            match (cond.op, cond.values.len()) {
                ("in", 0) => parts.push("0=1".into()),
                ("not in", 0) => {}
                ("in" | "not in", n) => parts.push(format!("{table}{column} {} ({})", cond.op, vec!["?"; n].join(","))),
                ("=" | "!=" | "<>" | ">" | "<" | ">=" | "<=", 1) => parts.push(format!("{table}{column} {} ?", cond.op)),
                (op, n) => return Err(Error::Query(format!("no operator {op} with {n} values"))),
            }
            for value in &cond.values {
                values.push(match value {
                    Value::String(s) => Box::new(s.clone()),
                    Value::Bool(b) => Box::new(*b),
                    Value::Number(n) if n.is_i64() => Box::new(n.as_i64()),
                    other => Box::new(other.as_f64()),
                });
            }
        }
        let clause = if parts.is_empty() { String::new() } else { format!(" WHERE {}", parts.join(" AND ")) };
        Ok((clause, values))
    }
}

fn execute(db: &Connection, sql: &str, values: impl Params) -> Result<usize> {
    Ok(db.prepare_cached(sql)?.execute(values)?)
}

fn meta(db: &Connection, key: &str) -> Result<Option<String>> {
    Ok(db.query_row("SELECT value FROM meta WHERE key=?", [key], |r| r.get(0)).optional()?)
}

fn set_meta(db: &Connection, key: &str, value: &str) -> Result<()> {
    execute(db, "INSERT OR REPLACE INTO meta(key,value) VALUES(?,?)", [key, value])?;
    Ok(())
}

fn new_node(db: &Connection) -> Result<String> {
    let node = format!("dev-{}", crate::random_hex());
    set_meta(db, "node", &node)?;
    Ok(node)
}

/// A stored string's text.
fn text(json: &str) -> String {
    serde_json::from_str(json).unwrap_or_default()
}

fn fields(db: &Connection, kind: &str, id: &str) -> Result<HashMap<String, String>> {
    let mut query = db.prepare_cached("SELECT field,value FROM fields WHERE kind=? AND id=?")?;
    let fields = query.query_map([kind, id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(fields)
}

fn task_row(r: &Row) -> rusqlite::Result<TaskRow> {
    Ok(TaskRow { id: r.get(0)?, title: r.get(1)?, project_id: r.get(2)?, when: r.get(3)?, deadline: r.get(4)?, priority: r.get(5)?, completed: r.get(6)?, rank: r.get(7)? })
}

/// The change taken if it is later than what is there. True when it was.
fn apply(tx: &Transaction, op: &Op) -> Result<bool> {
    let later = |kept: Option<String>| kept.is_none_or(|kept| op.time > Hlc::parse(&kept));
    let time = op.time.to_string();
    match op.op.as_str() {
        "presence" => {
            let kept = tx.prepare_cached("SELECT hlc FROM presence WHERE kind=? AND id=?")?.query_row([&op.kind, &op.id], |r| r.get(0)).optional()?;
            Ok(later(kept) && execute(tx, "INSERT OR REPLACE INTO presence(kind,id,present,hlc) VALUES(?,?,?,?)", params![op.kind, op.id, op.present, time])? > 0)
        }
        "field" => {
            let kept = tx.prepare_cached("SELECT hlc FROM fields WHERE kind=? AND id=? AND field=?")?.query_row([&op.kind, &op.id, &op.field], |r| r.get(0)).optional()?;
            Ok(later(kept) && execute(tx, "INSERT OR REPLACE INTO fields(kind,id,field,value,hlc) VALUES(?,?,?,?,?)", params![op.kind, op.id, op.field, op.value, time])? > 0)
        }
        "set" => {
            let kept = tx.prepare_cached("SELECT hlc FROM setelems WHERE kind=? AND id=? AND field=? AND elem=?")?.query_row([&op.kind, &op.id, &op.field, &op.element], |r| r.get(0)).optional()?;
            Ok(later(kept) && execute(tx, "INSERT OR REPLACE INTO setelems(kind,id,field,elem,present,hlc) VALUES(?,?,?,?,?,?)", params![op.kind, op.id, op.field, op.element, op.present, time])? > 0)
        }
        // A newer app's; this one has no place for it.
        _ => Ok(false),
    }
}

/// A change to be sent.
fn log(tx: &Transaction, op: &Op) -> Result<()> {
    execute(
        tx,
        "INSERT INTO oplog(optype,kind,id,field,elem,value,present,hlc) VALUES(?,?,?,?,?,?,?,?)",
        params![op.op, op.kind, op.id, op.field, op.element, op.value, op.present, op.time.to_string()],
    )?;
    Ok(())
}

/// The to-dos to project again, and whether their titles may have changed.
type Touched = BTreeMap<String, bool>;

fn touch(touched: &mut Touched, op: &Op) {
    if op.kind == "task" {
        *touched.entry(op.id.clone()).or_default() |= op.retitles();
    }
}

fn finish(tx: Transaction, touched: &Touched, clock: &Clock, appended: u64) -> Result<()> {
    for (id, retitled) in touched {
        project(&tx, id, *retitled)?;
    }
    set_meta(&tx, "hlc", &clock.last.to_string())?;
    set_meta(&tx, "rankctr", &appended.to_string())?;
    Ok(tx.commit()?)
}

/// One to-do's row in `tasks` made again from its fields. The title index
/// is only written when it has to be: most edits do not touch the title.
fn project(tx: &Transaction, id: &str, retitled: bool) -> Result<()> {
    let row = |tx: &Transaction| -> Result<Option<i64>> { Ok(tx.prepare_cached("SELECT rowid FROM tasks WHERE id=?")?.query_row([id], |r| r.get(0)).optional()?) };
    let present = tx.prepare_cached("SELECT present FROM presence WHERE kind='task' AND id=?")?.query_row([id], |r| r.get(0)).optional()?.unwrap_or(false);
    if !present {
        if let Some(row) = row(tx)? {
            execute(tx, "DELETE FROM tasks WHERE rowid=?", [row])?;
            execute(tx, "DELETE FROM tasks_fts WHERE rowid=?", [row])?;
        }
        return Ok(());
    }
    let fields = fields(tx, "task", id)?;
    let value = |field: &str| fields.get(field).and_then(|v| serde_json::from_str::<Value>(v).ok()).unwrap_or_default();
    let words = |field: &str| value(field).as_str().unwrap_or("").to_string();
    let status = match (words("status"), value("completed").as_bool()) {
        // Before there was a status there was only done or not.
        (status, Some(true)) if status.is_empty() => "completed".into(),
        (status, _) if status.is_empty() => "open".into(),
        (status, _) => status,
    };
    let title = words("title");
    execute(
        tx,
        "INSERT INTO tasks(id,title,projectId,whenDate,deadline,priority,completed,status,parentId,ord,rank)
         VALUES(?,?,?,?,?,?,?,?,?,?,?)
         ON CONFLICT(id) DO UPDATE SET title=excluded.title, projectId=excluded.projectId, whenDate=excluded.whenDate,
           deadline=excluded.deadline, priority=excluded.priority, completed=excluded.completed, status=excluded.status,
           parentId=excluded.parentId, ord=excluded.ord, rank=excluded.rank",
        params![id, title, words("projectId"), words("when"), words("deadline"), value("priority").as_f64().unwrap_or(0.0) as i64, status == "completed", status, words("parentId"), value("order").as_f64().unwrap_or(0.0), words("rank")],
    )?;
    if retitled && let Some(row) = row(tx)? {
        execute(tx, "DELETE FROM tasks_fts WHERE rowid=?", [row])?;
        execute(tx, "INSERT INTO tasks_fts(rowid,title) VALUES(?,?)", params![row, title])?;
    }
    Ok(())
}
