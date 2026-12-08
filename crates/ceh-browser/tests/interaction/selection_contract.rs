use ceh_browser::{
    BrowserError,
    selection::{PrefilterDecision, Selection, decide_prefilter},
};
use ceh_core::model::ActionKind;
use ceh_core::recognition::Prefilter;

fn prefilter(selected: &str, options: &[&str], services: &[&str]) -> Prefilter {
    Prefilter::new(
        selected,
        options.iter().map(|s| (*s).to_owned()).collect(),
        services.iter().map(|s| (*s).to_owned()).collect(),
    )
}
fn recoger_labels() -> Vec<String> {
    Selection::procedure("recoger").unwrap().labels().to_vec()
}

#[test]
fn a_page_without_an_office_select_is_prepared_as_before() {
    // huellas and regreso never carry the office filter, even when a profile office is passed.
    for service in ["huellas", "regreso"] {
        let selection = Selection::procedure_with_office(service, Some("ALICANTE")).unwrap();
        assert_eq!(selection.action(), ActionKind::Procedure);
        assert_eq!(selection.labels(), Selection::procedure(service).unwrap().labels());
    }
    // A recoger selection without an office (no profile office) keeps the plain service labels.
    let selection = Selection::procedure_with_office("recoger", None).unwrap();
    assert_eq!(selection.labels(), recoger_labels());
    // An empty or whitespace profile office is treated as "no office" (the plain service step).
    let selection = Selection::procedure_with_office("recoger", Some("   ")).unwrap();
    assert_eq!(selection.labels(), recoger_labels());
}

#[test]
fn the_office_is_chosen_before_the_service() {
    // Office not chosen yet (empty selection) and the page offers it: choose the office first.
    let page = prefilter("", &["MADRID", "99 = Cualquier oficina"], &["Extranjería", "Policía"]);
    assert_eq!(
        decide_prefilter(&page, "MADRID", &recoger_labels()),
        PrefilterDecision::SelectOffice
    );
}

#[test]
fn a_missing_office_stops_with_office_not_found() {
    // The office from the profile is not among the page's office options (normalised comparison).
    let page = prefilter("", &["BARCELONA", "ALICANTE"], &["Extranjería"]);
    assert_eq!(
        decide_prefilter(&page, "MADRID", &recoger_labels()),
        PrefilterDecision::OfficeNotFound
    );
    // Case, accent and the spacing around '-' are ignored, like for the service label.
    let page = prefilter("", &["madrid"], &["Extranjería"]);
    assert_eq!(
        decide_prefilter(&page, "MADRID", &recoger_labels()),
        PrefilterDecision::SelectOffice
    );
}

#[test]
fn a_service_missing_at_the_office_stops_with_service_not_offered() {
    // The office stands but its redrawn service list lacks the wanted Recoger TIE signature.
    let page = prefilter("MADRID", &["MADRID", "ALICANTE"], &["TOMA DE HUELLAS", "AUTORIZACIÓN DE REGRESO"]);
    assert_eq!(
        decide_prefilter(&page, "MADRID", &recoger_labels()),
        PrefilterDecision::ServiceMissing
    );
    // The same office with the service present (normalised) proceeds to choose the service.
    let page = prefilter("MADRID", &["MADRID"], &["POLICÍA-RECOGIDA DE TARJETA DE IDENTIDAD DE EXTRANJERO (TIE)"]);
    assert_eq!(
        decide_prefilter(&page, "MADRID", &recoger_labels()),
        PrefilterDecision::SelectService
    );
}

#[test]
fn after_the_page_reloads_the_office_is_not_chosen_again() {
    // After the reload the office already stands: never choose it a second time.
    let page = prefilter("MADRID", &["MADRID", "ALICANTE"], &["POLICIA - RECOGIDA DE TARJETA DE IDENTIDAD DE EXTRANJERO (TIE)"]);
    assert_eq!(
        decide_prefilter(&page, "MADRID", &recoger_labels()),
        PrefilterDecision::SelectService
    );
    // A different office selected is not "our" office: the office is chosen (not skipped).
    let page = prefilter("ALICANTE", &["MADRID", "ALICANTE"], &["POLICÍA-RECOGIDA DE TARJETA DE IDENTIDAD DE EXTRANJERO (TIE)"]);
    assert_eq!(
        decide_prefilter(&page, "MADRID", &recoger_labels()),
        PrefilterDecision::SelectOffice
    );
}

#[test]
fn selection_data_accepts_only_supported_service_and_bounded_labels() {
    assert_eq!(
        Selection::province("Barcelona").unwrap().action(),
        ActionKind::Province
    );
    assert_eq!(
        Selection::procedure("huellas").unwrap().action(),
        ActionKind::Procedure
    );
    assert_eq!(
        Selection::procedure("regreso").unwrap().action(),
        ActionKind::Procedure
    );
    assert!(matches!(
        Selection::procedure("other"),
        Err(BrowserError::Unsupported)
    ));
    assert!(matches!(
        Selection::province(""),
        Err(BrowserError::Unsupported)
    ));
    assert!(matches!(
        Selection::province("Barcelona\n"),
        Err(BrowserError::Unsupported)
    ));
    assert!(matches!(
        Selection::province(&"x".repeat(257)),
        Err(BrowserError::Unsupported)
    ));
}

#[test]
fn single_office_is_a_distinct_guarded_action() {
    assert_eq!(Selection::single_office().action(), ActionKind::Office);
}

/// The same rules the page script's normaliser applies (see `selection-step.js`), mirrored here so the
/// service-label contract is checked without a browser: case, Spanish diacritics, spaces around `-`,
/// repeated spaces and the edges are all ignored.
fn normalise(label: &str) -> String {
    let stripped: String = label
        .chars()
        .map(|c| match c {
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'È' | 'É' | 'Ê' | 'Ë' | 'è' | 'é' | 'ê' | 'ë' => 'e',
            'Ì' | 'Í' | 'Î' | 'Ï' | 'ì' | 'í' | 'î' | 'ï' => 'i',
            'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'Ù' | 'Ú' | 'Û' | 'Ü' | 'ù' | 'ú' | 'û' | 'ü' => 'u',
            'Ñ' | 'ñ' => 'n',
            'Ç' | 'ç' => 'c',
            other => other,
        })
        .collect();
    stripped
        .to_lowercase()
        .split('-')
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("-")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn selection_accepts_recoger() {
    let selection = Selection::procedure("recoger").unwrap();
    assert_eq!(selection.action(), ActionKind::Procedure);
    assert_eq!(
        selection.labels(),
        &[
            "POLICIA - RECOGIDA DE TARJETA DE IDENTIDAD DE EXTRANJERO (TIE)",
            "POLICÍA-RECOGIDA DE TARJETA DE IDENTIDAD DE EXTRANJERO (TIE)",
        ]
    );
    // Both spellings of the same service normalise to one signature...
    assert_eq!(normalise(&selection.labels()[0]), normalise(&selection.labels()[1]));
    // ...and the similar TIE-collection service 4088 stays a different signature.
    let other = "POLICÍA-RECOGIDA DE LA TIE CUYA AUTORIZACIÓN RESUELVE LA DIRECCIÓN GENERAL DE GESTIÓN MIGRATORIA";
    assert!(!selection.labels().iter().any(|label| normalise(label) == normalise(other)));
    // The exact huellas and regreso signatures keep their previous labels.
    assert_eq!(
        Selection::procedure("huellas").unwrap().labels(),
        &["POLICÍA-TOMA DE HUELLAS (EXPEDICIÓN DE TARJETA) INICIAL, RENOVACIÓN, DUPLICADO Y LEY 14/2013"]
    );
    assert_eq!(
        Selection::procedure("regreso").unwrap().labels(),
        &["AUTORIZACIÓN DE REGRESO", "POLICIA-AUTORIZACIÓN DE REGRESO"]
    );
}
