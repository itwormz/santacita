use ceh_browser::{BrowserError, selection::Selection};
use ceh_core::model::ActionKind;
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
