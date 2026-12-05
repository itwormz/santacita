use ceh_browser::{
    BrowserError,
    public_details::{OfficeFacts, decode_offers},
};
use serde_json::json;
#[test]
fn offices_accept_only_bounded_public_labels_and_selected_member() {
    let facts = OfficeFacts::decode(
        &json!({"offices":[" Office A ","Office A","Office B"],"selected":"Office B"}).to_string(),
    )
    .unwrap();
    assert_eq!(facts.offices, ["Office A", "Office A", "Office B"]);
    assert_eq!(facts.selected.as_deref(), Some("Office B"));
    for raw in [
        json!({"offices":["Office A"],"selected":"UNKNOWN"}),
        json!({"offices":["Office A"],"selected":null,"token":"PRIVATE"}),
        json!({"offices":vec!["Office";129],"selected":null}),
        json!({"offices":["X".repeat(321)],"selected":null}),
    ] {
        assert_eq!(
            OfficeFacts::decode(&raw.to_string()),
            Err(BrowserError::NoObservation)
        );
    }
}
#[test]
fn offers_are_explicit_labels_not_filters_or_private_fields() {
    let raw = json!([
        "Día: 02/11/2026 Hora: 09:30",
        "Día: 02/11/2026 Hora: 09:30",
        "09:00–14:00",
        "Día: 31/02/2026 Hora: 09:30"
    ]);
    let details = decode_offers(&raw.to_string(), Some("Office A")).unwrap();
    assert_eq!(details.offers.len(), 1);
    assert_eq!(details.office.as_deref(), Some("Office A"));
    assert!(
        decode_offers("[]", Some("Office A"))
            .unwrap()
            .office
            .is_none()
    );
    for raw in [
        json!({"token":"PRIVATE"}),
        json!(vec!["label"; 257]),
        json!(["x".repeat(241)]),
        json!([{"confirmation":"PRIVATE"}]),
    ] {
        assert_eq!(
            decode_offers(&raw.to_string(), None),
            Err(BrowserError::NoObservation)
        );
    }
}

#[test]
fn live_calendar_keeps_all_113_valid_labels() {
    let mut labels: Vec<String> = (1..=3)
        .flat_map(|day| (0..38).filter(move |step| (day, *step) != (1, 26)).map(move |step| {
            let minutes = 15 * 60 + step * 5;
            format!("Día: {day:02}/01/2027 Hora: {:02}:{:02}", minutes / 60, minutes % 60)
        }))
        .collect();
    labels.insert(0, "Día: 31/02/2027 Hora: 09:14".into());
    labels.insert(1, "Día: 01/01/2027 Hora: 15:00".into());
    let details = decode_offers(&json!(labels).to_string(), None).unwrap();
    assert_eq!(details.offers.len(), 113, "duplicates and impossible dates dropped");
    assert_eq!(details.offers.last().unwrap().time, "18:05");
    assert!(details.office.is_none());
}
