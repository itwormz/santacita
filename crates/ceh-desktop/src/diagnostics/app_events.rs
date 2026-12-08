//! What the app itself did, for the report a person copies: the app started, a profile was saved (the names of the
//! settings that changed, never their values), a search started, was refused, failed or stopped. Fixed names, a
//! browser family and error codes only; the newest file and one older one are kept.
use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

const LIMIT: u64 = 128 * 1024;
static WRITE: Mutex<()> = Mutex::new(());

fn path(root: &Path) -> PathBuf {
    root.join("data/diagnostics/app-events.jsonl")
}
fn older(root: &Path) -> PathBuf {
    root.join("data/diagnostics/app-events.1.jsonl")
}

/// Add one event. `fields` is an object of fixed names, codes and counts; a failure to write is not an error.
pub fn record(root: &Path, kind: &str, mut fields: Value) {
    let time = json!(crate::session_timeline::madrid_text(None));
    let kind = json!(kind);
    match fields.as_object_mut() {
        // The caller's own object becomes the row: the time and the kind are inserted into it.
        Some(row) => {
            row.insert("t".into(), time);
            row.insert("kind".into(), kind);
        }
        // Not an object: the row carries only the time and the kind.
        None => fields = json!({"t": time, "kind": kind}),
    }
    let Ok(_guard) = WRITE.lock() else { return };
    let file = path(root);
    if let Some(parent) = file.parent()
        && fs::create_dir_all(parent).is_err()
    {
        return;
    }
    if file.metadata().is_ok_and(|m| m.len() > LIMIT) {
        let _ = fs::rename(&file, older(root));
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    if let Ok(mut out) = options.open(&file) {
        let _ = writeln!(out, "{fields}");
    }
}

/// The newest `limit` events, oldest first.
pub fn recent(root: &Path, limit: usize) -> Vec<Value> {
    // Both files are read under the writer's lock, so a rotation cannot move events between the two reads.
    let _guard = WRITE.lock();
    let mut rows = Vec::new();
    for file in [older(root), path(root)] {
        if let Ok(file) = fs::File::open(file) {
            rows.extend(BufReader::new(file).lines().map_while(Result::ok).filter_map(|line| serde_json::from_str(&line).ok()));
        }
    }
    let skip = rows.len().saturating_sub(limit);
    rows.into_iter().skip(skip).collect()
}

/// The names of the settings that differ between two saved forms of a profile (top-level keys only).
pub fn changed_fields(before: &Value, after: &Value) -> Vec<String> {
    let empty = serde_json::Map::new();
    let before = before.as_object().unwrap_or(&empty);
    let after = after.as_object().unwrap_or(&empty);
    let mut names: Vec<String> = before
        .keys()
        .chain(after.keys())
        .filter(|key| before.get(*key) != after.get(*key))
        .cloned()
        .collect();
    names.sort();
    names.dedup();
    names
}
