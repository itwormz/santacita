//! Refresh only the known no-slots states, using actual loaded-navigation facts.
use crate::{
    BrowserError, DispatchGate, DispatchOutcome, bidi::BidiConnection, mutation,
    observer::PageObserver,
};
use ceh_core::{
    model::{ActionKind, DocumentGuard, Observation, PageKind, RequestMethod},
    recognition::PageSnapshot,
};
use serde_json::json;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshAction {
    ReloadApplicant,
    FetchApplicant,
    ReloadAvailability,
    RepeatAvailabilityPost,
}
/// This is a transport safety check, not the core's timing/profile policy.
pub fn plan_refresh(
    observed: &Observation,
    snapshot: &PageSnapshot,
) -> Result<RefreshAction, BrowserError> {
    if !snapshot.official {
        return Err(BrowserError::Unsupported);
    }
    let previous = snapshot
        .pending_action
        .as_deref()
        .or(snapshot.last_action.as_deref());
    match (observed.kind, observed.method) {
        (PageKind::Applicant | PageKind::ApplicantNoSlots, RequestMethod::Get) => Ok(RefreshAction::ReloadApplicant),
        (PageKind::Applicant | PageKind::ApplicantNoSlots, RequestMethod::Post)
            if snapshot.endpoint == "acEntrada"
                && !matches!(
                    previous,
                    Some("applicant" | "contact" | "request" | "office")
                ) =>
        {
            Ok(RefreshAction::FetchApplicant)
        }
        (PageKind::RequestNoSlots, RequestMethod::Get) => Ok(RefreshAction::ReloadAvailability),
        (PageKind::RequestNoSlots, RequestMethod::Post)
            if snapshot.endpoint == "acCitar" && matches!(previous, Some("request" | "request_reload")) =>
        {
            Ok(RefreshAction::RepeatAvailabilityPost)
        }
        _ => Err(BrowserError::Unsupported),
    }
}
pub fn execute_refresh(
    connection: &mut BidiConnection,
    observer: &mut PageObserver,
    gate: &DispatchGate,
    guard: &DocumentGuard,
    requested: RefreshAction,
) -> Result<DispatchOutcome, BrowserError> {
    let fresh = observer
        .observe(connection, "manual")
        .map_err(|_| BrowserError::NoObservation)?;
    if plan_refresh(&fresh.observation, &fresh.page.snapshot)? != requested {
        return Err(BrowserError::Unsupported);
    }
    if requested == RefreshAction::RepeatAvailabilityPost {
        if connection.cdp_target().is_none() {
            return repeat_post_firefox(connection, gate, guard, &fresh);
        }
        let mut permit = gate.begin(guard, &fresh.observation, ActionKind::RequestReload)?;
        let mut ticket = None;
        // A late answer is awaited before the dispatch lock is taken (see `BidiConnection::settle_late`).
        connection.settle_late();
        permit.send(&fresh.observation, || {
            match connection.send("ceh.repeatAvailabilityPost", json!({
                "target":{"realm":fresh.observation.document.as_str()}
            })) {
                Ok(sent) => {
                    ticket = Some(sent);
                    DispatchOutcome::Unknown
                }
                Err(_) => DispatchOutcome::NotDispatched,
            }
        })?;
        if let Some(ticket) = ticket {
            let outcome = match connection.receive(ticket) {
                Ok(_) => DispatchOutcome::Dispatched,
                Err(crate::bidi::ProtocolError::NotPerformed) => DispatchOutcome::NotDispatched,
                Err(_) => DispatchOutcome::Unknown,
            };
            permit.complete_step(outcome)?;
        }
        return Ok(permit.finish());
    }
    let action = if requested == RefreshAction::ReloadAvailability {
        ActionKind::RequestReload
    } else {
        ActionKind::ApplicantReload
    };
    let mut permit = gate.begin(guard, &fresh.observation, action)?;
    mutation::perform(
        connection,
        &mut permit,
        &fresh,
        json!({"fetchApplicant":requested==RefreshAction::FetchApplicant}),
        include_str!("refresh-step.js"),
    )?;
    Ok(permit.finish())
}

/// Firefox: reload the answer page so the browser resends the same form, as F5 and "Resend" do. The app's
/// profile turns the resend question off (`dom.confirm_repost.testing.always_accept`); the reload counts as
/// sent only when Firefox reports a POST to the same address in the new navigation.
fn repeat_post_firefox(
    connection: &mut BidiConnection,
    gate: &DispatchGate,
    guard: &DocumentGuard,
    fresh: &crate::observer::ObservedPage,
) -> Result<DispatchOutcome, BrowserError> {
    let Some(context) = fresh.page.sources.first().map(|source| source.context.clone()) else {
        return Err(BrowserError::Unsupported);
    };
    let mut permit = gate.begin(guard, &fresh.observation, ActionKind::RequestReload)?;
    let mut reloaded = None;
    // A late answer is awaited before the dispatch lock is taken (see `BidiConnection::settle_late`).
    connection.settle_late();
    permit.send(&fresh.observation, || {
        match connection.call("browsingContext.reload", json!({"context":context,"wait":"none"})) {
            Ok(result) => {
                reloaded = Some(result);
                DispatchOutcome::Unknown
            }
            // An error answer means Firefox did not start the reload.
            Err(crate::bidi::ProtocolError::Rejected) => DispatchOutcome::NotDispatched,
            Err(_) => DispatchOutcome::Unknown,
        }
    })?;
    if let Some(navigation) = reloaded.as_ref().and_then(|result| result["navigation"].as_str()).map(str::to_owned) {
        let outcome = if resent_post(connection, &context, &navigation) { DispatchOutcome::Dispatched } else { DispatchOutcome::Unknown };
        permit.complete_step(outcome)?;
    }
    Ok(permit.finish())
}
/// Waits (a few seconds at most) for Firefox to report the form request of `navigation`.
fn resent_post(connection: &mut BidiConnection, context: &str, navigation: &str) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let seen = connection.pending_events().iter().find_map(|event| {
            let p = &event["params"];
            (event["method"] == "network.beforeRequestSent" && p["context"] == context && p["navigation"] == navigation)
                .then(|| p["request"]["method"] == "POST" && p["request"]["url"].as_str().is_some_and(is_availability_address))
        });
        if let Some(post) = seen {
            return post;
        }
        if std::time::Instant::now() >= deadline
            || connection.call("browsingContext.getTree", json!({"root":context,"maxDepth":0})).is_err()
        {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}
fn is_availability_address(address: &str) -> bool {
    url::Url::parse(address).is_ok_and(|url| {
        url.scheme() == "https" && url.host_str() == Some("icp.administracionelectronica.gob.es")
            && url.path().rsplit('/').next() == Some("acCitar")
    })
}

/// Shared startup capability: never replay a POST or refresh a manual/form page.
pub fn entry_reload_allowed(observed:&Observation,snapshot:&PageSnapshot)->bool{
 snapshot.official&&observed.kind==PageKind::Province&&observed.method==RequestMethod::Get
}
pub fn reload_entry(connection:&mut BidiConnection,observer:&mut PageObserver,gate:&DispatchGate,guard:&DocumentGuard)->Result<DispatchOutcome,BrowserError>{
 let fresh=observer.observe(connection,"manual").map_err(|_|BrowserError::NoObservation)?;
 if !entry_reload_allowed(&fresh.observation,&fresh.page.snapshot){return Err(BrowserError::StaleDocument);}
 let mut permit=gate.begin(guard,&fresh.observation,ActionKind::Recovery)?;
 mutation::perform(connection,&mut permit,&fresh,json!({}),"() => { let sent=false;try{sent=true;location.reload();return 'changed';}catch(_){return sent?'unknown':'refused';}}")?;
 Ok(permit.finish())
}


/// Navigate to the fixed entry URL without replaying the current request.
pub fn start_fresh_pass(
    connection: &mut BidiConnection,
    observer: &mut PageObserver,
    gate: &DispatchGate,
    guard: &DocumentGuard,
) -> Result<DispatchOutcome, BrowserError> {
    let fresh = observer.observe(connection, "manual").map_err(|_| BrowserError::NoObservation)?;
    if !fresh.page.snapshot.official || matches!(fresh.observation.kind, PageKind::Booking | PageKind::Captcha) {
        return Err(BrowserError::Unsupported);
    }
    let mut permit = gate.begin(guard, &fresh.observation, ActionKind::Recovery)?;
    mutation::perform(connection, &mut permit, &fresh, json!({}),
        "() => { location.assign('https://icp.administracionelectronica.gob.es/icpplus/index.html'); return 'changed'; }")?;
    Ok(permit.finish())
}
