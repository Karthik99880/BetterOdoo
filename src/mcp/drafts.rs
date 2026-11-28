use crate::{odoo::WorkItem, settings};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::sync::{
    Mutex, MutexGuard, OnceLock,
    atomic::{AtomicBool, Ordering::SeqCst},
};

const FILE: &str = "agent-drafts.json";
const MAX_PROPOSALS: usize = 50;
const MAX_ITEMS: usize = 50;

#[derive(Clone)]
pub struct Proposal {
    pub id: u64,
    pub parent: i64,
    pub parent_name: String,
    pub note: String,
    pub items: Vec<WorkItem>,
}

static INBOX: OnceLock<Mutex<Vec<Proposal>>> = OnceLock::new();
static CHANGED: AtomicBool = AtomicBool::new(false);

fn inbox() -> MutexGuard<'static, Vec<Proposal>> {
    INBOX
        .get_or_init(|| Mutex::new(if cfg!(test) { Vec::new() } else { load() }))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn load() -> Vec<Proposal> {
    let rows: Value = settings::read(FILE)
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    rows.as_array()
        .map(|rows| rows.iter().filter_map(from_json).collect())
        .unwrap_or_default()
}

fn from_json(v: &Value) -> Option<Proposal> {
    let items = v["items"]
        .as_array()?
        .iter()
        .map(|i| {
            Some(WorkItem {
                name: i["name"].as_str()?.to_string(),
                hours: i["hours"].as_f64()?,
                date: i["date"].as_str()?.to_string(),
                done: i["done"].as_bool()?,
                user_ids: i["user_ids"]
                    .as_array()
                    .map(|ids| ids.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Proposal {
        id: v["id"].as_u64()?,
        parent: v["parent"].as_i64()?,
        parent_name: v["parent_name"].as_str()?.to_string(),
        note: v["note"].as_str()?.to_string(),
        items,
    })
}

fn save(rows: &[Proposal]) {
    CHANGED.store(true, SeqCst);
    if cfg!(test) {
        return;
    }
    let rows: Vec<Value> = rows
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "parent": p.parent,
                "parent_name": p.parent_name,
                "note": p.note,
                "items": p.items.iter().map(|i| json!({
                    "name": i.name, "hours": i.hours, "date": i.date, "done": i.done,
                    "user_ids": i.user_ids,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    settings::write(FILE, &Value::Array(rows).to_string(), false);
}

fn clip(text: &str, max: usize) -> String {
    text.trim().chars().take(max).collect()
}

/// Queues sub-tasks an agent suggests for the user to review; nothing reaches Odoo yet.
pub fn add(parent: i64, parent_name: &str, note: &str, items: Vec<WorkItem>) -> Result<u64> {
    if items.is_empty() || items.len() > MAX_ITEMS {
        bail!("Suggest between 1 and {MAX_ITEMS} sub-tasks at a time.");
    }
    let mut rows = inbox();
    if rows.len() >= MAX_PROPOSALS {
        bail!("Too many suggestions are waiting. Ask the user to review or discard some first.");
    }
    let id = rows.iter().map(|p| p.id).max().unwrap_or(0) + 1;
    let items = items
        .into_iter()
        .map(|i| WorkItem {
            name: clip(&i.name, 200),
            ..i
        })
        .collect();
    rows.push(Proposal {
        id,
        parent,
        parent_name: clip(parent_name, 200),
        note: clip(note, 500),
        items,
    });
    save(&rows);
    Ok(id)
}

pub fn for_task(parent: i64) -> Vec<Proposal> {
    inbox()
        .iter()
        .filter(|p| p.parent == parent)
        .cloned()
        .collect()
}

pub fn count() -> usize {
    inbox().len()
}

/// The task with the oldest waiting suggestion.
pub fn first_parent() -> Option<i64> {
    inbox().first().map(|p| p.parent)
}

pub fn discard(id: u64) {
    let mut rows = inbox();
    rows.retain(|p| p.id != id);
    save(&rows);
}

pub fn clear() {
    let mut rows = inbox();
    rows.clear();
    save(&rows);
}

/// True once after the inbox changed, so the window can redraw.
pub fn take_changed() -> bool {
    CHANGED.swap(false, SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str) -> WorkItem {
        WorkItem {
            name: name.into(),
            hours: 1.5,
            date: "2026-11-28".into(),
            done: false,
            user_ids: Vec::new(),
        }
    }

    #[test]
    fn queues_reviews_and_discards() {
        clear();
        take_changed();
        let a = add(7, "Parent", "why", vec![item("one"), item("two")]).unwrap();
        let b = add(9, "Other", "", vec![item("x")]).unwrap();
        assert_ne!(a, b);
        assert!(take_changed());
        assert_eq!(count(), 2);
        assert_eq!(first_parent(), Some(7));
        let mine = for_task(7);
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].items.len(), 2);
        assert_eq!(mine[0].note, "why");
        discard(a);
        assert_eq!(for_task(7).len(), 0);
        assert_eq!(first_parent(), Some(9));
        clear();
        assert_eq!(count(), 0);
    }

    #[test]
    fn rejects_empty_and_oversized_batches() {
        assert!(add(1, "p", "", vec![]).is_err());
        assert!(add(1, "p", "", (0..51).map(|i| item(&i.to_string())).collect()).is_err());
    }

    #[test]
    fn round_trips_through_json() {
        let p = from_json(&json!({
            "id": 3, "parent": 5, "parent_name": "P", "note": "n",
            "items": [{"name": "a", "hours": 0.5, "date": "2026-11-28", "done": true}],
        }))
        .unwrap();
        assert_eq!((p.id, p.parent, p.items[0].done), (3, 5, true));
        assert!(from_json(&json!({"id": 1})).is_none());
    }
}
