//! Search and saved views: one set of rules for both.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::dates::{Now, clock};
use crate::lists::by_order;
use crate::model::{State, Task, when};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Query {
    /// Looked for in the titles, loosely (`bymi` finds "Buy milk").
    pub text: String,
    pub scope: Scope,
    /// Every condition, or any one of them.
    #[serde(rename = "match")]
    pub matching: Match,
    pub conditions: Vec<Condition>,
    pub include_completed: bool,
    pub include_trashed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scope {
    /// `all`, `area` or `project`.
    #[serde(rename = "type")]
    pub kind: String,
    pub id: Option<String>,
}

impl Default for Scope {
    fn default() -> Self {
        Scope { kind: "all".into(), id: None }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Match {
    #[default]
    All,
    Any,
}

/// One rule: `priority is [high]`, `deadline before 2027-01-01`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Condition {
    pub field: String,
    pub op: String,
    pub value: Value,
}

/// What a condition's value is, so the builder knows what to ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    Nothing,
    Tags,
    Priorities,
    WhenState,
    Date,
    DateRange,
    Time,
    TimeRange,
    Minutes,
    MinutesRange,
}

pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    /// Key, words, and what it takes.
    pub ops: &'static [(&'static str, &'static str, Takes)],
}

/// What can be asked, in the order the builder offers it.
pub const FIELDS: &[Field] = &[
    Field { key: "label", label: "Label", ops: &[("hasAny", "is any of", Takes::Tags), ("hasAll", "has all of", Takes::Tags), ("notHas", "has none of", Takes::Tags), ("none", "is untagged", Takes::Nothing)] },
    Field { key: "priority", label: "Priority", ops: &[("is", "is any of", Takes::Priorities), ("isNot", "is not", Takes::Priorities), ("none", "is unset", Takes::Nothing)] },
    Field { key: "when", label: "Date", ops: &[("state", "is", Takes::WhenState), ("on", "on", Takes::Date), ("before", "before", Takes::Date), ("after", "after", Takes::Date), ("between", "between", Takes::DateRange)] },
    Field {
        key: "deadline",
        label: "Deadline",
        ops: &[("exists", "is set", Takes::Nothing), ("none", "is not set", Takes::Nothing), ("overdue", "is overdue", Takes::Nothing), ("on", "on", Takes::Date), ("before", "before", Takes::Date), ("after", "after", Takes::Date), ("between", "between", Takes::DateRange)],
    },
    Field { key: "time", label: "Time", ops: &[("exists", "is time-blocked", Takes::Nothing), ("none", "is all-day", Takes::Nothing), ("before", "starts before", Takes::Time), ("after", "starts after", Takes::Time), ("between", "starts between", Takes::TimeRange)] },
    Field { key: "duration", label: "Duration", ops: &[("exists", "is set", Takes::Nothing), ("none", "is not set", Takes::Nothing), ("lt", "shorter than", Takes::Minutes), ("gt", "longer than", Takes::Minutes), ("between", "between", Takes::MinutesRange)] },
];

pub const WHEN_STATES: &[(&str, &str)] = &[("unscheduled", "No date"), ("today", "Today"), ("evening", "This Evening"), ("someday", "Someday"), ("scheduled", "A specific date"), ("overdue", "Overdue")];

/// How well `needle` fits `title`; none when it does not. Every word must be
/// there, its letters in order; whole runs, word starts and early places
/// score higher.
pub fn score(needle: &str, title: &str) -> Option<f64> {
    let title: Vec<char> = title.to_lowercase().chars().collect();
    needle.to_lowercase().split_whitespace().map(|word| word_score(&word.chars().collect::<Vec<_>>(), &title)).sum()
}

fn word_score(word: &[char], text: &[char]) -> Option<f64> {
    let (mut matched, mut streak, mut score, mut first) = (0, 0, 0.0, None);
    for (i, c) in text.iter().enumerate() {
        if matched == word.len() {
            break;
        }
        if *c == word[matched] {
            first.get_or_insert(i);
            streak += 1;
            score += f64::from(1 + streak);
            if i == 0 || text[i - 1] == ' ' {
                score += 4.0;
            }
            matched += 1;
        } else {
            streak = 0;
        }
    }
    if matched < word.len() {
        return None;
    }
    if text.windows(word.len()).any(|run| run == word) {
        score += 8.0;
    }
    Some(score - first.unwrap_or(0) as f64 * 0.1)
}

impl Condition {
    fn texts(&self) -> Vec<&str> {
        match &self.value {
            Value::Array(items) => items.iter().filter_map(Value::as_str).collect(),
            Value::String(s) => vec![s],
            _ => Vec::new(),
        }
    }

    /// `on`, `before`, `after` and `between` for a day.
    fn day(&self, day: &str) -> bool {
        let one = self.value.as_str().unwrap_or("");
        match self.op.as_str() {
            "on" => day == one,
            "before" => day < one,
            "after" => day > one,
            "between" => matches!(self.texts()[..], [from, to] if from <= day && day <= to),
            _ => true,
        }
    }

    fn minutes(&self, minutes: Option<u32>) -> bool {
        match (self.op.as_str(), minutes) {
            ("exists", m) => m.is_some(),
            ("none", m) => m.is_none(),
            (_, None) => false,
            (op, Some(m)) => {
                let (m, one) = (f64::from(m), self.value.as_f64().unwrap_or(f64::NAN));
                match op {
                    "before" | "lt" => m < one,
                    "after" | "gt" => m > one,
                    "between" => {
                        let ends: Vec<f64> = self.value.as_array().into_iter().flatten().filter_map(Value::as_f64).collect();
                        matches!(ends[..], [from, to] if from <= m && m <= to)
                    }
                    _ => true,
                }
            }
        }
    }

    pub fn holds(&self, task: &Task, now: &Now) -> bool {
        let has = |tag: &&str| task.tags.iter().any(|t| t == tag);
        match (self.field.as_str(), self.op.as_str()) {
            ("label", "none") => task.tags.is_empty(),
            ("label", "hasAny") => self.texts().iter().any(has),
            ("label", "hasAll") => self.texts().iter().all(has),
            ("label", "notHas") => !self.texts().iter().any(has),
            ("priority", "none") => task.priority.is_none(),
            ("priority", "is") => task.priority.is_some_and(|p| self.texts().contains(&p.key())),
            ("priority", "isNot") => !task.priority.is_some_and(|p| self.texts().contains(&p.key())),
            ("when", "state") => match self.value.as_str().unwrap_or("") {
                "unscheduled" => task.when.is_none(),
                bucket @ (when::TODAY | when::EVENING | when::SOMEDAY) => task.when.as_deref() == Some(bucket),
                "scheduled" => task.day().is_some(),
                "overdue" => task.day().is_some_and(|d| now.is_past(d)),
                _ => true,
            },
            ("when", _) => task.day().is_some_and(|d| self.day(d)),
            ("deadline", "exists") => task.deadline.is_some(),
            ("deadline", "none") => task.deadline.is_none(),
            ("deadline", "overdue") => task.deadline.as_deref().is_some_and(|d| now.is_past(d)),
            ("deadline", _) => task.deadline.as_deref().is_some_and(|d| self.day(d)),
            ("time", _) => self.minutes(task.start_minutes),
            ("duration", _) => self.minutes(task.duration_minutes),
            _ => true,
        }
    }

    fn describe(&self) -> String {
        let Some(field) = FIELDS.iter().find(|f| f.key == self.field) else {
            return String::new();
        };
        let (_, words, takes) = field.ops.iter().find(|(key, ..)| *key == self.op).copied().unwrap_or(("", "", Takes::Nothing));
        let numbers = || self.value.as_array().into_iter().flatten().filter_map(Value::as_f64).map(|n| n as u32).collect::<Vec<_>>();
        let one = || self.value.as_f64().map(|n| n as u32);
        let value = match takes {
            Takes::Nothing => String::new(),
            Takes::Tags | Takes::Priorities => self.texts().join(", "),
            Takes::WhenState => WHEN_STATES.iter().find(|(key, _)| Some(*key) == self.value.as_str()).map_or_else(String::new, |(_, words)| words.to_lowercase()),
            Takes::Date => self.value.as_str().unwrap_or("").into(),
            Takes::DateRange => self.texts().join(" – "),
            Takes::Time => one().map(clock).unwrap_or_default(),
            Takes::TimeRange => numbers().into_iter().map(clock).collect::<Vec<_>>().join("–"),
            Takes::Minutes => one().map(|m| format!("{m} min")).unwrap_or_default(),
            Takes::MinutesRange => matches!(numbers()[..], [_, _]).then(|| format!("{}–{} min", numbers()[0], numbers()[1])).unwrap_or_default(),
        };
        format!("{} {words} {value}", field.label).trim_end().to_string()
    }
}

impl Query {
    fn active(&self) -> impl Iterator<Item = &Condition> {
        self.conditions.iter().filter(|c| !c.field.is_empty() && !c.op.is_empty())
    }

    /// Nothing asked yet.
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.active().next().is_none()
    }

    fn in_scope(&self, task: &Task, state: &State) -> bool {
        let Some(id) = self.scope.id.as_deref() else {
            return true;
        };
        match self.scope.kind.as_str() {
            "project" => task.project_id.as_deref() == Some(id),
            // An area is what is filed in it and in its projects.
            "area" => task.area_id.as_deref() == Some(id) || task.project_id.as_deref().is_some_and(|p| state.projects.iter().any(|project| project.id == p && project.area_id.as_deref() == Some(id))),
            _ => true,
        }
    }

    /// The best fits first when there is text; by day and then by hand
    /// otherwise.
    pub fn run<'a>(&self, state: &'a State, now: &Now) -> Vec<&'a Task> {
        let conditions: Vec<&Condition> = self.active().collect();
        let mut found: Vec<(&Task, f64)> = state
            .tasks
            .iter()
            .filter(|t| if t.is_trashed() { self.include_trashed } else { self.include_completed || !t.is_logged() })
            .filter(|t| self.in_scope(t, state))
            .filter(|t| match self.matching {
                Match::All => conditions.iter().all(|c| c.holds(t, now)),
                Match::Any => conditions.is_empty() || conditions.iter().any(|c| c.holds(t, now)),
            })
            .filter_map(|t| Some((t, score(&self.text, &t.title)?)))
            .collect();
        if self.text.trim().is_empty() {
            // A day before none.
            found.sort_by(|(a, _), (b, _)| (a.day().is_none(), a.day()).cmp(&(b.day().is_none(), b.day())).then_with(|| by_order(a, b)));
        } else {
            found.sort_by(|(_, a), (_, b)| b.total_cmp(a));
        }
        found.into_iter().map(|(task, _)| task).collect()
    }

    /// The query in words, under a saved view's name.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if !self.text.trim().is_empty() {
            parts.push(format!("“{}”", self.text.trim()));
        }
        parts.extend(self.active().map(Condition::describe));
        match (parts.is_empty(), self.matching) {
            (true, _) => "All to-dos".into(),
            (_, Match::Any) => parts.join(" or "),
            (_, Match::All) => parts.join(" · "),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Priority, Project};
    use serde_json::json;

    #[test]
    fn finds_by_letters_in_order_and_ranks_the_closer_fit_first() {
        assert!(score("bymi", "Buy milk").is_some());
        assert!(score("milk buy", "Buy milk").is_some());
        assert!(score("kb", "Buy milk").is_none());
        assert!(score("milk", "Buy milk") > score("milk", "Meet in a leek shop"));
        assert_eq!(score("  ", "anything"), Some(0.0));
    }

    #[test]
    fn a_saved_view_from_the_older_app_runs() {
        let now = Now { today: "2026-12-26".into(), minutes: 0 };
        let task = |id: &str| Task { id: id.into(), title: id.into(), ..Task::default() };
        let state = State {
            projects: vec![Project { id: "p".into(), area_id: Some("a".into()), ..Project::default() }],
            tasks: vec![
                Task { priority: Some(Priority::High), project_id: Some("p".into()), ..task("in") },
                Task { priority: Some(Priority::High), ..task("elsewhere") },
                Task { tags: vec!["Errand".into()], when: Some("2026-12-01".into()), ..task("missed") },
            ],
            ..State::default()
        };
        let run = |query: Value| serde_json::from_value::<Query>(query).unwrap().run(&state, &now).iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        assert_eq!(run(json!({"scope": {"type": "area", "id": "a"}, "conditions": [{"field": "priority", "op": "is", "value": ["high"]}]})), ["in"]);
        assert_eq!(run(json!({"match": "any", "conditions": [{"field": "priority", "op": "is", "value": ["low"]}, {"field": "when", "op": "state", "value": "overdue"}]})), ["missed"]);
        assert_eq!(run(json!({"conditions": [{"field": "when", "op": "between", "value": ["2026-11-30", "2026-12-02"]}, {"field": "label", "op": "hasAny", "value": ["Errand"]}]})), ["missed"]);
        let words: Query = serde_json::from_value(json!({"text": "x", "conditions": [{"field": "time", "op": "between", "value": [540, 600]}]})).unwrap();
        assert_eq!(words.describe(), "“x” · Time starts between 9:00 AM–10:00 AM");
    }
}
