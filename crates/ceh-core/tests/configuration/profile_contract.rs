use ceh_core::profiles::{ProfileCatalog, ProfileDraft, validate_profile};
use serde_json::Value;

#[test]
fn rust_profile_validation_matches_python_golden_cases() {
    let corpus: Value = serde_json::from_str(include_str!(
        "../../../../contracts/fixtures/profile-validation.json"
    ))
    .unwrap();
    let catalog: ProfileCatalog = serde_json::from_value(corpus["catalog"].clone()).unwrap();
    for case in corpus["cases"].as_array().unwrap() {
        let draft: ProfileDraft = serde_json::from_value(case["draft"].clone()).unwrap();
        let actual = validate_profile(draft, &catalog);
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            case["expected"],
            "fixture {}",
            case["id"]
        );
    }
}

#[test]
fn every_supported_browser_is_accepted_and_an_unknown_one_is_not() {
    let corpus: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/profile-validation.json")).unwrap();
    let catalog: ProfileCatalog = serde_json::from_value(corpus["catalog"].clone()).unwrap();
    let valid = corpus["cases"].as_array().unwrap().iter().find(|c| c["expected"]["errors"].as_array().is_some_and(Vec::is_empty)).expect("a valid fixture");
    for browser in ["firefox", "chrome", "brave", "edge", "chromium"] {
        let mut draft: ProfileDraft = serde_json::from_value(valid["draft"].clone()).unwrap();
        draft.browser = browser.into();
        let report = serde_json::to_value(validate_profile(draft, &catalog)).unwrap();
        assert!(report["errors"].as_array().unwrap().is_empty(), "{browser}: {report}");
    }
    let mut draft: ProfileDraft = serde_json::from_value(valid["draft"].clone()).unwrap();
    draft.browser = "netscape".into();
    let report = serde_json::to_value(validate_profile(draft, &catalog)).unwrap();
    assert!(report["errors"].to_string().contains("browser must be"), "{report}");
}

fn recoger_draft(corpus: &Value) -> ProfileDraft {
    let valid = corpus["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "huellas_valid")
        .expect("huellas_valid fixture");
    let mut draft: ProfileDraft = serde_json::from_value(valid["draft"].clone()).unwrap();
    draft.procedure = "recoger".into();
    draft.office = "Fixture office".into();
    draft
}

#[test]
fn a_recoger_profile_needs_an_office() {
    let corpus: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/profile-validation.json")).unwrap();
    let catalog: ProfileCatalog = serde_json::from_value(corpus["catalog"].clone()).unwrap();
    let mut draft = recoger_draft(&corpus);
    draft.office = String::new();
    let report = serde_json::to_value(validate_profile(draft, &catalog)).unwrap();
    assert!(
        report["errors"]
            .as_array()
            .unwrap()
            .contains(&Value::String("request.office is required for recoger".into())),
        "{report}"
    );
    let report = serde_json::to_value(validate_profile(recoger_draft(&corpus), &catalog)).unwrap();
    assert!(report["errors"].as_array().unwrap().is_empty(), "{report}");
}

#[test]
fn a_recoger_profile_always_types_its_data_without_signing_in() {
    let corpus: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/profile-validation.json")).unwrap();
    let catalog: ProfileCatalog = serde_json::from_value(corpus["catalog"].clone()).unwrap();
    let mut draft = recoger_draft(&corpus);
    draft.access_mode = "certificate".into();
    draft.fill_mode = "copy".into();
    let report = validate_profile(draft, &catalog);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!((report.normalized.access_mode.as_str(), report.normalized.fill_mode.as_str()), ("without_clave", "manual"));
}

#[test]
fn a_recoger_profile_needs_no_nationality() {
    let corpus: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/profile-validation.json")).unwrap();
    let catalog: ProfileCatalog = serde_json::from_value(corpus["catalog"].clone()).unwrap();
    let mut draft = recoger_draft(&corpus);
    draft.nationality = String::new();
    let report = serde_json::to_value(validate_profile(draft, &catalog)).unwrap();
    assert!(report["errors"].as_array().unwrap().is_empty(), "{report}");
}

#[test]
fn recoger_needs_a_nie() {
    let corpus: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/profile-validation.json")).unwrap();
    let catalog: ProfileCatalog = serde_json::from_value(corpus["catalog"].clone()).unwrap();
    for document_type in ["DNI", "PASSPORT"] {
        let mut draft = recoger_draft(&corpus);
        draft.document_type = document_type.into();
        let report = serde_json::to_value(validate_profile(draft, &catalog)).unwrap();
        assert!(
            report["errors"]
                .as_array()
                .unwrap()
                .contains(&Value::String("applicant.document_type must be NIE for recoger".into())),
            "{document_type}: {report}"
        );
    }
}

#[test]
fn a_recoger_office_must_be_one_that_offers_the_service_in_its_province() {
    let corpus: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/profile-validation.json")).unwrap();
    let catalog: ProfileCatalog = serde_json::from_value(corpus["catalog"].clone()).unwrap();
    let mut draft = recoger_draft(&corpus);
    draft.office = "Another office".into();
    let report = serde_json::to_value(validate_profile(draft, &catalog)).unwrap();
    assert!(report["errors"].to_string().contains("not present in Recogida catalog"), "{report}");
}
