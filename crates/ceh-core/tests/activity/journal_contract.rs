use ceh_core::{journal::*, model::*};
use serde_json::{Value, json};
fn stage(value: &Value) -> PageKind {
    serde_json::from_value(value.clone()).unwrap()
}
fn document(value: &Value) -> DocumentId {
    DocumentId::new(value.as_str().unwrap()).unwrap()
}
#[test]
fn journal_matches_existing_python_stable_facts() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../contracts/fixtures/journal.json"
    ))
    .unwrap();
    assert_eq!(fixture["cases"].as_array().unwrap().len(), 18);
    for case in fixture["cases"].as_array().unwrap() {
        let mut journal = PageJournal::new();
        for (i, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            let at = 1792454400000 + i as i64 * 1000;
            if let Some(v) = step.get("observe") {
                journal
                    .observe(
                        document(&v["document"]),
                        stage(&v["stage"]),
                        v["applicant_continue"] == true,
                        at,
                    )
                    .unwrap();
            } else if let Some(v) = step.get("event") {
                journal
                    .event(
                        serde_json::from_value(v["event"].clone()).unwrap(),
                        v.get("document").map(document),
                        v.get("stage").map(stage),
                        v["user_requested"] == true,
                        at,
                    )
                    .unwrap();
            } else if let Some(v) = step.get("phase") {
                journal
                    .phase(
                        serde_json::from_value(v["mode"].clone()).unwrap(),
                        v["remaining"].as_f64(),
                        at,
                    )
                    .unwrap();
            } else if let Some(v) = step.get("offices") {
                journal.offices(
                    v["options"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|o| o["text"].as_str().unwrap().to_owned())
                        .collect(),
                    v["selected"].as_str().map(str::to_owned),
                );
            } else if let Some(v) = step.get("booking") {
                journal.booking(&document(&v["document"]), &v["details"]);
            } else {
                panic!("unknown journal fixture operation");
            }
        }
        let actual:Vec<Value>=journal.rows().iter().map(|r|json!({"id":r.id,"time":r.time,"ended_at":r.ended_at,"event":r.event,"stage":r.stage.map(|s|serde_json::to_value(s).unwrap()).unwrap_or(json!("")),"document":r.document.as_ref().map(DocumentId::as_str).unwrap_or(""),"status":r.status,"destination":r.destination.map(|s|serde_json::to_value(s).unwrap()).unwrap_or(json!("")),"submitted":r.submitted,"checked":r.checked,"offices":r.offices,"selected_office":r.selected_office,"applicant_continue":r.applicant_continue,"booking_details":r.booking_details})).collect();
        assert_eq!(json!(actual), case["expected"], "{}", case["id"]);
    }
}
#[test]
fn repeated_observations_and_enrichment_preserve_booking_identity_and_time() {
    let mut journal = PageJournal::new();
    let d = DocumentId::new("booking").unwrap();
    journal
        .observe(d.clone(), PageKind::Booking, false, 1000)
        .unwrap();
    for at in 1001..1005 {
        journal
            .observe(d.clone(), PageKind::Booking, false, at)
            .unwrap();
    }
    assert!(journal.booking(&d,&json!({"office":"CNP TEST","offers":[{"date":"2026-10-28","time":"12:30"}],"token":"NOT_PUBLIC"})));
    assert_eq!(journal.rows().len(), 1);
    assert_eq!(journal.rows()[0].id, 1);
    assert_eq!(journal.rows()[0].time, 1000);
    assert!(
        !serde_json::to_string(&journal.rows()[0].booking_details)
            .unwrap()
            .contains("NOT_PUBLIC")
    );
    assert!(!journal.booking(
        &DocumentId::new("foreign").unwrap(),
        &json!({"office":"CNP OTHER"})
    ));
}

#[test]
fn failed_later_details_do_not_erase_known_booking() {
    let mut journal = PageJournal::new();
    let d = DocumentId::new("booking").unwrap();
    journal
        .observe(d.clone(), PageKind::Booking, false, 1000)
        .unwrap();
    journal.booking(&d, &json!({"office":"CNP TEST"}));
    assert!(!journal.booking(&d, &json!({})));
    assert_eq!(
        journal.rows()[0].booking_details.office.as_deref(),
        Some("CNP TEST")
    );
}
#[test]
fn bounded_control_history_preserves_active_visit() {
    let mut journal = PageJournal::new();
    let d = DocumentId::new("doc").unwrap();
    journal
        .observe(d.clone(), PageKind::Applicant, false, 0)
        .unwrap();
    for at in 1..=300 {
        journal
            .event(JournalEvent::BrowserShown, None, None, false, at)
            .unwrap();
    }
    assert_eq!(journal.rows().len(), 200);
    assert_eq!(journal.rows()[0].id, 1);
    journal
        .event(
            JournalEvent::ActionCompleted,
            Some(d),
            Some(PageKind::Applicant),
            false,
            301,
        )
        .unwrap();
    assert!(journal.rows()[0].submitted);
    assert!(serde_json::from_value::<JournalEvent>(json!("capture")).is_err());
}

#[test]
fn wall_clock_correction_does_not_disable_journal_updates() {
    let mut journal = PageJournal::new();
    let d = DocumentId::new("doc").unwrap();
    journal
        .observe(d.clone(), PageKind::Province, false, 1000)
        .unwrap();
    journal
        .event(
            JournalEvent::ActionCompleted,
            Some(d),
            Some(PageKind::Province),
            false,
            900,
        )
        .unwrap();
    journal
        .observe(
            DocumentId::new("new").unwrap(),
            PageKind::Procedure,
            false,
            800,
        )
        .unwrap();
    assert!(journal.rows()[0].submitted);
    assert_eq!(journal.rows()[0].ended_at, Some(800));
    assert_eq!(journal.rows()[1].time, 800);
}

#[test]
fn a_search_that_ends_with_an_error_marks_the_open_step_failed_not_stopped_by_the_person() {
    let open = |journal: &mut PageJournal| {
        journal.event(JournalEvent::Start, None, None, false, 1000).unwrap();
        journal.observe(DocumentId::new("r3:6:A").unwrap(), PageKind::Province, false, 2000).unwrap();
    };
    // The worker's error ending: FatalError, then Finish not requested by the person.
    let mut failed = PageJournal::new();
    open(&mut failed);
    failed.event(JournalEvent::FatalError, None, None, false, 3000).unwrap();
    failed.event(JournalEvent::Finish, None, None, false, 3000).unwrap();
    let step = failed.rows().iter().find(|r| r.event == JournalEvent::Visit).unwrap();
    assert_eq!(step.status, JournalStatus::Failed);
    assert_eq!(step.ended_at, Some(3000));
    // A stop the person asked for still reads as theirs.
    let mut stopped = PageJournal::new();
    open(&mut stopped);
    stopped.event(JournalEvent::Finish, None, None, true, 3000).unwrap();
    let step = stopped.rows().iter().find(|r| r.event == JournalEvent::Visit).unwrap();
    assert_eq!(step.status, JournalStatus::Cancelled);
}

#[test]
fn a_missing_browser_ends_the_open_step_and_leaves_an_explicit_failure_row() {
    let mut journal = PageJournal::new();
    journal.observe(DocumentId::new("tab").unwrap(), PageKind::Province, false, 500).unwrap();
    journal.event(JournalEvent::BrowserLost, None, None, false, 1_000).unwrap();
    assert_eq!(journal.rows()[0].status, JournalStatus::Interrupted);
    assert_eq!(journal.rows()[0].ended_at, Some(1_000));
    let row = journal.rows().last().unwrap();
    assert_eq!(row.event, JournalEvent::BrowserLost);
    assert_eq!(row.status, JournalStatus::Failed);
    assert_eq!(row.ended_at, Some(1_000));
}

#[test]
fn the_recogida_pass_reloads_the_office_page_without_a_warning_and_names_the_lot_once() {
    let doc = |name: &str| DocumentId::new(name).unwrap();
    let mut journal = PageJournal::new();
    journal.observe(doc("sede-1"), PageKind::Procedure, false, 1).unwrap();
    // Choosing the office reloads the same page: an expected step, not «Страница обновилась».
    journal.observe(doc("sede-2"), PageKind::Procedure, false, 2).unwrap();
    journal.observe(doc("info-1"), PageKind::ServiceInfo, false, 3).unwrap();
    journal.lot("207");
    journal.lot("208");
    journal.observe(doc("entry-1"), PageKind::Applicant, false, 4).unwrap();
    journal.observe(doc("info-2"), PageKind::ServiceInfo, false, 5).unwrap();
    journal.lot("209");
    let rows = journal.rows();
    assert_eq!(rows[0].status, JournalStatus::Passed, "{:?}", rows[0]);
    let lots: Vec<_> = rows.iter().filter(|row| !row.lot.is_empty()).map(|row| row.lot.as_str()).collect();
    assert_eq!(lots, ["207"], "once a run, the first one read");
}

#[test]
fn a_pause_the_person_caused_is_its_own_row_and_resumes_like_any_pause() {
    let mut journal = PageJournal::new();
    journal.observe(DocumentId::new("form").unwrap(), PageKind::ApplicantNoSlots, false, 0).unwrap();
    let waiting = journal.rows()[0].status;
    journal.event(JournalEvent::PersonPause, None, None, true, 1_000).unwrap();
    assert_eq!(journal.rows()[0].status, JournalStatus::Paused);
    let row = journal.rows().last().unwrap();
    assert_eq!((row.event, row.status), (JournalEvent::PersonPause, JournalStatus::Paused));
    assert_eq!(serde_json::to_value(row.event).unwrap(), json!("person_pause"));
    journal.event(JournalEvent::Resume, None, None, true, 2_000).unwrap();
    assert_eq!(journal.rows()[0].status, waiting);
}
