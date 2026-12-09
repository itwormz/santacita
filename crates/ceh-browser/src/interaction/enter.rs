//! «Entrar» on the service information page (`acInfo`, Recogida de TIE) is a single guarded core activation: it opens
//! the applicant form and sends no data, so it never spends an attempt.
use crate::{
    BrowserError, DispatchGate, DispatchOutcome, bidi::BidiConnection, observer::PageObserver,
};
use ceh_core::model::{ActionKind, DocumentGuard, PageKind};
const SCRIPT: &str = include_str!("enter-step.js");
pub fn activate_enter(
    connection: &mut BidiConnection,
    observer: &mut PageObserver,
    gate: &DispatchGate,
    guard: &DocumentGuard,
) -> Result<DispatchOutcome, BrowserError> {
    let fresh = observer
        .observe(connection, "manual")
        .map_err(|_| BrowserError::NoObservation)?;
    if !fresh.page.snapshot.official {
        return Err(BrowserError::Unsupported);
    }
    if fresh.observation.kind != PageKind::ServiceInfo {
        return Err(BrowserError::StaleDocument);
    }
    crate::trusted_input::click(
        connection,
        observer,
        gate,
        guard,
        fresh,
        crate::trusted_input::Target::icp(ActionKind::Enter, serde_json::json!({}), SCRIPT),
    )
}
