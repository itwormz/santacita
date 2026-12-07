//! The report a person copies is built at that moment: this app's version, what the search is doing and the app's
//! own recent events, never a report some earlier run saved, and never a value the person typed.
use ceh_desktop::{app_events, startup_report};
use serde_json::json;

#[test]
fn events_are_kept_in_order_and_only_the_newest_are_read() {
    let root = tempfile::tempdir().unwrap();
    for n in 0..5 {
        app_events::record(root.path(), "search_start", json!({"result": format!("code_{n}")}));
    }
    let recent = app_events::recent(root.path(), 3);
    let results: Vec<_> = recent.iter().map(|row| row["result"].as_str().unwrap()).collect();
    assert_eq!(results, ["code_2", "code_3", "code_4"]);
    assert!(recent.iter().all(|row| row["kind"] == "search_start" && row["t"].is_string()));
}

#[test]
fn a_profile_save_names_the_changed_settings_and_not_their_values() {
    let before = json!({"browser": "chrome", "full_name": "ANA", "province": "Zamora"});
    let after = json!({"browser": "firefox", "full_name": "ANA MARIA", "province": "Zamora"});
    assert_eq!(app_events::changed_fields(&before, &after), ["browser", "full_name"]);
}

#[test]
fn the_copied_report_is_current_and_carries_the_events() {
    let root = tempfile::tempdir().unwrap();
    // A report an older version once saved must not be what is copied.
    let old = chrono::DateTime::parse_from_rfc3339("2026-12-04T22:23:34Z").unwrap().to_utc();
    startup_report::save_session_stop(root.path(), "", json!({"version": "0.4.11-dev.14", "error_type": "search_browser_lost"}), old).unwrap();
    app_events::record(root.path(), "search_ended", json!({"result": "browser_profile_busy", "browser": "firefox", "held_by": "firefox"}));
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-07T09:03:00Z").unwrap().to_utc();
    let text = startup_report::live_text(root.path(), "/Users/Fictional", json!({"state": "idle", "error": "browser_profile_busy", "checks": 0}), 0, now).unwrap();
    assert!(text.starts_with("SantaCita — 2026-12-07T10:03:00"), "{text}");
    assert!(text.contains(env!("CARGO_PKG_VERSION")) && !text.contains("0.4.11-dev.14"), "{text}");
    assert!(text.contains("browser_profile_busy") && text.contains("\"held_by\": \"firefox\""), "{text}");
}

#[test]
fn a_private_value_in_an_event_never_reaches_the_copied_report() {
    let root = tempfile::tempdir().unwrap();
    app_events::record(root.path(), "search_start", json!({"result": "x", "note": "/Users/Fictional/secret maria@example.com"}));
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-07T09:03:00Z").unwrap().to_utc();
    let text = startup_report::live_text(root.path(), "/Users/Fictional", json!({"state": "idle"}), 0, now).unwrap();
    assert!(!text.contains("maria@example.com") && !text.contains("/Users/Fictional"), "{text}");
}

#[test]
fn a_browser_that_never_reached_a_page_leaves_its_start_facts_in_the_copied_report() {
    let root = tempfile::tempdir().unwrap();
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-07T09:03:00Z").unwrap().to_utc();
    let detail = startup_report::StartDetail { browser_version: "Firefox 150.0".into(), elapsed_ms: 2100, exit_code: Some(1), stderr_tail: vec!["exited early".into()] };
    startup_report::note_launch(&startup_report::StartFacts { family: "firefox", found: true, reason: Some("startup_exited"), detail: Some(detail) });
    let text = startup_report::live_text(root.path(), "/Users/Fictional", json!({"state": "idle", "error": "browser_start_failed"}), 0, now).unwrap();
    assert!(text.contains("startup_exited") && text.contains("Firefox 150.0") && text.contains("exited early"), "{text}");
    startup_report::forget_launch();
    let text = startup_report::live_text(root.path(), "/Users/Fictional", json!({"state": "idle"}), 0, now).unwrap();
    assert!(!text.contains("startup_exited"), "a new search forgets the old start: {text}");
}

#[test]
fn the_copied_report_takes_the_steps_of_the_captured_search_only() {
    use ceh_desktop::session_report;
    let root = tempfile::tempdir().unwrap();
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-07T09:03:00Z").unwrap().to_utc();
    // Search 7 ran on this thread and left a step.
    session_report::begin_search(7);
    session_report::with(|recorder| recorder.stale("2026-12-07T10:00:00", Some("target_changed_after_scroll")));
    let text = startup_report::live_text(root.path(), "/Users/Fictional", json!({"state": "running"}), 7, now).unwrap();
    assert!(text.contains("target_changed_after_scroll"), "the captured search's steps are shown: {text}");
    // The snapshot was read from search 7, but search 8 has started since: its steps are not mixed in, nor 7's.
    session_report::begin_search(8);
    session_report::with(|recorder| recorder.stale("2026-12-07T10:01:00", Some("stale_from_search_eight")));
    let text = startup_report::live_text(root.path(), "/Users/Fictional", json!({"state": "running"}), 7, now).unwrap();
    assert!(!text.contains("stale_from_search_eight") && !text.contains("target_changed_after_scroll"), "{text}");
}
