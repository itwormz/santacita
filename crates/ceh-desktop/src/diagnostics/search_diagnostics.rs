use ceh_browser::{bidi::BidiConnection, passive, session_driver::{NativeStep, SessionDriver}};
use crate::session_timeline::{self, SessionHeader, SessionTimeline};
use ceh_core::profiles::ProfileDraft;
use ceh_services::diagnostics::ScriptArchive;
use serde_json::{Value, json};
use crate::diagnostic_capture::{CaptureState, capture_if_allowed};
use std::{collections::HashSet, path::{Path, PathBuf}};

/// Pages a session saves before it stops saving ordinary ones.
const PAGE_LIMIT: u32 = 512;
/// Booking and CAPTCHA pages are rare and the most useful: they keep this much room past the ordinary limit.
const BOOKING_PAGE_LIMIT: u32 = PAGE_LIMIT + 128;

/// Whether a page may still be saved: a booking page has room after the ordinary ones are used up.
fn page_room(index: u32, booking: bool) -> bool {
    index < if booking { BOOKING_PAGE_LIMIT } else { PAGE_LIMIT }
}

pub(crate) struct SearchDiagnostics {
    archive: ScriptArchive,
    session: String,
    directory: Option<PathBuf>,
    collector: Option<String>,
    enabled: bool,
    documents: HashSet<ceh_core::model::DocumentId>,
    index: u32,
    /// What the app did and saw, for reconstructing the history of a block (`timeline.jsonl`).
    timeline: SessionTimeline,
    /// The page last written to the timeline: a document is written again when its kind changes (it may
    /// be seen as `loading` first and as a block page a moment later).
    last_page: Option<(ceh_core::model::DocumentId, ceh_core::model::PageKind)>,
    blocked_documents: HashSet<ceh_core::model::DocumentId>,
    blocks: u32,
    header: SessionHeader,
    /// Page visibility and focus as last written, and when it was last read.
    window_state: Option<(String, bool)>,
    window_read: Option<std::time::Instant>,
    /// Booking pages already saved: the realm of the read and the moment.
    booking_pages: HashSet<(String, &'static str)>,
    /// Pages saved while the search is paused.
    paused_pages: PausedPages,
}

/// While the search is paused the person drives the browser and no step reads the page: it is looked at every
/// 1.5 s, and each new document is saved once.
#[derive(Default)]
struct PausedPages {
    read_at: Option<std::time::Instant>,
    saved: HashSet<String>,
}
impl PausedPages {
    fn due(&mut self, now: std::time::Instant) -> bool {
        if self.read_at.is_some_and(|at| now.saturating_duration_since(at) < std::time::Duration::from_millis(1500)) {
            return false;
        }
        self.read_at = Some(now);
        true
    }
    fn is_new(&self, realm: &str) -> bool {
        !self.saved.contains(realm)
    }
    fn saved(&mut self, realm: String) {
        self.saved.insert(realm);
    }
}

impl SearchDiagnostics {
    pub(crate) fn new(root: &Path, session: String, profile: &ProfileDraft, header: SessionHeader) -> Self {
        crate::session_report::with(|recorder| {
            recorder.set_context(session_timeline::header_row(&header), crate::session_report::settings_summary(profile));
        });
        let mut archive = ScriptArchive::new(&root.join("data/diagnostics"));
        archive.register_sensitive([
            profile.document_number.clone(), profile.full_name.clone(),
            profile.phone.clone(), profile.email.clone(),
        ]);
        Self { archive, session, directory: None, collector: None, enabled: false, documents: HashSet::new(), index: 0,
            timeline: SessionTimeline::new(None), last_page: None,
            blocked_documents: HashSet::new(), blocks: 0, header, window_state: None, window_read: None, booking_pages: HashSet::new(),
            paused_pages: PausedPages::default() }
    }

    pub(crate) fn set_enabled(
        &mut self,
        enabled: bool,
        connection: &mut BidiConnection,
        driver: &mut SessionDriver,
        context: &str,
    ) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        if !enabled {
            self.stop_collector(connection, driver);
            self.finish(driver);
            // Only now: `finish` writes the end row and the last commands.
            self.timeline = SessionTimeline::new(None);
            return;
        }
        let Ok(now) = crate::current_time() else { return };
        self.directory = self.archive.prepare_session(&self.session, 3, now.as_seconds() as f64, false).ok();
        if self.directory.is_none() {
            return;
        }
        self.timeline = SessionTimeline::new(self.directory.as_deref());
        // Commands collected while diagnostics were off are not history of this timeline.
        let _ = connection.take_command_log();
        self.session_start(connection, context);
        self.collector = connection.call("network.addDataCollector", json!({
            "dataTypes":["response"],"maxEncodedDataSize":passive::MAX_RESPONSE_BYTES,
            "collectorType":"blob","contexts":[context]
        })).ok().and_then(|result| result["collector"].as_str().map(str::to_owned));
        let _ = driver.set_passive_diagnostics(self.collector.is_some());
        // Python `icp-network.jsonl`: traffic to the appointment site, written next to the session snapshots.
        driver.set_network_journal(Some(Box::new(madrid_text)));
    }

    /// The connection to the browser broke: why (`BidiConnection::failure`), written with the commands up to the
    /// break, so the timeline shows them even when no further step follows. The cause and the command it broke on
    /// (its method, error and duration only) go to the app's events too, which a copied report carries.
    pub(crate) fn connection_lost(&self, root: &std::path::Path, cause: Option<&str>, connection: &mut BidiConnection, driver: &mut SessionDriver) {
        crate::app_events::record(root, "connection_lost", lost_connection_event(cause, connection.last_command()));
        if self.timeline.is_enabled() {
            self.flush_timeline(connection, driver);
            self.timeline.append("connection", json!({"cause": cause}));
        }
    }

    /// A new pass builds a new driver in the same browser: give it the collection that is already running.
    pub(crate) fn rebind(&mut self, driver: &mut SessionDriver) {
        if self.enabled && self.directory.is_some() {
            let _ = driver.set_passive_diagnostics(self.collector.is_some());
            driver.set_network_journal(Some(Box::new(madrid_text)));
        }
    }

    /// Session header, the page environment and the site's cookie names at the start of the session.
    fn session_start(&self, connection: &mut BidiConnection, context: &str) {
        if !self.timeline.is_enabled() {
            return;
        }
        self.timeline.append("session", session_timeline::header_row(&self.header));
        self.environment("start", connection, context);
        self.cookies("start", connection);
    }
    pub(crate) fn environment(&self, why: &str, connection: &mut BidiConnection, context: &str) {
        if self.timeline.is_enabled() {
            let environment = ceh_browser::evidence::read_environment(connection, context);
            self.timeline.append("environment", json!({"why": why, "environment": environment}));
        }
    }
    pub(crate) fn cookies(&self, why: &str, connection: &mut BidiConnection) {
        if self.timeline.is_enabled() {
            let cookies = ceh_browser::evidence::read_cookie_names(connection);
            self.timeline.append("cookies", json!({"why": why, "cookies": cookies}));
        }
    }
    /// One executed step: effects, the pause before it, receipts and how long the browser took.
    pub(crate) fn step(&self, row: serde_json::Value) {
        // The report memory is kept whether or not the diagnostics file is on.
        crate::session_report::with(|recorder| recorder.step(&session_timeline::madrid_text(None), row.clone()));
        self.timeline.append("step", row);
    }
    pub(crate) fn telegram_booking_stage(&self, stage: &'static str, started: std::time::Instant) {
        let elapsed = started.elapsed().as_millis();
        // Kept in the report memory whether or not the diagnostics file is on, as the steps are.
        crate::session_report::with(|recorder| recorder.booking_stage(&session_timeline::madrid_text(None), stage, elapsed));
        self.timeline.append("telegram_booking", json!({"stage":stage, "elapsed_ms":elapsed}));
    }

    /// The page during a Telegram booking, saved at the moments the app itself acts on it (a slot chosen, a code
    /// typed, the page read again): never on a timer, so the person's own input is never held. One file set per
    /// document and moment.
    pub(crate) fn booking_page(&mut self, connection: &mut BidiConnection, context: &str, moment: &'static str) {
        let Some(directory) = self.directory.clone().filter(|_| self.enabled && page_room(self.index, true)) else { return };
        let screenshot = console_capture_state() == CaptureState::Unlocked;
        let Some(page) = ceh_browser::evidence::read_page(connection, context, screenshot) else { return };
        let key = (page.realm.clone(), moment);
        if self.booking_pages.contains(&key) {
            return;
        }
        let Ok(now) = crate::current_time() else { return };
        let Ok(stem) = self.save_page(&directory, page, json!({"at": now, "page": "booking", "moment": moment})) else { return };
        self.booking_pages.insert(key);
        self.timeline.append("booking_page", json!({"file": stem, "moment": moment}));
    }

    /// While the search is paused (never during a booking handoff): each new page the person opens, saved once, as
    /// the search saves the pages it goes through itself. Read only, at most every 1.5 s.
    pub(crate) fn paused_page(&mut self, connection: &mut BidiConnection, context: &str) {
        let Some(directory) = self.directory.clone().filter(|_| self.enabled && page_room(self.index, false)) else { return };
        if !self.paused_pages.due(std::time::Instant::now()) {
            return;
        }
        let Some(realm) = ceh_browser::evidence::loaded_document(connection, context) else { return };
        if !self.paused_pages.is_new(&realm) {
            return;
        }
        let screenshot = console_capture_state() == CaptureState::Unlocked;
        let Some(page) = ceh_browser::evidence::read_page(connection, context, screenshot) else { return };
        // Another document started loading after the check: it is checked and saved once it has loaded.
        if page.realm != realm {
            return;
        }
        let Ok(now) = crate::current_time() else { return };
        // Marked saved only once its files are written, so a failed write is tried again.
        let Ok(stem) = self.save_page(&directory, page, json!({"at": now, "page": "paused"})) else { return };
        self.paused_pages.saved(realm);
        self.timeline.append("paused_page", json!({"file": stem}));
    }

    /// Write `NNNN.html`, the picture when the screen is unlocked, and `NNNN.json`; returns `NNNN`. The number is
    /// taken only when the page and its metadata are written (a missing picture is not a failure).
    fn save_page(
        &mut self, directory: &Path, page: ceh_browser::evidence::PageEvidence, metadata: serde_json::Value,
    ) -> std::io::Result<String> {
        let stem = format!("{:04}", self.index + 1);
        std::fs::write(directory.join(format!("{stem}.html")), page.html)?;
        if let Some(image) = page.image.filter(|_| console_capture_state() == CaptureState::Unlocked) {
            let _ = std::fs::write(directory.join(format!("{stem}.png")), image);
        }
        std::fs::write(directory.join(format!("{stem}.json")), metadata.to_string())?;
        self.index += 1;
        Ok(stem)
    }

    /// Persist events already received during handoff. No browser command or page capture is needed.
    pub(crate) fn flush_handoff_network(&self, connection: &mut BidiConnection, driver: &mut SessionDriver) {
        let events = connection.take_events();
        let Some(directory) = self.directory.as_ref().filter(|_| self.enabled) else { return };
        for event in events {
            let _ = driver.ingest(&event);
        }
        append_network_rows(&directory.join("icp-network.jsonl"), driver.take_network_rows());
    }

    /// Commands sent to the browser and header/cookie-name rows of the site's traffic since the last call.
    pub(crate) fn flush_timeline(&self, connection: &mut BidiConnection, driver: &mut SessionDriver) {
        if !self.timeline.is_enabled() {
            return;
        }
        for raw in connection.take_command_log() {
            if let Some(row) = session_timeline::command_row(&raw) {
                self.timeline.append_row(row);
            }
        }
        for mut row in driver.take_network_meta() {
            if let Some(object) = row.as_object_mut() {
                object.insert("kind".into(), json!("net_meta"));
                let at = object.get("time").cloned().unwrap_or(json!(null));
                object.insert("t".into(), at);
                self.timeline.append_row(row);
            }
        }
    }
    /// Whether the page is visible and focused, read every 1.5 s while diagnostics are on and written when it
    /// changes: a page left in the background is the first thing to look at after a block.
    pub(crate) fn window_state(&mut self, connection: &mut BidiConnection, context: &str) {
        if !self.timeline.is_enabled() || self.window_read.is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(1500)) {
            return;
        }
        self.window_read = Some(std::time::Instant::now());
        let Ok(result) = connection.call("script.evaluate", json!({"expression":"document.visibilityState+','+document.hasFocus()","target":{"context":context,"sandbox":"ceh"},"awaitPromise":false})) else { return };
        let Some((visibility, focused)) = result["result"]["value"].as_str().and_then(|v| v.split_once(',')) else { return };
        let now = (visibility.to_owned(), focused == "true");
        if let Some(row) = session_timeline::visibility_change(self.window_state.as_ref().map(|(v, f)| (v.as_str(), *f)), (&now.0, now.1)) {
            self.timeline.append("window", row);
        }
        self.window_state = Some(now);
    }
    /// A block or rate-limit page: marker name, screenshot, environment and cookie names at that moment.
    fn record_block(&mut self, step: &NativeStep, connection: &mut BidiConnection, context: &str) {
        let observation = &step.update().observation;
        self.blocks += 1;
        let screenshot = match capture_if_allowed(console_capture_state, || step.block_image(connection)) {
            Ok(image) => {
                let name = format!("block-{}.png", self.blocks);
                match self.directory.as_ref().map(|d| std::fs::write(d.join(&name), image)) {
                    Some(Ok(())) => name,
                    _ => "write_failed".to_owned(),
                }
            }
            Err(reason) => reason.to_owned(),
        };
        self.timeline.append("block", session_timeline::block_row(observation.kind, observation.method, step.block_marker(), &screenshot));
        self.environment("block", connection, context);
        self.cookies("block", connection);
    }

    pub(crate) fn stop_collector(&mut self, connection: &mut BidiConnection, driver: &mut SessionDriver) {
        let _ = driver.set_passive_diagnostics(false);
        if let Some(collector) = self.collector.take() {
            let _ = connection.call("network.removeDataCollector", json!({"collector":collector}));
        }
    }

    /// Write the rows still queued and stop the traffic journal (disabled, or the search ends): the last
    /// requests before a stop or an error are often the ones that matter.
    pub(crate) fn finish(&mut self, driver: &mut SessionDriver) {
        if let Some(directory) = &self.directory {
            append_network_rows(&directory.join("icp-network.jsonl"), driver.take_network_rows());
        }
        self.timeline.append("end", json!({}));
        driver.set_network_journal(None);
    }

    pub(crate) fn observe(&mut self, step: &NativeStep, connection: &mut BidiConnection, driver: &mut SessionDriver) {
        let Some(directory) = self.directory.clone().filter(|_| self.enabled) else { return };
        let Ok(now) = crate::current_time() else { return };
        append_network_rows(&directory.join("icp-network.jsonl"), driver.take_network_rows());
        self.flush_timeline(connection, driver);
        let observation = &step.update().observation;
        let page = (observation.document.clone(), observation.kind);
        if self.last_page.as_ref() != Some(&page) {
            self.last_page = Some(page);
            self.timeline.append("page", session_timeline::page_row(observation.kind, observation.method, &observation.document));
        }
        if self.blocks < 16
            && matches!(observation.kind, ceh_core::model::PageKind::Blocked | ceh_core::model::PageKind::RateLimited)
            && self.blocked_documents.insert(observation.document.clone())
        {
            let context = step.context().unwrap_or_default().to_owned();
            self.record_block(step, connection, &context);
        }
        let batch = driver.take_diagnostic_responses();
        if batch.overflowed {
            self.stop_collector(connection, driver);
            return;
        }
        if let Some(collector) = &self.collector {
            for response in batch.responses {
                if response.kind() != passive::ResponseKind::Script {
                    let _ = connection.call("network.disownData", json!({
                        "request":response.request(),"dataType":"response","collector":collector
                    }));
                    continue;
                }
                if let Ok(body) = passive::read_response(connection, collector, &response) {
                    let _ = self.archive.save_script(&directory, response.url(), body.as_bytes(), response.status(), response.mime(), now.as_seconds() as f64);
                }
            }
        }
        let observation = &step.update().observation;
        let booking = matches!(observation.kind, ceh_core::model::PageKind::Booking | ceh_core::model::PageKind::Captcha);
        if !page_room(self.index, booking) || !self.documents.insert(observation.document.clone()) {
            return;
        }
        let screenshot = console_capture_state() == CaptureState::Unlocked;
        let Some(page) = step.diagnostic_page(connection, screenshot) else {
            self.documents.remove(&observation.document);
            return;
        };
        self.index += 1;
        let stem = format!("{:04}", self.index);
        let _ = std::fs::write(directory.join(format!("{stem}.html")), page.html);
        if let Some(image) = page.image.filter(|_| console_capture_state() == CaptureState::Unlocked) {
            let _ = std::fs::write(directory.join(format!("{stem}.png")), image);
        }
        let metadata = json!({
            "at": now, "page": observation.kind, "method": observation.method,
            "operation_code": observation.operation_code,
        });
        let _ = std::fs::write(directory.join(format!("{stem}.json")), metadata.to_string());
    }
}

pub(crate) use crate::session_timeline::madrid_text;

/// Whether this screen may be captured now: only a confirmed unlocked console session (macOS); unknown elsewhere.
#[cfg(target_os = "macos")]
pub(crate) fn console_capture_state() -> CaptureState {
    use core_foundation::{
        base::{CFType, TCFType},
        boolean::CFBoolean,
        dictionary::CFDictionary,
        string::CFString,
    };
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGSessionCopyCurrentDictionary() -> core_foundation::dictionary::CFDictionaryRef;
    }
    // Core Graphics returns an owned dictionary for the caller's GUI session.
    let raw = unsafe { CGSessionCopyCurrentDictionary() };
    if raw.is_null() { return CaptureState::Unavailable; }
    let info = unsafe { CFDictionary::<CFString, CFType>::wrap_under_create_rule(raw) };
    let boolean = |key: &str| info.find(CFString::new(key)).and_then(|value| value.downcast::<CFBoolean>()).map(bool::from);
    match (boolean("kCGSSessionOnConsoleKey"), boolean("CGSSessionScreenIsLocked")) {
        // An unlocked macOS session normally omits CGSSessionScreenIsLocked.
        (Some(true), None | Some(false)) => CaptureState::Unlocked,
        (Some(false), _) | (_, Some(true)) => CaptureState::Locked,
        _ => CaptureState::Unavailable,
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn console_capture_state() -> CaptureState {
    CaptureState::Unavailable
}

/// Append rows as JSON lines; the file is private to the user, like the rest of the diagnostics.
pub(crate) fn append_network_rows(path: &Path, rows: Vec<serde_json::Value>) {
    session_timeline::append_diagnostic_rows(path, &rows, session_timeline::DIAGNOSTIC_FILE_LIMIT);
}

/// The app event of a broken connection: the cause and the method, error code and duration of the last command; never
/// its sanitized summary, which belongs to the timeline only.
fn lost_connection_event(cause: Option<&str>, last: Option<&Value>) -> Value {
    let command = last.map(|row| json!({"method": row["method"], "error": row["error"], "duration_ms": row["duration_ms"]}));
    json!({"cause": cause, "command": command})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_broken_connection_reaches_the_app_events_with_its_last_command_but_not_its_summary() {
        let row = json!({"t_ms": 1, "method": "input.performActions", "summary": {"context": "page-1"}, "ok": false,
            "duration_ms": 5014, "error": "timeout"});
        assert_eq!(lost_connection_event(Some("timeout"), Some(&row)), json!({"cause": "timeout",
            "command": {"method": "input.performActions", "error": "timeout", "duration_ms": 5014}}));
        assert_eq!(lost_connection_event(Some("send_closed"), None), json!({"cause": "send_closed", "command": null}));
    }
    #[test]
    fn a_booking_page_is_saved_after_the_ordinary_pages_are_used_up() {
        assert!(page_room(511, false) && !page_room(512, false), "ordinary pages stop at 512");
        assert!(page_room(512, true) && page_room(639, true), "a booking page still has room");
        assert!(!page_room(640, true), "booking pages stop too");
    }
    #[test]
    fn rotation_keeps_every_diagnostic_row_including_the_tail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trace.jsonl");
        let row = json!({"event": "request", "details": "x".repeat(90)});
        let limit = 512;
        for _ in 0..2_000 {
            session_timeline::append_diagnostic_rows(&path, [&row], limit);
        }
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.len() <= limit as usize);
        let mut count = text.lines().count();
        let segments = crate::log_segments::closed(&path);
        assert!(segments.len() > 1);
        for segment in segments {
            use std::io::Read;
            let file = std::fs::File::open(segment).unwrap();
            let mut archive = zip::ZipArchive::new(file).unwrap();
            let mut contents = String::new();
            archive.by_index(0).unwrap().read_to_string(&mut contents).unwrap();
            assert!(contents.len() <= limit as usize);
            count += contents.lines().count();
        }
        assert_eq!(count, 2_000);
    }

    #[test]
    fn a_paused_page_is_looked_at_every_one_and_a_half_seconds_and_saved_once() {
        let mut pages = PausedPages::default();
        let start = std::time::Instant::now();
        assert!(pages.due(start));
        assert!(!pages.due(start + std::time::Duration::from_millis(1499)));
        assert!(pages.due(start + std::time::Duration::from_millis(1500)));
        assert!(pages.is_new("realm-a"));
        pages.saved("realm-a".into());
        assert!(!pages.is_new("realm-a"), "the same document is not saved again");
        assert!(pages.is_new("realm-b"), "a new document is");
    }
    #[test]
    fn network_rows_are_appended_as_private_json_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("icp-network.jsonl");
        append_network_rows(&path, vec![]);
        assert!(!path.exists(), "no file for no rows");
        append_network_rows(&path, vec![json!({"event":"request"}), json!({"event":"response","status":429})]);
        append_network_rows(&path, vec![json!({"event":"failed"})]);
        let lines: Vec<_> = std::fs::read_to_string(&path).unwrap().lines().map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()).collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1]["status"], 429);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);
    }
}
