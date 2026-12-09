//! Province/procedure/office steps aligned with core's separate Prepare and Activate effects.
use crate::{
    BrowserError, DispatchGate, DispatchOutcome,
    bidi::BidiConnection,
    mutation::{self, Receipt},
    observer::{ObservedPage, PageObserver},
    typed_select,
};
use ceh_core::{
    flow::{PreparationOutcome, PreparationStop},
    model::{ActionKind, DocumentGuard, PageKind},
    recognition::Prefilter,
};
use serde_json::json;
use std::time::{Duration, Instant};

thread_local! {
    /// Why the office/service preparation stopped with a fixed page fact (`office_not_found` or
    /// `service_not_offered`), only for the `selection_stopped` diagnostics row; the hold reason itself
    /// travels in the `PreparationOutcome::Held` value. Read once, never holds page text.
    static PREPARE_REASON: std::cell::RefCell<Option<&'static str>> = const { std::cell::RefCell::new(None) };
}
/// Why the last service preparation stopped (a fixed name), by the same pattern as `take_stale_reason`.
pub fn take_prepare_reason() -> Option<&'static str> {
    PREPARE_REASON.with(|r| r.borrow_mut().take())
}
/// A preparation that stopped on a stable page fact: record the name for the diagnostics row and
/// return the outcome that makes the flow hold at once with that reason (no replay).
fn prepare_stopped(reason: PreparationStop) -> PreparationOutcome {
    PREPARE_REASON.with(|r| *r.borrow_mut() = Some(reason.name()));
    PreparationOutcome::Held(reason)
}
/// The same rules the page script's normaliser applies (case, Spanish diacritics, spaces around `-`,
/// repeated spaces and the edges), mirrored in Rust so the office/service presence can be checked
/// against a snapshot without a browser.
fn normalise_label(label: &str) -> String {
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
const HUELLAS: &str =
    "POLICÍA-TOMA DE HUELLAS (EXPEDICIÓN DE TARJETA) INICIAL, RENOVACIÓN, DUPLICADO Y LEY 14/2013";
const RECOGER: [&str; 2] = [
    "POLICIA - RECOGIDA DE TARJETA DE IDENTIDAD DE EXTRANJERO (TIE)",
    "POLICÍA-RECOGIDA DE TARJETA DE IDENTIDAD DE EXTRANJERO (TIE)",
];
const SCRIPT: &str = include_str!("selection-step.js");
/// Data only, never executable selectors/scripts. No Debug: later profile steps are private.
pub struct Selection {
    action: ActionKind,
    labels: Vec<String>,
    office_options: Vec<String>,
    /// The profile office to choose in the same form as the service, only for `recoger`.
    office: Option<String>,
}
impl Selection {
    pub fn province(label: &str) -> Result<Self, BrowserError> {
        if label.is_empty() || label.len() > 256 || label.chars().any(char::is_control) {
            return Err(BrowserError::Unsupported);
        }
        Ok(Self {
            action: ActionKind::Province,
            labels: vec![label.to_owned()],
            office_options: Vec::new(),
            office: None,
        })
    }
    pub fn procedure(service: &str) -> Result<Self, BrowserError> {
        Self::procedure_with_office(service, None)
    }
    /// The service step, optionally preceded by an office filter in the same form (`recoger` only).
    /// `huellas` and `regreso` ignore the office and behave exactly as `procedure`.
    pub fn procedure_with_office(service: &str, office: Option<&str>) -> Result<Self, BrowserError> {
        let labels = match service {
            "huellas" => vec![HUELLAS.to_owned()],
            "regreso" => vec![
                "AUTORIZACIÓN DE REGRESO".to_owned(),
                "POLICIA-AUTORIZACIÓN DE REGRESO".to_owned(),
            ],
            "recoger" => RECOGER.iter().map(|label| (*label).to_owned()).collect(),
            _ => return Err(BrowserError::Unsupported),
        };
        let office = if service == "recoger" {
            office.map(str::to_owned).filter(|value| !value.trim().is_empty())
        } else {
            None
        };
        Ok(Self {
            action: ActionKind::Procedure,
            labels,
            office_options: Vec::new(),
            office,
        })
    }
    pub fn single_office() -> Self {
        Self {
            action: ActionKind::Office,
            labels: Vec::new(),
            office_options: Vec::new(),
            office: None,
        }
    }
    pub(crate) fn chosen_office(label: &str, options: &[String]) -> Self {
        Self {
            action: ActionKind::Office,
            labels: vec![label.to_owned()],
            office_options: options.to_vec(),
            office: None,
        }
    }

    pub fn action(&self) -> ActionKind {
        self.action
    }
    /// The exact service or province signatures this step accepts; the page script compares the
    /// service ones after normalising case, diacritics and `-`/space spacing.
    pub fn labels(&self) -> &[String] {
        &self.labels
    }
    /// The profile office to choose before the service (`recoger` only), if any.
    pub fn office(&self) -> Option<&str> {
        self.office.as_deref()
    }
    fn payload(&self, operation: &str) -> serde_json::Value {
        json!({"operation":operation,"province":self.action==ActionKind::Province,"office":self.action==ActionKind::Office,"labels":self.labels,"officeOptions":self.office_options})
    }
    /// The office-filter step: the script targets the `sede`/`idSede` select inside the service form and
    /// matches it against the profile office, never "Cualquier oficina" or another office.
    fn sede_payload(&self, operation: &str) -> serde_json::Value {
        json!({"operation":operation,"sede":true,"labels":self.office.iter().cloned().collect::<Vec<_>>()})
    }
    /// The service step on a prefiltered page: after choosing the service, `verify` also checks that the
    /// office chosen in the same form still stands before the form is submitted.
    fn service_payload(&self, operation: &str) -> serde_json::Value {
        json!({
            "operation": operation,
            "labels": self.labels,
            "verifyOffice": self.office.iter().cloned().collect::<Vec<_>>(),
        })
    }
    fn page_kind(&self) -> PageKind {
        match self.action {
            ActionKind::Province => PageKind::Province,
            ActionKind::Office => PageKind::Office,
            _ => PageKind::Procedure,
        }
    }
}
fn fresh_page(
    connection: &mut BidiConnection,
    observer: &mut PageObserver,
    selection: &Selection,
) -> Result<ObservedPage, BrowserError> {
    let fresh = observer
        .observe(connection, "manual")
        .map_err(|_| BrowserError::NoObservation)?;
    if !fresh.page.snapshot.official {
        return Err(BrowserError::Unsupported);
    }
    if fresh.observation.kind != selection.page_kind() {
        return Err(BrowserError::StaleDocument);
    }
    Ok(fresh)
}
/// Choose an option through the guarded preparation step. Waits only for proven non-mutating
/// readiness failures, within the caller's profile timing budget; unknown delivery is never retried.
/// For `recoger` on a page whose office select shares the service form, the office is chosen first
/// and the service only after the page has redrawn with the office already selected.
pub fn prepare_selection(
    connection: &mut BidiConnection,
    observer: &mut PageObserver,
    gate: &DispatchGate,
    guard: &DocumentGuard,
    selection: &Selection,
    deadline: Instant,
) -> Result<PreparationOutcome, BrowserError> {
    let prefilter_step = selection.action == ActionKind::Procedure && selection.office().is_some();
    let payload = |operation: &str| selection.payload(operation);
    let choice = typed_select::Choice { action: selection.action, script: SCRIPT, payload: &payload };
    // The office stands and its redrawn service list lacks the wanted label (the last turn said so).
    let mut service_missing = false;
    while Instant::now() < deadline {
        if prefilter_step {
            let fresh = fresh_page(connection, observer, selection)?;
            if let Some(prefilter) = &fresh.page.snapshot.prefilter {
                match prepare_prefilter(
                    connection, gate, guard, selection, &fresh, prefilter, &mut service_missing,
                )? {
                    PrefilterStep::Continue => {
                        std::thread::sleep(Duration::from_millis(100).min(deadline.saturating_duration_since(Instant::now())));
                        continue;
                    }
                    PrefilterStep::Outcome(outcome) => return Ok(outcome),
                }
            }
            // No office select in the service form: prepare the service exactly as before.
        }
        match typed_select::choose(connection, observer, gate, guard, &choice, &|connection, observer| {
            fresh_page(connection, observer, selection)
        })? {
            typed_select::Chosen::Done => return Ok(PreparationOutcome::Completed),
            typed_select::Chosen::Unknown => return Ok(PreparationOutcome::Unknown),
            typed_select::Chosen::NotReady => {
                std::thread::sleep(Duration::from_millis(100).min(deadline.saturating_duration_since(Instant::now())));
            }
        }
    }
    // The office was chosen and the page settled, yet the wanted service never appeared in its list. A service
    // that is listed but could not be chosen in time is an ordinary failure, not a missing service.
    if service_missing {
        return Ok(prepare_stopped(PreparationStop::ServiceNotOffered));
    }
    Ok(PreparationOutcome::Failed)
}
enum PrefilterStep {
    Continue,
    Outcome(PreparationOutcome),
}
/// What the office/service page says about the next preparation turn, decided from the snapshot alone
/// (no browser): the same normalised comparison the page script applies to the service label.
#[derive(Debug, PartialEq, Eq)]
pub enum PrefilterDecision {
    /// The office is not chosen yet and the page offers it: choose it (one input + change).
    SelectOffice,
    /// The office is not chosen yet and the page does not offer it: stop with `office_not_found`.
    OfficeNotFound,
    /// The office stands but its service list lacks the wanted label: wait, then `service_not_offered`.
    ServiceMissing,
    /// The office stands and offers the service: choose the service and verify before submit.
    SelectService,
}
pub fn decide_prefilter(prefilter: &Prefilter, office: &str, labels: &[String]) -> PrefilterDecision {
    let office_norm = normalise_label(office);
    if normalise_label(&prefilter.selected) != office_norm {
        return if prefilter.options.iter().any(|option| normalise_label(option) == office_norm) {
            PrefilterDecision::SelectOffice
        } else {
            PrefilterDecision::OfficeNotFound
        };
    }
    if prefilter.service_options.iter().any(|service| labels.iter().any(|label| normalise_label(label) == normalise_label(service))) {
        PrefilterDecision::SelectService
    } else {
        PrefilterDecision::ServiceMissing
    }
}
/// One preparation turn on a prefiltered service page. Only one guarded write is begun per turn:
/// choosing the office reloads the page, so the service is chosen on a later fresh observation.
fn prepare_prefilter(
    connection: &mut BidiConnection,
    gate: &DispatchGate,
    guard: &DocumentGuard,
    selection: &Selection,
    fresh: &ObservedPage,
    prefilter: &Prefilter,
    service_missing: &mut bool,
) -> Result<PrefilterStep, BrowserError> {
    let office = selection.office().unwrap_or_default();
    match decide_prefilter(prefilter, office, &selection.labels) {
        // (a) the office is not chosen yet: refuse with a clear reason when the page does not offer it.
        PrefilterDecision::OfficeNotFound => {
            Ok(PrefilterStep::Outcome(prepare_stopped(PreparationStop::OfficeNotFound)))
        }
        PrefilterDecision::SelectOffice => {
            let mut permit = gate.begin_preparation(guard, &fresh.observation, selection.action)?;
            Ok(match mutation::perform(connection, &mut permit, fresh, selection.sede_payload("select"), SCRIPT)? {
                Receipt::Unchanged | Receipt::Changed => PrefilterStep::Outcome(PreparationOutcome::Completed),
                Receipt::Refused => PrefilterStep::Continue,
                Receipt::Unknown => PrefilterStep::Outcome(PreparationOutcome::Unknown),
            })
        }
        // (b) the service list is the redrawn one; wait (within the caller's budget) for the wanted label.
        PrefilterDecision::ServiceMissing => {
            *service_missing = true;
            Ok(PrefilterStep::Continue)
        }
        // (c) choose the service, then verify office and service before the form is submitted.
        PrefilterDecision::SelectService => {
            *service_missing = false;
            let mut permit = gate.begin_preparation(guard, &fresh.observation, selection.action)?;
            for _ in 0..3 {
                match mutation::perform(connection, &mut permit, fresh, selection.service_payload("select"), SCRIPT)? {
                    Receipt::Unchanged | Receipt::Changed => {}
                    Receipt::Refused => return Ok(PrefilterStep::Continue),
                    Receipt::Unknown => return Ok(PrefilterStep::Outcome(PreparationOutcome::Unknown)),
                }
                match mutation::perform(connection, &mut permit, fresh, selection.service_payload("verify"), SCRIPT)? {
                    Receipt::Unchanged => return Ok(PrefilterStep::Outcome(PreparationOutcome::Completed)),
                    Receipt::Refused => {}
                    Receipt::Changed | Receipt::Unknown => return Ok(PrefilterStep::Outcome(PreparationOutcome::Unknown)),
                }
            }
            // The page kept resetting the choice: stop instead of pressing "Aceptar" on an unverified form.
            Ok(PrefilterStep::Outcome(PreparationOutcome::Failed))
        }
    }
}

pub fn activate_selection(
    connection: &mut BidiConnection,
    observer: &mut PageObserver,
    gate: &DispatchGate,
    guard: &DocumentGuard,
    selection: &Selection,
) -> Result<DispatchOutcome, BrowserError> {
    for attempt in 0..3 {
        let fresh = fresh_page(connection, observer, selection)?;
        if fresh.observation.document != guard.document {
            return Err(BrowserError::StaleDocument);
        }
        let payload = selection.payload("submit");
        match crate::trusted_input::click(
            connection,
            observer,
            gate,
            guard,
            fresh,
            crate::trusted_input::Target::icp(selection.action, payload, SCRIPT),
        ) {
            Ok(DispatchOutcome::NotDispatched) | Err(BrowserError::StaleDocument)
                if attempt < 2 =>
            {
                std::thread::sleep(Duration::from_millis(150));
            }
            result => return result,
        }
    }
    Ok(DispatchOutcome::NotDispatched)
}
