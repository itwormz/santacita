//! The work log kept between runs (Python `journal.jsonl`): every search saves the newest rows of its journal to
//! `<root>/data/journal/<profile>/<start>.jsonl`, and the Work tab shows the latest 250 rows of the profile
//! before the new search's own rows. Rows are public page facts (stage, status, office names), never data
//! of the applicant.
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{BufRead, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
};

const KEPT_SEARCHES: usize = 20;
const KEPT_ROWS: usize = 250;
const SEGMENT_BYTES: u64 = 512 * 1024;

fn directory(root: &Path, profile: &str) -> Option<PathBuf> {
    let safe = !profile.is_empty()
        && profile.len() <= 128
        && profile.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    safe.then(|| root.join("data/journal").join(profile))
}
fn files_newest_first(directory: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    files.sort();
    files.reverse();
    files
}

pub struct JournalLog {
    directory: PathBuf,
    path: PathBuf,
    saved: BTreeMap<u64, Value>,
    archived: BTreeMap<u64, Value>,
}
impl JournalLog {
    /// A search without any rows leaves existing history in place.
    pub fn open(root: &Path, profile: &str, started_ms: u64) -> Option<Self> {
        let directory = directory(root, profile)?;
        fs::create_dir_all(&directory).ok()?;
        let path = directory.join(format!("{started_ms:020}.jsonl"));
        Some(Self { directory, path, saved: BTreeMap::new(), archived: BTreeMap::new() })
    }

    /// The live journal can evict rows before the Work tab does. Keep both its updates and the recent evicted rows.
    pub fn record<T: Serialize>(&mut self, rows: &[T]) {
        let mut next = None;
        let mut active = BTreeMap::new();
        let mut changes = Vec::new();
        for row in rows {
            let Ok(value) = serde_json::to_value(row) else { continue };
            let Some(id) = value["id"].as_u64() else { continue };
            if self.archived.get(&id) != Some(&value) {
                let _ = writeln!(changes, "{value}");
            }
            active.insert(id, value.clone());
            let saved = next.as_ref().unwrap_or(&self.saved);
            if saved.get(&id) == Some(&value)
                || (saved.len() == KEPT_ROWS && saved.first_key_value().is_some_and(|(first, _)| id < *first))
            {
                continue;
            }
            insert_recent(next.get_or_insert_with(|| self.saved.clone()), value, KEPT_ROWS);
        }
        if crate::log_segments::append(&self.path.with_extension("events"), &changes, SEGMENT_BYTES).is_err() {
            return;
        }
        self.archived = active;
        let Some(next) = next else { return };
        if self.write_snapshot(&next).is_err() {
            return;
        }
        if self.saved.is_empty() {
            // An old search goes with its full journal: the `.events` file and its closed segments.
            for old in files_newest_first(&self.directory).into_iter().skip(KEPT_SEARCHES) {
                let events = old.with_extension("events");
                for segment in crate::log_segments::closed(&events) {
                    let _ = fs::remove_file(segment);
                }
                let _ = fs::remove_file(events);
                let _ = fs::remove_file(old);
            }
        }
        self.saved = next;
    }

    fn write_snapshot(&self, rows: &BTreeMap<u64, Value>) -> std::io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(&self.directory)?;
        let mut writer = BufWriter::new(file.as_file_mut());
        for row in rows.values() {
            writeln!(writer, "{row}")?;
        }
        writer.into_inner().map_err(|error| error.into_error())?;
        file.persist(&self.path).map_err(|error| error.error)?;
        Ok(())
    }
}

/// A full journal is kept separately from the rows loaded by the Work tab.
pub(crate) fn latest_archive(root: &Path) -> Vec<PathBuf> {
    let latest = fs::read_dir(root.join("data/journal")).into_iter().flatten().filter_map(Result::ok)
        .filter(|profile| profile.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|profile| fs::read_dir(profile.path()).ok())
        .flatten().filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "events"))
        .max_by(|a, b| a.file_name().cmp(&b.file_name()));
    let Some(path) = latest else { return Vec::new() };
    let mut files = crate::log_segments::closed(&path);
    files.push(path);
    files
}

fn insert_recent(rows: &mut BTreeMap<u64, Value>, row: Value, limit: usize) {
    if let Some(id) = row["id"].as_u64() {
        rows.insert(id, row);
        if rows.len() > limit {
            rows.pop_first();
        }
    }
}

/// The latest `limit` rows of the profile across its searches, oldest first. A row stored several times
/// (it changed) counts once, as its last version. Row ids are made unique across searches.
pub fn load_history(root: &Path, profile: &str, limit: usize) -> Vec<Value> {
    let Some(directory) = directory(root, profile) else { return Vec::new() };
    let mut history: Vec<Value> = Vec::new();
    for file in files_newest_first(&directory) {
        let Ok(stream) = File::open(&file) else { continue };
        // Ids restart at 1 in every search; the start (in seconds) keeps them unique and stable across searches.
        let seconds = file
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.parse::<u64>().ok())
            .map_or(0, |ms| ms / 1000);
        let mut rows = BTreeMap::new();
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            let Ok(row) = serde_json::from_str::<Value>(&line) else { continue };
            insert_recent(&mut rows, row, limit.saturating_sub(history.len()));
        }
        let mut older: Vec<Value> = rows
            .into_iter()
            .map(|(id, mut row)| {
                row["id"] = Value::from(seconds * 100_000 + id);
                row
            })
            .collect();
        older.append(&mut history);
        history = older;
        if history.len() >= limit {
            break;
        }
    }
    let excess = history.len().saturating_sub(limit);
    history.drain(..excess);
    history
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn journal_export_preserves_rows_evicted_from_the_work_view() {
        let root = tempfile::tempdir().unwrap();
        let mut log = JournalLog::open(root.path(), "p", 100).unwrap();
        for id in 1..=800 {
            log.record(&[serde_json::json!({"id": id, "description": "x".repeat(900)})]);
        }
        let files = latest_archive(root.path());
        assert!(files.len() > 1);
        let mut rows = Vec::new();
        for part in files {
            let input = File::open(&part).unwrap();
            let text = if part.extension().is_some_and(|ext| ext == "zip") {
                let mut archive = zip::ZipArchive::new(input).unwrap();
                let mut text = String::new();
                archive.by_index(0).unwrap().read_to_string(&mut text).unwrap();
                text
            } else {
                std::io::read_to_string(input).unwrap()
            };
            rows.extend(text.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()["id"].as_u64().unwrap()));
        }
        assert_eq!(rows, (1..=800).collect::<Vec<_>>());
        assert_eq!(load_history(root.path(), "p", 250).len(), 250);
    }
}
