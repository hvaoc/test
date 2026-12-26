//! What Tally keeps. The names on disk are the older apps' (camelCase), and
//! a field this version does not know is carried along untouched.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// When a to-do is planned: a bucket, or a day written `YYYY-MM-DD`.
pub mod when {
    pub const TODAY: &str = "today";
    pub const EVENING: &str = "evening";
    pub const SOMEDAY: &str = "someday";
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Open,
    Completed,
    Canceled,
    Trashed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    High,
    Medium,
    Low,
}

impl Priority {
    pub const ALL: [Priority; 3] = [Priority::High, Priority::Medium, Priority::Low];

    pub fn label(self) -> &'static str {
        match self {
            Priority::High => "High",
            Priority::Medium => "Medium",
            Priority::Low => "Low",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Priority::High => "high",
            Priority::Medium => "medium",
            Priority::Low => "low",
        }
    }
}

/// A stored `null`, or a value of a kind not expected, is the default: one
/// odd field must not lose the to-do it is in.
fn lenient<'de, D: Deserializer<'de>, T: Default + serde::de::DeserializeOwned>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

/// The database keeps a day not set as `null` or as empty text.
fn optional_text<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(lenient::<D, Option<String>>(d)?.filter(|s| !s.is_empty()))
}

/// Older apps wrote whole numbers as floats.
fn optional_minutes<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    Ok(Value::deserialize(d)?.as_f64().filter(|m| *m >= 0.0).map(|m| m as u32))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Check {
    pub id: String,
    pub title: String,
    pub done: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    #[serde(deserialize_with = "lenient")]
    pub title: String,
    #[serde(deserialize_with = "lenient")]
    pub checklist: Vec<Check>,
    #[serde(deserialize_with = "lenient")]
    pub tags: Vec<String>,
    #[serde(deserialize_with = "optional_text")]
    pub when: Option<String>,
    #[serde(deserialize_with = "optional_text")]
    pub deadline: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub priority: Option<Priority>,
    #[serde(deserialize_with = "lenient")]
    pub location: String,
    #[serde(deserialize_with = "optional_text")]
    pub project_id: Option<String>,
    #[serde(deserialize_with = "optional_text")]
    pub area_id: Option<String>,
    #[serde(deserialize_with = "optional_text")]
    pub heading_id: Option<String>,
    /// The to-do this one is a part of.
    #[serde(deserialize_with = "optional_text")]
    pub parent_id: Option<String>,
    /// Minutes after midnight on the day planned; none is all day.
    #[serde(deserialize_with = "optional_minutes")]
    pub start_minutes: Option<u32>,
    #[serde(deserialize_with = "optional_minutes")]
    pub duration_minutes: Option<u32>,
    #[serde(deserialize_with = "optional_text")]
    pub timezone: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub status: Status,
    #[serde(deserialize_with = "lenient")]
    pub created_at: f64,
    #[serde(deserialize_with = "lenient")]
    pub completed_at: Option<f64>,
    #[serde(deserialize_with = "lenient")]
    pub order: Option<f64>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Task {
    pub fn is_open(&self) -> bool {
        self.status == Status::Open
    }
    pub fn is_logged(&self) -> bool {
        matches!(self.status, Status::Completed | Status::Canceled)
    }
    pub fn is_trashed(&self) -> bool {
        self.status == Status::Trashed
    }
    /// The day it is planned for, when that is a day and not a bucket.
    pub fn day(&self) -> Option<&str> {
        self.when.as_deref().filter(|w| !matches!(*w, when::TODAY | when::EVENING | when::SOMEDAY))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    #[serde(deserialize_with = "lenient")]
    pub name: String,
    #[serde(deserialize_with = "lenient")]
    pub emoji: String,
    #[serde(deserialize_with = "lenient")]
    pub notes: String,
    #[serde(deserialize_with = "optional_text")]
    pub area_id: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub color: String,
    #[serde(deserialize_with = "optional_text")]
    pub when: Option<String>,
    #[serde(deserialize_with = "optional_text")]
    pub deadline: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub status: Status,
    #[serde(deserialize_with = "lenient")]
    pub created_at: f64,
    #[serde(deserialize_with = "lenient")]
    pub completed_at: Option<f64>,
    #[serde(deserialize_with = "lenient")]
    pub order: Option<f64>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Area {
    pub id: String,
    #[serde(deserialize_with = "lenient")]
    pub name: String,
    #[serde(deserialize_with = "lenient")]
    pub emoji: String,
    #[serde(deserialize_with = "lenient")]
    pub color: String,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// A section of a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Heading {
    pub id: String,
    #[serde(deserialize_with = "optional_text")]
    pub project_id: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub title: String,
    #[serde(deserialize_with = "lenient")]
    pub description: String,
    #[serde(deserialize_with = "lenient")]
    pub collapsed: bool,
    #[serde(deserialize_with = "lenient")]
    pub order: Option<f64>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// A saved search in the sidebar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CustomView {
    pub id: String,
    #[serde(deserialize_with = "lenient")]
    pub name: String,
    #[serde(deserialize_with = "lenient")]
    pub icon: String,
    #[serde(deserialize_with = "lenient")]
    pub color: String,
    #[serde(deserialize_with = "lenient")]
    pub query: crate::query::Query,
    #[serde(deserialize_with = "lenient")]
    pub order: Option<f64>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// Something the database keeps as a row of fields.
pub trait Entity: Clone + Serialize + serde::de::DeserializeOwned {
    /// Its name in the database and on the wire.
    const KIND: &'static str;
    fn id(&self) -> &str;
}

macro_rules! entity {
    ($($type:ty => $kind:literal),*) => {$(
        impl Entity for $type {
            const KIND: &'static str = $kind;
            fn id(&self) -> &str {
                &self.id
            }
        }
    )*};
}
entity!(Task => "task", Project => "project", Area => "area", Heading => "heading", CustomView => "customView");

/// Everything, as the window reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub areas: Vec<Area>,
    pub projects: Vec<Project>,
    pub headings: Vec<Heading>,
    pub tasks: Vec<Task>,
    pub views: Vec<CustomView>,
    pub tags: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_what_the_older_apps_wrote_and_keeps_what_it_does_not_know() {
        let stored = json!({"id": "t", "title": "A", "when": "", "deadline": null, "priority": 0, "startMinutes": 540.0, "order": 3.0, "someday2": {"x": 1}});
        let task: Task = serde_json::from_value(stored).unwrap();
        assert_eq!((task.when.as_deref(), task.deadline.as_deref(), task.priority, task.start_minutes), (None, None, None, Some(540)));
        assert_eq!(serde_json::to_value(&task).unwrap()["someday2"], json!({"x": 1}));
    }
}
